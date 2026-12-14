//! IEEE 1800-2017 §9.4.5 intra-assignment delay canonicalization.
//!
//! The parser consumes and DISCARDS intra-assignment timing controls
//! (`skip_intra_assignment_timing` in sv-parser's statements.rs), so a
//! `lhs = #d rhs;` delay can never reach the simulator through the AST.
//! Until the parser models it, this pre-parse pass rewrites the source text
//!
//! ```text
//! lhs  = #d rhs;   ->   lhs  = $__xz_intra_delay(d, rhs);
//! lhs <= #d rhs;   ->   lhs <= $__xz_intra_delay(d, rhs);
//! ```
//!
//! and the simulator implements §9.4.5 for the marker call: evaluate the RHS
//! immediately, suspend the process `d` time units, then assign the saved
//! value. The rewrite preserves every byte of whitespace (line numbers do not
//! shift). A min:typ:max delay `#(1:2:3)` is copied as written; the parser
//! reads the parenthesized triple as its typical value.
//! Files pulled in via `include are preprocessed inside xezim-core and are
//! not seen by this pass.

/// Marker system-function name the simulator recognizes (never user-visible).
pub const INTRA_DELAY_MARKER: &str = "$__xz_intra_delay";

/// Marker for §9.4.5 intra-assignment EVENT controls:
/// `lhs = repeat(n) @(posedge clk) rhs;` / `lhs = @(ev) rhs;` become
/// `$__xz_intra_ev(n, <edge>, <sig>, rhs)` where `<edge>` is 0 (any),
/// 1 (posedge) or 2 (negedge).
pub const INTRA_EVENT_MARKER: &str = "$__xz_intra_ev";

/// Marker for a §9.4.5 intra-assignment EVENT control with a multi-term
/// event list, an `edge` (any-transition) keyword, or an `iff` guard:
/// `lhs = @(posedge clk or posedge rst) rhs` becomes
/// `$__xz_intra_evl(n, rhs, N, e1, s1, i1, …, eN, sN, iN)`.
/// Each term is `(edge_code, sig, iff)`; edge_code 0 = plain level change,
/// 1 = posedge, 2 = negedge, 3 = `edge`; `iff` is `1'b1` when the term has no
/// guard (always true). The simulator expands it to a single
/// `TimingControl::Event` whose event list waits on any of the N terms.
pub const INTRA_EVENT_LIST_MARKER: &str = "$__xz_intra_evl";

/// Marker for §14.16 intra-assignment CYCLE delay on a clocking-block drive:
/// `cb.out <= ##N rhs;` becomes `$__xz_intra_cycle(N, rhs)`. The simulator
/// defers the drive by N clocking events of that block.
pub const INTRA_CYCLE_MARKER: &str = "$__xz_intra_cycle";

/// Skip whitespace and comments starting at `i`; returns the next index of
/// significant text.
fn skip_ws_comments(b: &[u8], mut i: usize) -> usize {
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
        } else {
            return i;
        }
    }
}

/// Index just past a `"..."` string literal starting at `i` (which must be
/// the opening quote).
fn skip_string(b: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// Find the `;` terminating the statement, starting at `i`, at zero
/// paren/bracket/brace depth, skipping strings and comments.
fn find_stmt_semi(b: &[u8], mut i: usize) -> Option<usize> {
    let mut depth = 0i32;
    while i < b.len() {
        match b[i] {
            b'/' if i + 1 < b.len() && (b[i + 1] == b'/' || b[i + 1] == b'*') => {
                i = skip_ws_comments(b, i);
            }
            b'"' => i = skip_string(b, i),
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                i += 1;
            }
            b';' if depth == 0 => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// End of the `\`define` line starting at (or before) `i`: the first newline
/// not escaped by a trailing `\` continuation.
fn define_line_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() {
        if b[i] == b'\n' && (i == 0 || b[i - 1] != b'\\') {
            return i;
        }
        i += 1;
    }
    b.len()
}

/// IEEE 1800-2023 §5.7.2 and §9.4.5: a bare delay can be a real literal.
/// Extend the scan across an adjacent exponent sign only after a whole
/// numeric mantissa and exponent letter, so a sign on the RHS stays there.
fn extend_signed_real_delay(b: &[u8], start: usize, end: usize) -> usize {
    if !matches!(b.get(end), Some(b'+' | b'-'))
        || !b.get(end + 1).is_some_and(u8::is_ascii_digit)
    {
        return end;
    }
    let [first, mantissa @ .., b'e' | b'E'] = &b[start..end] else {
        return end;
    };
    if !first.is_ascii_digit() {
        return end;
    }

    let is_decimal = |c: &u8| c.is_ascii_digit() || *c == b'_';
    let integer_len = mantissa.iter().take_while(|c| is_decimal(c)).count();
    match &mantissa[integer_len..] {
        [] => {}
        [b'.', digit, rest @ ..] if digit.is_ascii_digit() && rest.iter().all(is_decimal) => {}
        _ => return end,
    }
    // IEEE 1800-2023 §5.8 and A.8.7: an adjacent unit name starts the RHS.
    let mut k = end + 2;
    while b.get(k).is_some_and(is_decimal) {
        k += 1;
    }
    k
}

/// Given `i` at the first `#` of an intra-assignment delay, return
/// `(delay_end, semi)`. The delay expression spans from the end of `#` or
/// `##` to `delay_end`, and `semi` indexes the terminating `;`.
/// `None` means "leave unchanged".
fn extract_delay_and_rhs(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let cycle_delay = b.get(i + 1) == Some(&b'#');
    let j = skip_ws_comments(b, i + 1 + usize::from(cycle_delay));
    let delay_end;
    if j < b.len() && b[j] == b'(' {
        let mut k = j + 1;
        let mut depth = 1i32;
        while k < b.len() && depth > 0 {
            match b[k] {
                b'"' => {
                    k = skip_string(b, k);
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
            k += 1;
        }
        if depth != 0 {
            return None;
        }
        delay_end = k;
    } else {
        // `#5`, `#1.5ns`, `#delay_id` — one literal/identifier token.
        let mut k = j;
        while k < b.len() && (b[k].is_ascii_alphanumeric() || matches!(b[k], b'_' | b'$' | b'.')) {
            k += 1;
        }
        if k == j {
            return None;
        }
        delay_end = if cycle_delay {
            k
        } else {
            extend_signed_real_delay(b, j, k)
        };
    }
    let semi = find_stmt_semi(b, delay_end)?;
    // Empty RHS (`x = #1;` is not an intra-assignment) — leave unchanged.
    if b[delay_end..semi].iter().all(|c| c.is_ascii_whitespace()) {
        return None;
    }
    Some((delay_end, semi))
}

/// Parse the event control beginning at `i` (the `@` of an intra-assignment
/// event control) into one or more event terms. Returns
/// `(terms, rhs_start, semi)` where `terms` is a list of `(edge_code, sig,
/// iff)` triples (edge_code: 0 = plain level change, 1 = posedge, 2 =
/// negedge, 3 = `edge`/any-transition; `iff` is `None` when absent), and
/// `rhs_start..semi` is the RHS-to-assign text. `None` means "leave
/// unchanged". Supports multi-term event lists (`or`/`,`), `posedge`/
/// `negedge`/`edge` keywords, and `iff` guards — the constructs a pre-parse
/// pass may not simply bracket as a whole expression.
fn extract_event_and_rhs(
    b: &[u8],
    src: &str,
    i: usize,
) -> Option<(Vec<(u8, String, Option<String>)>, usize, usize)> {
    let j = skip_ws_comments(b, i + 1);
    if j >= b.len() {
        return None;
    }
    // A single term is "term +  optional iff"; split the list on top-level
    // `or` / `,` separators that are not inside parens/brackets.
    let (terms, semi);
    if b[j] != b'(' {
        // §9.4.2 `@ hierarchical_event_identifier` without parentheses — a
        // single term, no iff.
        if !(b[j].is_ascii_alphabetic() || b[j] == b'_') {
            return None;
        }
        let mut k = j;
        while k < b.len() && (b[k].is_ascii_alphanumeric() || matches!(b[k], b'_' | b'$' | b'.')) {
            k += 1;
        }
        let s = find_stmt_semi(b, k)?;
        if b[k..s].iter().all(|c| c.is_ascii_whitespace()) {
            return None;
        }
        terms = vec![(0u8, src[j..k].to_string(), None)];
        return Some((terms, k, s));
    }
    let mut k = j + 1;
    let mut depth = 1i32;
    while k < b.len() && depth > 0 {
        match b[k] {
            b'"' => {
                k = skip_string(b, k);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        k += 1;
    }
    if depth != 0 {
        return None;
    }
    let body = &src[j + 1..k - 1];
    semi = find_stmt_semi(b, k)?;
    if b[k..semi].iter().all(|c| c.is_ascii_whitespace()) {
        return None;
    }
    // Split the event list on top-level `,` and the keyword `or`.
    let mut terms: Vec<(u8, String, Option<String>)> = Vec::new();
    let bb = body.as_bytes();
    let is_ident_cont = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$');
    let mut seg_start = 0usize;
    let mut list_done = false;
    while !list_done && seg_start <= bb.len() {
        // End of this segment: a top-level comma, or a top-level `or`.
        let mut seg_end = bb.len();
        let mut d = 0i32;
        let mut m = seg_start;
        while m < bb.len() {
            let ch = bb[m];
            if matches!(ch, b'(' | b'[' | b'{') {
                d += 1;
                m += 1;
                continue;
            }
            if matches!(ch, b')' | b']' | b'}') {
                d -= 1;
                m += 1;
                continue;
            }
            if d == 0 {
                if ch == b',' {
                    seg_end = m;
                    m += 1;
                    break;
                }
                if ch == b'o'
                    && bb[m..].starts_with(b"or")
                    && (m == 0 || !is_ident_cont(bb[m - 1]))
                    && !bb.get(m + 2).copied().is_some_and(is_ident_cont)
                {
                    seg_end = m;
                    m += 3;
                    break;
                }
            }
            m += 1;
        }
        if m > bb.len() {
            break;
        }
        let seg = body[seg_start..seg_end].trim();
        if seg.is_empty() {
            return None;
        }
        let (edge_code, sig, iff) = parse_event_term(seg);
        terms.push((edge_code, sig, iff));
        if m >= bb.len() {
            list_done = true;
        }
        seg_start = m;
    }
    if terms.is_empty() {
        return None;
    }
    Some((terms, k, semi))
}

/// Parse one event term (a string like `posedge clk iff rst` / `edge sig` /
/// `sig`) into `(edge_code, sig, iff)`.
fn parse_event_term(term: &str) -> (u8, String, Option<String>) {
    let is_kw_sep = |r: &str| r.starts_with(|c: char| c.is_ascii_whitespace() || c == '(');
    let mut rest = term;
    let edge_code = if let Some(r) = rest.strip_prefix("posedge").filter(|r| is_kw_sep(r)) {
        rest = r;
        1
    } else if let Some(r) = rest.strip_prefix("negedge").filter(|r| is_kw_sep(r)) {
        rest = r;
        2
    } else if let Some(r) = rest.strip_prefix("edge").filter(|r| is_kw_sep(r)) {
        rest = r;
        3
    } else {
        0
    };
    let rest = rest.trim();
    // Split on the top-level `iff` keyword (the guard is the remainder).
    let (sig, iff) = match split_top_level_iff(rest) {
        Some((s, i)) => (s, Some(i)),
        None => (rest.to_string(), None),
    };
    (edge_code, sig.to_string(), iff)
}

/// Split `rest` at the first top-level `iff` keyword into the owned
/// `(signal, guard)` strings. `None` if there is no `iff`.
fn split_top_level_iff(rest: &str) -> Option<(String, String)> {
    let bb = rest.as_bytes();
    let is_ident_cont = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$');
    let mut d = 0i32;
    let mut m = 0usize;
    while m < bb.len() {
        let ch = bb[m];
        if matches!(ch, b'(' | b'[' | b'{') {
            d += 1;
        } else if matches!(ch, b')' | b']' | b'}') {
            d -= 1;
        } else if d == 0
            && ch == b'i'
            && bb[m..].starts_with(b"iff")
            && m > 0
            && !is_ident_cont(bb[m - 1])
            && !bb.get(m + 3).copied().is_some_and(is_ident_cont)
        {
            // The signal must be non-empty to its left.
            let sig = rest[..m].trim();
            if sig.is_empty() {
                return None;
            }
            let guard = rest[m + 3..].trim();
            if guard.is_empty() {
                return None;
            }
            return Some((sig.to_string(), guard.to_string()));
        }
        m += 1;
    }
    None
}

/// Rewrite `= #d rhs;` / `<= #d rhs;` into the `$__xz_intra_delay(d, rhs)`
/// marker form (see module docs). Returns `Cow::Borrowed(src)` with zero
/// allocations when no intra-assignment delay is present (#721).
pub fn rewrite_intra_assignment_delays_cow(src: &str) -> std::borrow::Cow<'_, str> {
    if !src.contains('#') && !src.contains('@') {
        return std::borrow::Cow::Borrowed(src);
    }
    let b = src.as_bytes();
    let n = b.len();
    let mut out: Option<String> = None;
    let mut copied = 0usize;
    let mut i = 0usize;
    // Last three significant chars (outside comments/strings), newest first.
    let (mut p1, mut p2, mut p3) = (b' ', b' ', b' ');
    let push_sig = |p1: &mut u8, p2: &mut u8, p3: &mut u8, c: u8| {
        *p3 = *p2;
        *p2 = *p1;
        *p1 = c;
    };
    // While inside a `define body, a rewrite must find its `;` before the
    // (continuation-aware) end of the define line — the use site may supply
    // the semicolon, and scanning past the define would corrupt the source.
    let mut define_end: Option<usize> = None;
    while i < n {
        if define_end.is_some_and(|e| i >= e) {
            define_end = None;
        }
        let c = b[i];
        if c >= 0x80 {
            let len = match c {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                _ => 4,
            }
            .min(n - i);
            i += len;
            push_sig(&mut p1, &mut p2, &mut p3, c);
            continue;
        }
        if c == b'/' && i + 1 < n && (b[i + 1] == b'/' || b[i + 1] == b'*') {
            i = skip_ws_comments(b, i);
            continue;
        }
        if c == b'"' {
            i = skip_string(b, i);
            push_sig(&mut p1, &mut p2, &mut p3, b'"');
            continue;
        }
        if c == b'`' && src[i..].starts_with("`define") {
            define_end = Some(define_line_end(b, i));
        }
        // `= @(ev) rhs;` / `= repeat(n) @(ev) rhs;` intra-assignment event
        // controls (§9.4.5). Same assignment-operator gating as `#` below.
        if c == b'@' || (c == b'r' && src[i..].starts_with("repeat")) {
            let blocking = p1 == b'='
                && !matches!(
                    p2,
                    b'=' | b'!'
                        | b'<'
                        | b'>'
                        | b'+'
                        | b'-'
                        | b'*'
                        | b'/'
                        | b'%'
                        | b'&'
                        | b'|'
                        | b'^'
                        | b'~'
                );
            let nba = p1 == b'=' && p2 == b'<' && p3 != b'<';
            if blocking || nba {
                let mut count_txt = String::from("1");
                let mut at_pos = i;
                let mut ok = true;
                if c == b'r' {
                    // repeat ( count ) @
                    let mut k = skip_ws_comments(b, i + 6);
                    if k < n && b[k] == b'(' {
                        let mut depth = 1i32;
                        let start = k + 1;
                        k += 1;
                        while k < n && depth > 0 {
                            match b[k] {
                                b'(' => depth += 1,
                                b')' => depth -= 1,
                                _ => {}
                            }
                            k += 1;
                        }
                        if depth == 0 {
                            count_txt = src[start..k - 1].trim().to_string();
                            let a = skip_ws_comments(b, k);
                            if a < n && b[a] == b'@' {
                                at_pos = a;
                            } else {
                                ok = false;
                            }
                        } else {
                            ok = false;
                        }
                    } else {
                        ok = false;
                    }
                }
                if ok {
                    if let Some((terms, rhs_start, semi)) =
                        extract_event_and_rhs(b, src, at_pos)
                    {
                        if define_end.is_none_or(|e| semi < e) {
                            let buf = out.get_or_insert_with(|| String::with_capacity(n + 64));
                            buf.push_str(&src[copied..i]);
                            // A single plain/posedge/negedge term with no
                            // `iff` keeps the compact 4-arg marker;
                            // multi-term lists, `edge`, and `iff` guards use
                            // the generalized list marker.
                            let simple = terms.len() == 1
                                && terms[0].0 <= 2
                                && terms[0].2.is_none();
                            if simple {
                                buf.push_str(INTRA_EVENT_MARKER);
                                buf.push('(');
                                buf.push_str(&count_txt);
                                buf.push(',');
                                buf.push_str(&terms[0].0.to_string());
                                buf.push(',');
                                buf.push_str(&terms[0].1);
                                buf.push(',');
                                buf.push_str(&src[rhs_start..semi]);
                                buf.push(')');
                            } else {
                                buf.push_str(INTRA_EVENT_LIST_MARKER);
                                buf.push('(');
                                buf.push_str(&count_txt);
                                buf.push(',');
                                buf.push_str(&src[rhs_start..semi]);
                                buf.push(',');
                                buf.push_str(&terms.len().to_string());
                                for (ec, sig, iff) in &terms {
                                    buf.push(',');
                                    buf.push_str(&ec.to_string());
                                    buf.push(',');
                                    buf.push_str(sig);
                                    buf.push(',');
                                    buf.push_str(iff.as_deref().unwrap_or("1'b1"));
                                }
                                buf.push(')');
                            }
                            copied = semi;
                            i = semi; // main loop copies the `;`
                            continue;
                        }
                    }
                }
            }
        }
        if c == b'#' && i + 1 < n && b[i + 1] == b'#' {
            // §14.16 cycle-delay intra-assignment `lhs <= ##N rhs;` — same
            // trigger rule as the `#delay` form below (directly after `=`/`<=`).
            let blocking_c = p1 == b'='
                && !matches!(
                    p2,
                    b'=' | b'!'
                        | b'<'
                        | b'>'
                        | b'+'
                        | b'-'
                        | b'*'
                        | b'/'
                        | b'%'
                        | b'&'
                        | b'|'
                        | b'^'
                        | b'~'
                );
            let nba_c = p1 == b'=' && p2 == b'<' && p3 != b'<';
            if blocking_c || nba_c {
                if let Some((cnt_end, semi)) = extract_delay_and_rhs(b, i) {
                    if define_end.is_none_or(|e| semi < e) {
                        let buf = out.get_or_insert_with(|| String::with_capacity(n + 64));
                        buf.push_str(&src[copied..i]);
                        buf.push_str(INTRA_CYCLE_MARKER);
                        buf.push('(');
                        buf.push_str(&src[i + 2..cnt_end]);
                        buf.push(',');
                        buf.push_str(&src[cnt_end..semi]);
                        buf.push(')');
                        copied = semi;
                        i = semi;
                        continue;
                    }
                }
            }
        }
        if c == b'#' && (i + 1 >= n || b[i + 1] != b'#') {
            // Trigger only directly after a plain `=` (blocking) or `<=`
            // (nonblocking) assignment operator — the only legal SV contexts
            // where `#` follows `=`. Compound (`+=`) and comparison
            // (`==`, `<=` as relational can't precede `#`) forms excluded.
            let blocking = p1 == b'='
                && !matches!(
                    p2,
                    b'=' | b'!'
                        | b'<'
                        | b'>'
                        | b'+'
                        | b'-'
                        | b'*'
                        | b'/'
                        | b'%'
                        | b'&'
                        | b'|'
                        | b'^'
                        | b'~'
                );
            let nba = p1 == b'=' && p2 == b'<' && p3 != b'<';
            if blocking || nba {
                if let Some((delay_end, semi)) = extract_delay_and_rhs(b, i) {
                    if define_end.is_none_or(|e| semi < e) {
                        let buf = out.get_or_insert_with(|| String::with_capacity(n + 64));
                        buf.push_str(&src[copied..i]);
                        buf.push_str(INTRA_DELAY_MARKER);
                        buf.push('(');
                        buf.push_str(&src[i + 1..delay_end]);
                        buf.push(',');
                        buf.push_str(&src[delay_end..semi]);
                        buf.push(')');
                        copied = semi;
                        i = semi; // main loop copies the `;`
                        continue;
                    }
                }
            }
        }
        if !c.is_ascii_whitespace() {
            push_sig(&mut p1, &mut p2, &mut p3, c);
        }
        i += 1;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&src[copied..]);
            std::borrow::Cow::Owned(buf)
        }
        None => std::borrow::Cow::Borrowed(src),
    }
}

/// Rewrite `= #d rhs;` / `<= #d rhs;` into the `$__xz_intra_delay(d, rhs)`
/// marker form (see module docs). Returns the input unchanged when no
/// intra-assignment delay is present.
pub fn rewrite_intra_assignment_delays(src: &str) -> String {
    rewrite_intra_assignment_delays_cow(src).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_blocking_and_nba() {
        let s = "v = #2 5;\nx <= #(D*2) w + 1;\n";
        let r = rewrite_intra_assignment_delays(s);
        assert_eq!(
            r,
            "v = $__xz_intra_delay(2, 5);\nx <= $__xz_intra_delay((D*2), w + 1);\n"
        );
    }

    #[test]
    fn rewrites_signed_real_delays() {
        let src = "x = #1.5e-1 7;\nx <= #1_0.5_E+0_1 8;\nx = #1_e-1 9;\n";
        assert_eq!(
            rewrite_intra_assignment_delays(src),
            concat!(
                "x = $__xz_intra_delay(1.5e-1, 7);\n",
                "x <= $__xz_intra_delay(1_0.5_E+0_1, 8);\n",
                "x = $__xz_intra_delay(1_e-1, 9);\n",
            )
        );
    }

    #[test]
    fn signed_real_delay_token_boundaries() {
        for (delay, rhs) in [
            ("#1.5e-1", "ns + 7;"),
            ("#1.5e-1", "ns;"),
            ("#1.5e-1", "s;"),
            ("#1.5e-1", "s * 2;"),
            ("#1.5e-1", "s[0];"),
            ("#1.5e-1", "s.a;"),
            ("#1.5e-1_", "s + 3;"),
            ("#1e-1", "ns + 7;"),
            ("#1.5e-1", "s_var;"),
            ("#1.5e-1", "s$var;"),
            ("#1.5e-1", "nsvar;"),
            ("#e", "-1;"),
            ("#E", "-1;"),
            ("#d_e", "-1;"),
            ("#e", "+1;"),
            ("#1", "-1;"),
            ("#1", " -v;"),
            ("##1", " - 1;"),
            // Malformed exponent and cycle-count fragments retain their old split.
            ("#1e", " - 1;"),
            ("#1e", "-v;"),
            ("#1e", "-_1 7;"),
            ("#1._5e", "-1 7;"),
            ("#1.e", "-1 7;"),
            ("#1.2.3e", "-1 7;"),
            ("##1e", "-1 7;"),
        ] {
            let input = format!("{delay}{rhs}");
            let (end, semi) = extract_delay_and_rhs(input.as_bytes(), 0).unwrap();
            assert_eq!((end, semi), (delay.len(), input.len() - 1), "{input}");
        }
    }

    #[test]
    fn rewrites_min_typ_max_delay() {
        let r = rewrite_intra_assignment_delays("v = # (2:10:17) 4'h5;\n");
        assert_eq!(r, "v = $__xz_intra_delay( (2:10:17), 4'h5);\n");
    }

    #[test]
    fn rewrites_bare_event_identifier() {
        let s = "v = @ ev 4'h5;\nw = repeat (5) @top.ev 1'b1 && 1'b1;\n";
        let r = rewrite_intra_assignment_delays(s);
        assert_eq!(
            r,
            "v = $__xz_intra_ev(1,0,ev, 4'h5);\nw = $__xz_intra_ev(5,0,top.ev, 1'b1 && 1'b1);\n"
        );
    }

    #[test]
    fn rewrites_multi_term_edge_iff() {
        let r = rewrite_intra_assignment_delays(
            "a = @(posedge clk or posedge rst) 42;\n",
        );
        assert_eq!(r, "a = $__xz_intra_evl(1, 42,2,1,clk,1'b1,1,rst,1'b1);\n");

        let r = rewrite_intra_assignment_delays("b = @(edge sig) 55;\n");
        assert_eq!(r, "b = $__xz_intra_evl(1, 55,1,3,sig,1'b1);\n");

        let r = rewrite_intra_assignment_delays("c = @(posedge clk iff en) 66;\n");
        assert_eq!(r, "c = $__xz_intra_evl(1, 66,1,1,clk,en);\n");

        let r = rewrite_intra_assignment_delays(
            "d = repeat(2) @(negedge rst or posedge clk iff en) 77;\n",
        );
        assert_eq!(
            r,
            "d = $__xz_intra_evl(2, 77,2,2,rst,1'b1,1,clk,en);\n"
        );
    }

    #[test]
    fn leaves_non_intra_untouched() {
        for s in [
            "if (a <= 3) b = 1;\n",
            "#5 v = 1;\n",
            "a = b ## 2;\n",
            "s = \"= #2 5;\";\n",
            "// v = #2 5;\n",
        ] {
            assert_eq!(rewrite_intra_assignment_delays(s), s);
        }
    }
}
