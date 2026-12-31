//! Simulator formatting.

use super::*;

impl Simulator {
    /// §21.2.1.3: widest decimal string the operand's type can produce —
    /// `%d` with no explicit width space-pads to this.
    /// Evaluate one native string op — semantics mirror the AST
    /// interpreter's §6.16 implementations byte-for-byte (same helpers where
    /// they exist: `sv_strcmp`, `sv_ato_value`, the substr highest-bit rule).
    pub(super) fn exec_str_op(
        kind: super::bytecode::StrOpKind,
        args: &[u16],
        regs: &[Value],
    ) -> Value {
        use super::bytecode::StrOpKind as K;
        let v = |i: usize| -> &Value { &regs[args[i] as usize] };
        match kind {
            K::Len => Self::int_count(v(0).sv_string_len() as u64),
            K::GetC => {
                let idx = Self::sv_int_arg(v(1));
                let b = if idx >= 0 {
                    v(0).sv_string_getc(idx as usize)
                } else {
                    0
                };
                Self::sv_byte(b)
            }
            K::Index => Self::sv_index_read(v(0), v(1)),
            K::Substr => {
                let start = Self::sv_int_arg(v(1));
                let end = Self::sv_int_arg(v(2));
                if start < 0 || end < start {
                    Value::zero(0)
                } else {
                    v(0).sv_string_slice(start as usize, end as usize)
                }
            }
            K::ToUpper => v(0).sv_string_ascii_case(true),
            K::ToLower => v(0).sv_string_ascii_case(false),
            K::Compare | K::ICompare | K::Order => {
                let d = v(0).sv_string_cmp(v(1), matches!(kind, K::ICompare));
                let mut out = Value::from_u64(d as u64, 32);
                out.is_signed = true;
                out
            }
            K::AToI => sv_ato_value(&v(0).to_sv_string(), 10),
            K::AToHex => sv_ato_value(&v(0).to_sv_string(), 16),
            K::AToOct => sv_ato_value(&v(0).to_sv_string(), 8),
            K::AToBin => sv_ato_value(&v(0).to_sv_string(), 2),
            K::Concat => Value::sv_string_concat_refs(args.iter().map(|&r| &regs[r as usize])),
            K::PutC => {
                let idx = Self::sv_int_arg(v(1));
                let mut cv = v(2).resize_for_assign(8);
                if cv.has_xz() {
                    cv = cv.to_two_state();
                }
                let ch = (cv.to_u64().unwrap_or(0) & 0xFF) as u8;
                v(0).sv_string_putc(i64::from(idx), ch)
            }
            K::IToA => Self::sv_int_toa(v(0), 10),
            K::HexToA => Self::sv_int_toa(v(0), 16),
            K::OctToA => Self::sv_int_toa(v(0), 8),
            K::BinToA => Self::sv_int_toa(v(0), 2),
            K::ToStr => v(0).sv_string_strip_nul(),
        }
    }

    /// Fill a compile-time-parsed `$sformatf` template from register
    /// Values. Byte-identical to the AST formatter for the specs
    /// `parse_format_template` admits — each arm calls the SAME value-level
    /// cores the AST spec arms call.
    pub(super) fn exec_format(f: &super::bytecode::FormatData, regs: &[Value]) -> Value {
        Value::from_string(&Self::exec_format_text(f, regs, None))
    }

    /// The text `exec_format` fills in.
    pub(super) fn exec_format_text(
        f: &super::bytecode::FormatData,
        regs: &[Value],
        sim: Option<&Self>,
    ) -> String {
        use super::bytecode::FmtSeg;
        let mut out = String::new();
        let mut ai = 0usize;
        for seg in &f.segs {
            match seg {
                FmtSeg::Lit(t) => out.push_str(t),
                FmtSeg::Scope => out.push_str(&sim.expect("method format requires a scope").m_path()),
                // §21.2.1.2: the AST formatter's real arm — the same cores
                // and the same field rule (zeros after the sign; spaces
                // only for infinity and NaN, as C does).
                FmtSeg::Real {
                    spec,
                    width,
                    left,
                    zero,
                    plus,
                    precision,
                } => {
                    let x = regs[f.args[ai] as usize].to_f64();
                    ai += 1;
                    let upper = matches!(spec, 'F' | 'G' | 'E');
                    let prec = precision.map_or(6, |p| p as usize);
                    let w = width.map_or(0, |n| n as usize);
                    // The common field: finite, no `+`, no wider than the
                    // text — written straight into the output.
                    if x.is_finite() && !*plus && w == 0 {
                        match spec {
                            'f' | 'F' => {
                                use std::fmt::Write as _;
                                let _ = write!(out, "{:.*}", prec, x);
                            }
                            'g' | 'G' => Self::push_format_g(&mut out, x, prec, upper),
                            _ => Self::push_c_style_exp(&mut out, x, prec, upper),
                        }
                        continue;
                    }
                    let mut core = Self::nonfinite_float(x, upper).unwrap_or_else(|| match spec {
                        'f' | 'F' => format!("{:.*}", prec, x),
                        'g' | 'G' => Self::format_g(x, prec, upper),
                        _ => Self::c_style_exp(x, prec, upper),
                    });
                    if *plus && !core.starts_with('-') {
                        core.insert(0, '+');
                    }
                    let core_w = core.chars().count();
                    if core_w >= w {
                        out.push_str(&core);
                    } else if *left {
                        out.push_str(&core);
                        out.extend(std::iter::repeat_n(' ', w - core_w));
                    } else if *zero && x.is_finite() {
                        match core.chars().next() {
                            Some(sign @ ('-' | '+')) => {
                                out.push(sign);
                                out.extend(std::iter::repeat_n('0', w - core_w));
                                out.push_str(&core[1..]);
                            }
                            _ => {
                                out.extend(std::iter::repeat_n('0', w - core_w));
                                out.push_str(&core);
                            }
                        }
                    } else {
                        out.extend(std::iter::repeat_n(' ', w - core_w));
                        out.push_str(&core);
                    }
                }
                FmtSeg::Spec {
                    spec,
                    width,
                    left,
                    zero,
                    str_valued,
                    scoped_clock,
                } => {
                    // §3.14.2.3: package clocks use the declaration's time unit.
                    let clock;
                    let v = if let Some((exp, w)) = scoped_clock {
                        clock = Value::from_u64(
                            sim.expect("console clock").rounded_time_in_unit(*exp),
                            *w,
                        );
                        &clock
                    } else {
                        ai += 1;
                        &regs[f.args[ai - 1] as usize]
                    };
                    // §6.12.2: an integral letter prints a real as an integer.
                    let conv;
                    let v = if v.is_real && matches!(spec, 'd' | 'b' | 'h' | 'x' | 'o' | 'c') {
                        conv = Self::real_fmt_int(v);
                        &conv
                    } else {
                        v
                    };
                    // Mirrors the AST formatter's `field`: left-justify
                    // pads spaces on the right; a leading-zero width
                    // pads zeros — after any sign for `%d` (only under
                    // `--relax-format-zero-pad`; §21.2.1.3 space-pads
                    // decimals by default), in front of the whole field
                    // for `%s`/`%c` (`%04s` of "-a" is `00-a`, never
                    // `-00a`); otherwise spaces on the left. Width counts
                    // characters, not UTF-8 bytes.
                    let pad = |out: &mut String,
                               core: String,
                               w: usize,
                               left: bool,
                               zero: bool,
                               sign_aware: bool| {
                        let core_w = core.chars().count();
                        if core_w >= w {
                            out.push_str(&core);
                        } else if left {
                            out.push_str(&core);
                            for _ in 0..w - core_w {
                                out.push(' ');
                            }
                        } else if zero {
                            match core.chars().next() {
                                Some(sign @ ('-' | '+')) if sign_aware => {
                                    out.push(sign);
                                    for _ in 0..w - core_w {
                                        out.push('0');
                                    }
                                    out.push_str(&core[1..]);
                                }
                                _ => {
                                    for _ in 0..w - core_w {
                                        out.push('0');
                                    }
                                    out.push_str(&core);
                                }
                            }
                        } else {
                            for _ in 0..w - core_w {
                                out.push(' ');
                            }
                            out.push_str(&core);
                        }
                    };
                    match spec {
                        't' => {
                            let sim = sim.expect("console time format");
                            let (body, default_width) = match scoped_clock {
                                Some((exp, _)) => sim.format_time_parts_in(v, *exp),
                                None => sim.format_time_parts(v),
                            };
                            pad(
                                &mut out,
                                body,
                                width.map_or(default_width, |n| n as usize),
                                *left,
                                *zero,
                                false,
                            );
                        }
                        'd' => {
                            let core = v.to_dec_string();
                            let w = match width {
                                None => Self::dec_default_width(v.width, v.is_signed),
                                Some(n) => *n as usize,
                            };
                            // An unknown value's bare x/z letter
                            // space-pads, matching the AST formatter.
                            let unknown = core
                                .trim_start_matches(['-', '+'])
                                .chars()
                                .all(|c| matches!(c, 'x' | 'X' | 'z' | 'Z'));
                            pad(
                                &mut out,
                                core,
                                w,
                                *left,
                                *zero && !unknown && relax_format_zero_pad(),
                                true,
                            );
                        }
                        'b' => {
                            let full = v.to_bin_string();
                            match width {
                                None => out.push_str(&full),
                                Some(n) => Self::push_radix(&mut out, &full, *n as usize, *left),
                            }
                        }
                        'h' | 'x' => {
                            let full = v.to_hex_string();
                            match width {
                                None => out.push_str(&full),
                                Some(n) => Self::push_radix(&mut out, &full, *n as usize, *left),
                            }
                        }
                        'o' => {
                            let full = Self::bin_to_oct_string(&v.to_bin_string());
                            match width {
                                None => out.push_str(&full),
                                Some(n) => Self::push_radix(&mut out, &full, *n as usize, *left),
                            }
                        }
                        's' => {
                            let w = width.unwrap_or(0) as usize;
                            if *str_valued {
                                pad(&mut out, v.to_sv_string(), w, *left, *zero, false);
                            } else {
                                // §21.2.1.3 packed operand: every byte
                                // prints, NUL as space; %0s strips leading
                                // NULs (minimal form).
                                let minimal = matches!(width, Some(0));
                                let nbytes = (v.width as usize).div_ceil(8);
                                let mut bytes: Vec<u8> = Vec::with_capacity(nbytes);
                                for bi in (0..nbytes).rev() {
                                    let mut byte = 0u8;
                                    for b in 0..8usize {
                                        let idx = bi * 8 + b;
                                        if idx < v.width as usize && v.get_bit(idx) == LogicBit::One
                                        {
                                            byte |= 1 << b;
                                        }
                                    }
                                    bytes.push(byte);
                                }
                                if minimal {
                                    while bytes.first() == Some(&0) {
                                        bytes.remove(0);
                                    }
                                }
                                let sres: String = bytes
                                    .iter()
                                    .map(|&b| if b == 0 { ' ' } else { b as char })
                                    .collect();
                                pad(&mut out, sres, w, *left, *zero, false);
                            }
                        }
                        'c' => {
                            let b = (v.to_u64().unwrap_or(0) & 0xff) as u8;
                            pad(
                                &mut out,
                                (b as char).to_string(),
                                width.unwrap_or(0) as usize,
                                *left,
                                *zero,
                                false,
                            );
                        }
                        _ => unreachable!("unsupported spec in compiled template"),
                    }
                }
            }
        }
        out
    }

    pub(super) fn dec_default_width(bits: u32, signed: bool) -> usize {
        if bits == 0 {
            return 1;
        }
        let digits_of =
            |b: u32| (b as f64 * std::f64::consts::LOG2_10.recip()).floor() as usize + 1;
        if signed {
            digits_of(bits.saturating_sub(1).max(1)) + 1
        } else {
            digits_of(bits)
        }
    }

    /// Full-width octal rendering from a binary string, x/z-aware: a digit is
    /// `x`/`z` when all three bits are, `X`/`Z` when only some are.
    pub(super) fn bin_to_oct_string(bin: &str) -> String {
        let b: Vec<char> = bin.chars().collect();
        let mut digits: Vec<char> = Vec::with_capacity(b.len().div_ceil(3));
        let mut hi = b.len();
        while hi > 0 {
            let lo = hi.saturating_sub(3);
            let grp = &b[lo..hi];
            let n_x = grp.iter().filter(|c| matches!(c, 'x' | 'X')).count();
            let n_z = grp.iter().filter(|c| matches!(c, 'z' | 'Z')).count();
            let d = if n_x == grp.len() {
                'x'
            } else if n_z == grp.len() {
                'z'
            } else if n_x > 0 {
                'X'
            } else if n_z > 0 {
                'Z'
            } else {
                let mut val = 0u32;
                for c in grp {
                    val = val * 2 + if *c == '1' { 1 } else { 0 };
                }
                char::from_digit(val, 8).unwrap_or('0')
            };
            digits.push(d);
            hi = lo;
        }
        digits.reverse();
        digits.into_iter().collect()
    }

    /// C-printf spelling of a non-finite float, or `None` when `x` is finite.
    /// `%f/%e/%g` render `inf`/`nan`; `%F/%E/%G` render `INF`/`NAN`.
    /// §21.2.1.1 gives the real formats the full capabilities of C, and C
    /// prints the sign bit of a NaN as well as of an infinity: `0.0/0.0`
    /// carries one on x86 and prints `-nan`, as the reference simulator
    /// does, while `-(0.0/0.0)` prints `nan`. The caller layers on the `+`
    /// flag for the positive forms, exactly as it does for a finite value.
    pub(super) fn nonfinite_float(x: f64, upper: bool) -> Option<String> {
        if x.is_nan() {
            let body = if upper { "NAN" } else { "nan" };
            Some(if x.is_sign_negative() {
                format!("-{}", body)
            } else {
                body.to_string()
            })
        } else if x.is_infinite() {
            let body = if upper { "INF" } else { "inf" };
            Some(if x < 0.0 {
                format!("-{}", body)
            } else {
                body.to_string()
            })
        } else {
            None
        }
    }

    /// C-printf-style scientific notation: `1.0e+02` — sign always present,
    /// at least two exponent digits (Rust's `{:e}` writes `1.0e2`).
    pub(super) fn c_style_exp(x: f64, prec: usize, upper: bool) -> String {
        let mut out = String::new();
        Self::push_c_style_exp(&mut out, x, prec, upper);
        out
    }

    /// `c_style_exp` appended to `out`.
    pub(super) fn push_c_style_exp(out: &mut String, x: f64, prec: usize, upper: bool) {
        use std::fmt::Write as _;
        let start = out.len();
        let _ = write!(out, "{:.*e}", prec, x);
        Self::c_exponent_in_place(out, start, upper);
    }

    /// Rewrite the exponent of the `{:e}` text at `out[start..]` (`e2`,
    /// `e-7`) in C's form (`e+02`, `e-07`, `E` when `upper`).
    fn c_exponent_in_place(out: &mut String, start: usize, upper: bool) {
        let Some(rel) = out[start..].find(['e', 'E']) else {
            return;
        };
        let pos = start + rel;
        let mut digits = [0u8; 8];
        let mut n = 0usize;
        let mut neg = false;
        for (i, b) in out.as_bytes()[pos + 1..].iter().enumerate() {
            match b {
                b'-' if i == 0 => neg = true,
                b'+' if i == 0 => {}
                _ if n < digits.len() => {
                    digits[n] = *b;
                    n += 1;
                }
                _ => return Self::c_exponent_in_place_slow(out, pos, upper),
            }
        }
        out.truncate(pos);
        out.push(if upper { 'E' } else { 'e' });
        out.push(if neg { '-' } else { '+' });
        if n < 2 {
            out.push('0');
        }
        // The exponent is ASCII digits (`{:e}` writes nothing else there).
        out.push_str(std::str::from_utf8(&digits[..n]).unwrap_or(""));
    }

    /// `c_exponent_in_place` for an exponent too long for its buffer.
    fn c_exponent_in_place_slow(out: &mut String, pos: usize, upper: bool) {
        let exp = out[pos + 1..].to_string();
        let (sign, digits) = match exp.strip_prefix('-') {
            Some(d) => ('-', d),
            None => ('+', exp.trim_start_matches('+')),
        };
        let fixed = format!("{}{}{:0>2}", if upper { 'E' } else { 'e' }, sign, digits);
        out.truncate(pos);
        out.push_str(&fixed);
    }

    /// §21.2.1.2–3: trim leading zero digits, preserving each x/z digit.
    /// Explicit widths pad on the left with zeros or on the right with spaces.
    pub(super) fn push_radix(result: &mut String, full: &str, width: usize, left_align: bool) {
        let t = full.trim_start_matches('0');
        let core = if t.is_empty() { "0" } else { t };
        if core.len() >= width {
            result.push_str(core);
        } else if left_align {
            result.push_str(core);
            result.push_str(&" ".repeat(width - core.len()));
        } else {
            result.push_str(&"0".repeat(width - core.len()));
            result.push_str(core);
        }
    }

    /// §21.2.1.1 `%g`/`%G`: use `%e` if exponent < -4 or >= precision,
    /// otherwise `%f`; strip trailing zeros. Precision = significant digits
    /// (default 6).
    pub(super) fn format_g(x: f64, prec: usize, upper: bool) -> String {
        let mut out = String::new();
        Self::push_format_g(&mut out, x, prec, upper);
        out
    }

    /// `format_g` appended to `out`.
    ///
    /// C `%g` decides %f-vs-%e on the exponent of the value ROUNDED to p
    /// significant digits, not the raw value. Deriving the exponent from
    /// `log10().floor()` picks wrongly at rounding boundaries (999999.5
    /// rounds to 1e6 -> exponent 6, so C uses %e) and suffers float error
    /// on exact powers of 10. Formatting via %e at precision p-1 performs
    /// the rounding; its printed exponent is the post-rounding decimal
    /// exponent, which is exactly what C's choice is based on. Its p
    /// digits are also the digits of either form: the %e form is that
    /// text, and the %f form (`p - 1 - exp` decimals, whose last place is
    /// the %e text's last place) places the same correctly rounded digits
    /// around the point, so the value is converted once.
    pub(super) fn push_format_g(out: &mut String, x: f64, prec: usize, upper: bool) {
        use std::fmt::Write as _;
        if x == 0.0 {
            out.push_str(if x.is_sign_negative() { "-0" } else { "0" });
            return;
        }
        let p = prec.max(1);
        let start = out.len();
        let _ = write!(out, "{:.*e}", p - 1, x);
        let Some(epos) = out[start..].find('e').map(|r| start + r) else {
            // Not finite: no exponent to decide on (callers print these
            // through `nonfinite_float` first).
            return;
        };
        let exp: i32 = out[epos + 1..].parse().unwrap_or(0);
        if exp < -4 || exp >= p as i32 {
            // %e: the mantissa without trailing zeros, C's exponent.
            let mant_end = if out[start..epos].contains('.') {
                let t = out[start..epos]
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .len();
                start + t
            } else {
                epos
            };
            out.replace_range(mant_end..epos, "");
            Self::c_exponent_in_place(out, mant_end, upper);
            return;
        }
        // %f: the p digits around the point, without trailing zeros.
        let mut digits = [0u8; 32];
        let mut n = 0usize;
        let neg = out.as_bytes()[start] == b'-';
        if p > digits.len() {
            out.truncate(start);
            let decimals = (p as i32 - 1 - exp).max(0) as usize;
            let raw = format!("{:.*}", decimals, x);
            if raw.contains('.') {
                out.push_str(raw.trim_end_matches('0').trim_end_matches('.'));
            } else {
                out.push_str(&raw);
            }
            return;
        }
        for &b in out.as_bytes()[start..epos].iter() {
            if b.is_ascii_digit() {
                digits[n] = b;
                n += 1;
            }
        }
        out.truncate(start);
        if neg {
            out.push('-');
        }
        // Trailing zeros of the fraction go; the integer part keeps its own.
        let int_len = if exp >= 0 { exp as usize + 1 } else { 0 };
        let mut last = n;
        while last > int_len && digits[last - 1] == b'0' {
            last -= 1;
        }
        fn ascii(d: &[u8]) -> &str {
            std::str::from_utf8(d).unwrap_or("")
        }
        if exp >= 0 {
            out.push_str(ascii(&digits[..int_len]));
            if last > int_len {
                out.push('.');
                out.push_str(ascii(&digits[int_len..last]));
            }
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(ascii(&digits[..last]));
        }
    }

    /// §21.2.1.4 `%u`: the 2-state data (x/z read as 0) as raw little-endian
    /// bytes, padded to whole 32-bit words.
    pub(super) fn unformatted_2state(bin: &str) -> String {
        let bits: Vec<char> = bin.chars().rev().collect(); // LSB first
        let words = bits.len().div_ceil(32);
        let mut out = String::with_capacity(words * 4);
        for byte_idx in 0..words * 4 {
            let mut byte = 0u8;
            for bit in 0..8 {
                if bits.get(byte_idx * 8 + bit) == Some(&'1') {
                    byte |= 1 << bit;
                }
            }
            out.push(byte as char);
        }
        out
    }

    /// §21.2.1.2 `%z`: the 4-state data as raw little-endian bytes — for each
    /// 32-bit word, the aval word then the bval (x/z mask) word, as in an
    /// `s_vpi_vecval` (§38.15). VPI encoding:
    /// 0=(a0,b0), 1=(a1,b0), z=(a0,b1), x=(a1,b1).
    pub(super) fn unformatted_4state(bin: &str) -> String {
        let bits: Vec<char> = bin.chars().rev().collect(); // LSB first
        let words = bits.len().div_ceil(32);
        let mut out = String::with_capacity(words * 8);
        for w in 0..words {
            let word_bytes = |aval: bool, out: &mut String| {
                for byte_in_word in 0..4 {
                    let mut byte = 0u8;
                    for bit in 0..8 {
                        let c = bits.get(w * 32 + byte_in_word * 8 + bit);
                        let set = match c {
                            Some('1') => aval,
                            Some('x') | Some('X') => true,
                            Some('z') | Some('Z') => !aval,
                            _ => false,
                        };
                        if set {
                            byte |= 1 << bit;
                        }
                    }
                    out.push(byte as char);
                }
            };
            word_bytes(true, &mut out); // aval word
            word_bytes(false, &mut out); // bval word
        }
        out
    }

    /// §21.2.1.5 `%v`: strength abbreviation + logic value for a scalar net.
    /// The drive strength comes from the continuous assign that drives it
    /// (`assign (pull1, pull0) n = …`); undriven or unrecorded nets display
    /// as strong. A `z` value displays as HiZ regardless of strength.
    pub(super) fn strength_field(&mut self, arg: &Expression, v: &Value) -> String {
        fn abbrev(tok: &str) -> &'static str {
            if tok.starts_with("supply") {
                "Su"
            } else if tok.starts_with("pull") {
                "Pu"
            } else if tok.starts_with("weak") {
                "We"
            } else if tok.starts_with("highz") {
                "Hi"
            } else if tok.starts_with("small") {
                "Sm"
            } else if tok.starts_with("medium") {
                "Me"
            } else if tok.starts_with("large") {
                "La"
            } else {
                "St"
            }
        }
        // §10.6.2: a force overrides every driver of the net, so the net
        // shows the forced value and the forced strength. The force
        // statement carries no strength of its own, so the forced drive is
        // strong (§28.7 default). The names of one alias group share the
        // net's storage, so they share the force too (§10.11).
        if let ExprKind::Ident(h) = &arg.kind {
            let name = self.resolve_hier_name(h).into_owned();
            if let Some(&id) = self.signal_name_to_id.get(name.as_str())
                && let Some(fv) = self.forced_signals.get(&id)
            {
                return match fv.get_bit(0) {
                    LogicBit::One => "St1".to_string(),
                    LogicBit::Zero => "St0".to_string(),
                    LogicBit::Z => "HiZ".to_string(),
                    LogicBit::X => "StX".to_string(),
                };
            }
        }
        // §28.12: a net several drivers resolve reports the strength they
        // resolve to (bit 0, like the value letter below).
        if let ExprKind::Ident(h) = &arg.kind
            && (!self.module.strength_drivers.is_empty() || !self.module.supply_nets.is_empty())
        {
            let name = self.resolve_hier_name(h).into_owned();
            // §10.11: aliased members share ONE net and its drivers, stored
            // under the group's canonical name. Resolve a non-canonical
            // member (whose signal slot was repointed at the canonical's)
            // to the canonical before reading %v's strength kickers and the
            // pulled/kicker resolution mode, so every member prints the
            // group's true drive strength.
            let canon = self.alias_canon_name(&name);
            if let Some(drivers) = self.module.strength_drivers.get(&canon).cloned() {
                let w = v.width.max(1);
                // Reuse the simulator's strength-resolve buffer across %v
                // evals instead of allocating a fresh resolved-driver Vec
                // each time (#1871 P2.3).
                let mut scratch = std::mem::take(&mut self.strength_resolve_scratch);
                self.eval_strength_drivers(
                    w,
                    drivers
                        .iter()
                        .map(|d| (d.s0 * 8 + d.s1, d.ctl.as_ref(), &d.value)),
                    &mut scratch,
                );
                self.strength_resolve_scratch = scratch;
                let wired_and = self.strength_resolution_mode(&canon);
                // §6.6.4: a trireg shows its drivers' strength while one
                // drives it. Its charge, the last entry, counts only where
                // they leave the bit at z or may do so (`L`, `H`).
                let drivers = match self.module.resolved_net_kinds.get(&canon) {
                    Some(super::elaborate::ResolvedNetKind::ChargeStorage(_)) => {
                        self.strength_resolve_scratch.len().saturating_sub(1)
                    }
                    _ => self.strength_resolve_scratch.len(),
                };
                let (lo, hi) = match Self::resolve_strength_bit(
                    &self.strength_resolve_scratch[..drivers],
                    0,
                    wired_and,
                ) {
                    Some((lo, hi)) if lo != 0 && hi != 0 => (lo, hi),
                    _ => Self::resolve_strength_bit(&self.strength_resolve_scratch, 0, wired_and)
                        .unwrap_or((0, 0)),
                };
                return Self::strength_text(lo, hi);
            }
            // §6.6.6: a supply net drives at supply strength.
            let supply = self.module.supply_nets.contains(&name)
                || self.module.supply_nets.contains(&canon);
            if supply {
                return match v.get_bit(0) {
                    LogicBit::Zero => "Su0".to_string(),
                    LogicBit::One => "Su1".to_string(),
                    LogicBit::Z => "HiZ".to_string(),
                    LogicBit::X => "SuX".to_string(),
                };
            }
        }
        // §6.6.3: an undriven tri0/tri1 bit is pulled.
        if let ExprKind::Ident(h) = &arg.kind
            && !self.module.resolved_net_kinds.is_empty()
        {
            let name = self.resolve_hier_name(h).into_owned();
            match (self.module.resolved_net_kinds.get(&name), v.get_bit(0)) {
                (Some(super::elaborate::ResolvedNetKind::Tri0), LogicBit::Zero) => {
                    return "Pu0".to_string();
                }
                (Some(super::elaborate::ResolvedNetKind::Tri1), LogicBit::One) => {
                    return "Pu1".to_string();
                }
                _ => {}
            }
        }
        let strengths: Option<(String, String)> = if let ExprKind::Ident(h) = &arg.kind {
            let name = self.resolve_hier_name(h);
            self.module
                .net_strengths
                .get(&*name)
                .or_else(|| {
                    h.path
                        .last()
                        .and_then(|s| self.module.net_strengths.get(&s.name.name))
                })
                .cloned()
        } else {
            None
        };
        let (s1, s0) = strengths.unwrap_or_default();
        let bit = v.to_bin_string().chars().last().unwrap_or('x');
        match bit {
            '1' => format!("{}1", abbrev(&s1)),
            '0' => format!("{}0", abbrev(&s0)),
            'z' | 'Z' => "HiZ".to_string(),
            _ => format!("{}X", abbrev(&s1)),
        }
    }

    /// §28.12: evaluate a net's strength drivers — `(s0, s1, on, value)`
    /// each, `on` the tristate control's truth (`None` when unknown), the
    /// value at the net's width `w` so an unsized fill (`'1`) covers it.
    /// Appends into `out` (which the caller clears) so a strength-resolved
    /// net can reuse one buffer across evaluations instead of allocating a
    /// fresh `Vec` every time its drivers are re-evaluated (#1871 P2.3).
    pub(super) fn eval_strength_drivers<'d>(
        &mut self,
        w: u32,
        drivers: impl Iterator<Item = (u8, Option<&'d Expression>, &'d Expression)>,
        out: &mut Vec<(i8, i8, Option<bool>, Value)>,
    ) {
        out.clear();
        for (code, ctl, value) in drivers {
            let on = match ctl {
                None => Some(true),
                Some(c) => {
                    let cv = self.eval_expr(c);
                    let bits = (0..cv.width.max(1) as usize).map(|k| cv.get_bit(k));
                    if bits.clone().any(|b| b == LogicBit::One) {
                        Some(true)
                    } else if bits.into_iter().all(|b| b == LogicBit::Zero) {
                        Some(false)
                    } else {
                        None
                    }
                }
            };
            if on == Some(false) {
                continue;
            }
            if let ExprKind::SystemCall(call) = &value.kind
                && call.name == "$__tranif_charge"
                && call.args.len() == 8
            {
                let (resolved, level) = self.switch_charge(&call.args);
                out.push((level, level, on, resolved));
                continue;
            }
            let v = self.eval_expr_ctx(value, w);
            out.push(((code / 8) as i8, (code % 8) as i8, on, v));
        }
    }

    /// §10.11: the canonical flat name of an aliased net member. `alias_canon`
    /// maps each non-canonical member of an aliasing group to the group's
    /// canonical net (the name drivers, supplies and delays are stored under);
    /// chains are already collapsed at elaboration, so a single lookup finds
    /// the ultimate canonical. A name with no alias entry is its own canonical.
    fn alias_canon_name(&self, name: &str) -> String {
        self.module
            .alias_canon
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    /// §28.12: the strength range bit `i` resolves to from evaluated
    /// drivers, on the scale -7 (Su0) .. 0 (HiZ) .. 7 (Su1): `(lo, hi)`, a
    /// single level for an unambiguous value, a span for an ambiguous one
    /// (`36X` is -3..6). A driver contributes its level for a 0 or 1, the
    /// span of both its levels for an x, nothing for a z, and its value-or-z
    /// (`L`/`H`) when its tristate control is unknown. Drivers combine by
    /// §28.12.2 (see `combine_strength`). `None` when nothing drives it.
    fn strength_resolution_mode(&self, name: &str) -> Option<bool> {
        match self.module.resolved_net_kinds.get(name) {
            Some(super::elaborate::ResolvedNetKind::Wand) => Some(true),
            Some(super::elaborate::ResolvedNetKind::Wor) => Some(false),
            _ => None,
        }
    }

    pub(super) fn resolve_strength_bit(
        ds: &[(i8, i8, Option<bool>, Value)],
        i: usize,
        wired_and: Option<bool>,
    ) -> Option<(i8, i8)> {
        let mut acc: Option<(i8, i8)> = None;
        for (s0, s1, on, v) in ds {
            // §5.7: an unsized `'1`/`'z`/`'x`/`'0` driver value is a FILL —
            // `get_bit` replicates it into the wider context. The old
            // bounds guard (`i < v.width else Zero`) instead clamped the
            // fill's value to bit 0, so `assign (weak0,weak1) n = '1;` on an
            // 8-bit net pulled only `n[0]` up (#1061).
            let b = v.get_bit(i);
            let mut r = match b {
                LogicBit::Zero => (-*s0, -*s0),
                LogicBit::One => (*s1, *s1),
                LogicBit::X => (-*s0, *s1),
                LogicBit::Z => continue,
            };
            if on.is_none() {
                r = (r.0.min(0), r.1.max(0));
            }
            if r == (0, 0) {
                continue;
            }
            acc = Some(match acc {
                None => r,
                Some(a) => Self::combine_strength(a, r, wired_and),
            });
        }
        acc
    }

    /// The logic value of a resolved strength range.
    pub(super) fn strength_value_bit(r: Option<(i8, i8)>) -> LogicBit {
        match r {
            None | Some((0, 0)) => LogicBit::Z,
            Some((lo, _)) if lo > 0 => LogicBit::One,
            Some((_, hi)) if hi < 0 => LogicBit::Zero,
            _ => LogicBit::X,
        }
    }

    /// §28.12.2: combine two strength ranges point by point in O(1).
    pub(super) fn combine_strength(a: (i8, i8), b: (i8, i8), wired_and: Option<bool>) -> (i8, i8) {
        if a.0 > a.1 || b.0 > b.1 {
            return (i8::MAX, i8::MIN);
        }
        let (a0, a1) = (a.0 as i16, a.1 as i16);
        let (b0, b1) = (b.0 as i16, b.1 as i16);
        let (mut lo, mut hi) = (i8::MAX, i8::MIN);
        let mut include = |x: i16| {
            let x = x as i8;
            lo = lo.min(x);
            hi = hi.max(x);
        };
        let min_abs = |l: i16, h: i16| -> i16 {
            if l <= 0 && h >= 0 {
                0
            } else {
                l.abs().min(h.abs())
            }
        };
        let mb = min_abs(b0, b1);
        if a0 < -mb {
            include(a0);
            include(a1.min(-(mb + 1)));
        }
        if a1 > mb {
            include(a0.max(mb + 1));
            include(a1);
        }
        let ma = min_abs(a0, a1);
        if b0 < -ma {
            include(b0);
            include(b1.min(-(ma + 1)));
        }
        if b1 > ma {
            include(b0.max(ma + 1));
            include(b1);
        }
        let a_pos = (a0.max(0), a1);
        let a_neg = ((-a1).max(0), -a0);
        let b_pos = (b0.max(0), b1);
        let b_neg = ((-b1).max(0), -b0);
        let (pp0, pp1) = (a_pos.0.max(b_pos.0), a_pos.1.min(b_pos.1));
        if pp0 <= pp1 {
            include(pp0);
            include(pp1);
        }
        let (nn0, nn1) = (a_neg.0.max(b_neg.0), a_neg.1.min(b_neg.1));
        if nn0 <= nn1 {
            include(-nn1);
            include(-nn0);
        }
        for (o0, o1) in [
            (a_pos.0.max(b_neg.0), a_pos.1.min(b_neg.1)),
            (a_neg.0.max(b_pos.0), a_neg.1.min(b_pos.1)),
        ] {
            if o0 <= o1 {
                match wired_and {
                    None => {
                        include(-o1);
                        include(o1);
                    }
                    Some(true) => {
                        include(-o1);
                        include(-o0);
                    }
                    Some(false) => {
                        include(o0);
                        include(o1);
                    }
                }
            }
        }
        (lo, hi)
    }

    /// §21.2.1.5: the `%v` text of strength range `(lo, hi)`.
    pub(super) fn strength_text(lo: i8, hi: i8) -> String {
        const NAMES: [&str; 8] = ["Hi", "Sm", "Me", "We", "La", "Pu", "St", "Su"];
        let n = |l: i8| NAMES[l.unsigned_abs().min(7) as usize];
        match (lo, hi) {
            (0, 0) => "HiZ".to_string(),
            (l, h) if l == h && l < 0 => format!("{}0", n(l)),
            (l, h) if l == h => format!("{}1", n(h)),
            (l, h) if l < 0 && h > 0 && -l == h => format!("{}X", n(h)),
            (l, h) if l < 0 && h > 0 => format!("{}{}X", -l, h),
            (l, 0) => format!("{}L", n(l)),
            (0, h) => format!("{}H", n(h)),
            // A one-valued span names its stronger level first (`651`).
            (l, h) if h < 0 => format!("{}{}0", -l, -h),
            (l, h) => format!("{}{}1", h, l),
        }
    }

    /// Re-resolve `prop`'s packed width against the class parameters bound
    /// on the instance `handle` points at.
    ///
    /// Elaboration records ONE width per class — the width under the class's
    /// default parameter values — because `ElaboratedClass` is keyed by
    /// base-class name. For `class box #(parameter int W = 8); bit [W-1:0]
    /// data;` that made `box#(16)` report 8 bits and truncate every store
    /// through `fit_class_prop`. Class value parameters are bound as
    /// INSTANCE PROPERTIES at construction (§8.25, see
    /// `instantiate_class_with_type_args`), so the instance already carries
    /// this specialization's `W` — read the width back off the retained
    /// declared type using those bindings.
    ///
    /// Deliberately narrow: only packed integer-vector declarations whose
    /// range is not already all-literal are re-resolved. Typedef'd, struct,
    /// enum and union properties would need the elaboration-time typedef
    /// table, which is not reachable here, so they keep the elaborated width
    /// rather than risk a wrong one.
    pub(super) fn class_chain_has_value_params(&self, start_class: &str) -> bool {
        let mut cur = Some(start_class);
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(c) = self.module.classes.get(cn) else {
                break;
            };
            if c.param_order.iter().any(|p| !c.type_param_names.contains(p)) {
                return true;
            }
            cur = c.extends.as_deref();
        }
        false
    }

    /// §8.25: whether any class in `start_class`'s extends chain declares a
    /// TYPE parameter. A range sized through one (`logic [$bits(TD)-1:0]`)
    /// binds per specialization exactly like a value-parameter range, so the
    /// width queries that defer to the per-object path for value params must
    /// defer for type params too.
    pub(super) fn class_chain_has_type_params(&self, start_class: &str) -> bool {
        let mut cur = Some(start_class);
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(c) = self.module.classes.get(cn) else {
                break;
            };
            if !c.type_param_names.is_empty() {
                return true;
            }
            cur = c.extends.as_deref();
        }
        false
    }

    /// Whether `pred` holds for a packed range of `dt`: its own packed
    /// dimensions and, for a packed struct or union, those of every member,
    /// nested structs included. A member naming a typedef counts only its
    /// own dimensions (the typedef's width is fixed).
    pub(super) fn packed_layout_any_range(
        dt: &DataType,
        depth: u32,
        pred: &mut dyn FnMut(&Expression, &Expression) -> bool,
    ) -> bool {
        fn dims_any(
            dims: &[crate::ast::types::PackedDimension],
            pred: &mut dyn FnMut(&Expression, &Expression) -> bool,
        ) -> bool {
            dims.iter().any(|d| {
                matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                    if pred(left, right))
            })
        }
        if depth > 16 {
            return false;
        }
        match dt {
            DataType::IntegerVector { dimensions, .. }
            | DataType::Implicit { dimensions, .. }
            | DataType::TypeReference { dimensions, .. } => dims_any(dimensions, pred),
            DataType::Enum(en) => {
                dims_any(&en.dimensions, pred)
                    || en
                        .base_type
                        .as_deref()
                        .is_some_and(|b| Self::packed_layout_any_range(b, depth + 1, pred))
            }
            DataType::Struct(su) => Self::packed_struct_any_range(su, depth, pred),
            _ => false,
        }
    }

    /// [`Self::packed_layout_any_range`] for a packed struct or union.
    pub(super) fn packed_struct_any_range(
        su: &crate::ast::types::StructUnionType,
        depth: u32,
        pred: &mut dyn FnMut(&Expression, &Expression) -> bool,
    ) -> bool {
        su.packed
            && depth <= 16
            && (su.dimensions.iter().any(|d| {
                matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                    if pred(left, right))
            }) || su
                .members
                .iter()
                .any(|m| Self::packed_layout_any_range(&m.data_type, depth + 1, pred)))
    }

    /// Whether a packed range of `su` reads a name no design constant binds
    /// (a class value parameter).
    pub(super) fn packed_struct_reads_unbound(su: &crate::ast::types::StructUnionType) -> bool {
        Self::packed_struct_any_range(su, 0, &mut |l, r| {
            crate::elaborate::const_eval_i64_with_params(l, None).is_none()
                || crate::elaborate::const_eval_i64_with_params(r, None).is_none()
        })
    }

    /// §7.2.1, §8.25: `su`, a struct declared in the class of object
    /// `handle`, with every packed range that reads a class value parameter
    /// folded under that object's values, so its layout is the object's.
    pub(super) fn struct_for_object(
        &self,
        handle: usize,
        su: crate::ast::types::StructUnionType,
    ) -> crate::ast::types::StructUnionType {
        // A class with no value parameter (the common case) answers from
        // the cached parameter-name list, before any range is evaluated.
        let has_value_params = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .is_some_and(|inst| !self.instance_value_param_names(&inst.class_name).is_empty());
        if !has_value_params || !Self::packed_struct_reads_unbound(&su) {
            return su;
        }
        let values: HashMap<String, Value> =
            self.instance_value_params(handle).into_iter().collect();
        if values.is_empty() {
            return su;
        }
        let env = self.instance_param_env(&values);
        self.fold_struct_dims(&su, &env).0
    }

    /// §8.25: the width of `prop` in the object `handle` when the packed range
    /// `decl_class` declares for it reads a class value parameter. `None` when
    /// the declared width stands: the range reads no such parameter, the object
    /// holds none, or a bound does not evaluate from the object's parameters
    /// alone.
    pub(super) fn respec_packed_width(
        &self,
        decl_class: &str,
        handle: usize,
        prop: &str,
    ) -> Option<u32> {
        // Fast reject for the overwhelmingly common case (no dimensions, or a
        // literal range that already elaborated correctly): a borrowed lookup.
        let known = self
            .spec_prop_is_dyn
            .borrow()
            .get(decl_class)
            .and_then(|m| m.get(prop))
            .copied();
        if known == Some(false) {
            return None;
        }
        let note = |v: bool| {
            self.spec_prop_is_dyn
                .borrow_mut()
                .entry(decl_class.to_string())
                .or_default()
                .insert(prop.to_string(), v);
        };
        // §8.25: a chain parameterized only by TYPE parameters sizes ranges
        // dynamically too (`logic [$bits(TD)-1:0]`), so the gate passes for
        // those; the per-property `is_dyn` classification below still rejects
        // every property whose ranges fold statically.
        if !self.class_chain_has_value_params(decl_class)
            && !self.class_chain_has_type_params(decl_class)
        {
            note(false);
            return None;
        }
        let cd = self.module.classes.get(decl_class)?;
        let dt = self.class_prop_decl_type(cd, prop);
        // §7.2.1, §8.25: a packed struct (a class typedef, members inlined
        // at startup) whose member ranges read a class value parameter is
        // sized per object too, like a vector.
        let is_struct = matches!(dt, Some(DataType::Struct(su)) if su.packed);
        let dims: &[crate::ast::types::PackedDimension] = match dt {
            Some(DataType::IntegerVector { dimensions, .. }) if !dimensions.is_empty() => {
                dimensions
            }
            Some(DataType::Implicit { dimensions, .. }) if !dimensions.is_empty() => dimensions,
            Some(DataType::Struct(su)) if su.packed => &su.dimensions,
            _ => {
                note(false);
                return None;
            }
        };
        // Classify once: const-eval'ing the range on every store would defeat
        // the point of caching the width.
        let is_dyn = match known {
            Some(v) => v,
            None => {
                let v = match dt {
                    Some(sdt) if is_struct => Self::packed_layout_any_range(sdt, 0, &mut |l, r| {
                        crate::elaborate::const_eval_i64_with_params(l, None).is_none()
                            || crate::elaborate::const_eval_i64_with_params(r, None).is_none()
                    }),
                    _ => self.packed_dims_name_class_param(decl_class, dims) || dims.iter().any(|d| {
                        matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                            if crate::elaborate::const_eval_i64_with_params(left, None).is_none()
                                || crate::elaborate::const_eval_i64_with_params(right, None).is_none())
                    }),
                };
                note(v);
                v
            }
        };
        if !is_dyn {
            return None;
        }
        let dt = dt?;
        let inst = self.heap.get(handle)?.as_ref()?;
        // Looked up through the object's own values: this runs on every store,
        // and a parameter can be a structure of thousands of bits.
        let names = self.instance_value_param_names(decl_class);
        let values: Vec<Option<&Value>> =
            names.iter().map(|n| inst.get_unslotted_prop(n)).collect();
        // §8.25: a range that reads a TYPE parameter (`[$bits(TD)-1:0]`) must
        // be sized per object by the concrete type the specialization selects,
        // so fold those widths into BOTH the cache key (a `half_t`-sized
        // property must not cache as its `byte` default) and the resolution
        // env (mirroring `resolve_prop_packed_width`'s overlay).
        let type_widths = self.instance_type_param_widths(handle);
        if values.iter().all(Option::is_none) && type_widths.is_empty() {
            return None;
        }
        // Owned view used both as the cache key (hash + row match) and the
        // stored `params`: value params, then the type-param widths.
        let owned: Vec<Option<Value>> = {
            let mut v: Vec<Option<Value>> =
                values.iter().map(|o| o.cloned()).collect();
            for (_, w) in &type_widths {
                v.push(Some(Value::from_u64(u64::from(*w), *w)));
            }
            v
        };
        let key = {
            let cache = self.spec_prop_width_cache.borrow();
            let key = std::hash::BuildHasher::hash_one(cache.hasher(), (decl_class, prop, &owned));
            let hit = cache.get(&key).and_then(|rows| {
                rows.iter().find(|row| {
                    row.class == decl_class
                        && row.prop == prop
                        && row
                            .params
                            .iter()
                            .map(Option::as_ref)
                            .eq(owned.iter().map(Option::as_ref))
                })
            });
            if let Some(row) = hit {
                return row.width;
            }
            key
        };
        let mut params: HashMap<String, Value> = names
            .iter()
            .zip(&values)
            .filter_map(|(n, v)| Some((n.clone(), (*v)?.clone())))
            .collect();
        for (tp, w) in &type_widths {
            params.insert(tp.clone(), Value::from_u64(u64::from(*w), *w));
        }
        // The instance carries only the CLASS parameters. A range that also
        // references an enclosing-scope parameter (`bit [W+MW-1:0]`) cannot be
        // fully evaluated here, and `resolve_type_width` SKIPS a dimension it
        // cannot evaluate rather than failing — which would silently hand back
        // 1 and undo the elaboration-time width. Only override when every
        // range bound actually resolves against these bindings.
        let all_resolved = if is_struct {
            !Self::packed_layout_any_range(dt, 0, &mut |l, r| {
                crate::elaborate::const_eval_i64_with_params(l, Some(&params)).is_none()
                    || crate::elaborate::const_eval_i64_with_params(r, Some(&params)).is_none()
            })
        } else {
            dims.iter().all(|d| match d {
                crate::ast::types::PackedDimension::Range { left, right, .. } => {
                    crate::elaborate::const_eval_i64_with_params(left, Some(&params)).is_some()
                        && crate::elaborate::const_eval_i64_with_params(right, Some(&params))
                            .is_some()
                }
                _ => true,
            })
        };
        let out = if all_resolved {
            // A struct member may name a design typedef (its width table).
            let w = if is_struct {
                resolve_type_width(dt, Some(&params), Some(&self.module.typedefs))
            } else {
                crate::elaborate::resolve_type_width(dt, Some(&params), None)
            };
            Some(w).filter(|w| *w > 0)
        } else {
            None
        };
        self.spec_width_param_copies
            .set(self.spec_width_param_copies.get() + params.len() as u64);
        self.spec_prop_width_cache
            .borrow_mut()
            .entry(key)
            .or_default()
            .push(SpecPropWidth {
                class: decl_class.to_string(),
                prop: prop.to_string(),
                params: owned,
                width: out,
            });
        out
    }

    pub(super) fn class_prop_width(&self, class_name: &str, prop: &str) -> Option<u32> {
        self.class_prop_width_impl(class_name, None, prop)
    }

    /// Declared width of `prop`, walking the `extends` chain to the class that
    /// declares it. When `handle` is given, a property whose packed range
    /// depends on a class parameter is re-resolved against THAT instance's
    /// parameter bindings — see `respec_packed_width`.
    pub(super) fn class_prop_width_impl(
        &self,
        class_name: &str,
        handle: Option<usize>,
        prop: &str,
    ) -> Option<u32> {
        // §8.14: a hidden base property has a qualified storage key.
        let storage_prop = prop;
        let (class_name, prop) = prop.rsplit_once("::").unwrap_or((class_name, prop));
        let memo = self
            .prop_width_memo
            .borrow()
            .get(class_name)
            .and_then(|m| m.get(prop))
            .copied();
        let fixed = match memo {
            Some(v) => v,
            None => {
                let v = self.class_prop_width_fixed(class_name, prop);
                self.prop_width_memo
                    .borrow_mut()
                    .entry(class_name.to_string())
                    .or_default()
                    .insert(prop.to_string(), v);
                v
            }
        };
        if let Some(w) = fixed {
            return w;
        }
        let owners = self.prop_owners(class_name);
        {
            let (cn, cd) = owners.get(prop)?;
            let cn = cn.as_str();
            if let Some(sig) = cd.properties.get(prop) {
                if sig.is_real
                    || self.class_prop_decl_type(cd, prop).is_some_and(|dt| {
                        super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
                    })
                    || sig
                        .type_name
                        .as_ref()
                        .is_some_and(|t| self.module.classes.contains_key(t.as_str()))
                {
                    return None;
                }
                if cd.string_properties.contains(prop)
                    || self.class_prop_typedef_is_string(cd, prop)
                {
                    return None;
                }
                // A property whose type is a TYPE PARAMETER (`class C#(type T);
                // T value;`) has no width of its own — the width is whatever
                // the parameter is BOUND to on this object. Resolve the binding
                // and clamp to the concrete type; `concrete_type_width` returns
                // None for the cases that must stay unclamped (a `string`,
                // whose leading chars truncation would drop; a class handle; a
                // real; an unresolvable binding), preserving the previous
                // behavior exactly for those.
                //
                // Without a handle there is no instance to read the binding
                // from, so the static path keeps the old conservative answer.
                if sig
                    .type_name
                    .as_ref()
                    .is_some_and(|t| cd.type_param_names.contains(t))
                {
                    let h = handle?;
                    let concrete = self.class_prop_type_name(h, storage_prop)?;
                    let w = self.concrete_type_width(&concrete)?;
                    // §7.4.1: `T [1:0] k;` is a packed array of the bound type.
                    if let Some(DataType::TypeReference { dimensions, .. }) =
                        cd.property_types.get(prop)
                        && !dimensions.is_empty()
                    {
                        let params = self.instance_param_scope(h);
                        let mut n: u64 = 1;
                        for d in dimensions {
                            let crate::ast::types::PackedDimension::Range { left, right, .. } = d
                            else {
                                return Some(w);
                            };
                            let (Some(l), Some(r)) = (
                                crate::elaborate::const_eval_i64_with_params(left, Some(&params)),
                                crate::elaborate::const_eval_i64_with_params(right, Some(&params)),
                            ) else {
                                return Some(w);
                            };
                            n = n.saturating_mul((l - r).unsigned_abs() + 1);
                        }
                        return u32::try_from(u64::from(w).saturating_mul(n)).ok();
                    }
                    return Some(w);
                }
                if let Some(h) = handle {
                    if let Some(instance) = self.heap.get(h).and_then(Option::as_deref)
                        && let Some(width) = self.instance_scoped_property_width(cd, prop, instance)
                    {
                        return Some(width);
                    }
                    // §8.25/§7.2: a packed struct or enum whose members name
                    // a type parameter is sized by this object's bindings.
                    if Self::agg_names_type_param(cd, prop)
                        && let Some(dt) = cd.property_types.get(prop)
                        && let Some(b) =
                            self.bind_type_params_in(dt, &|n| self.obj_type_param(h, cn, n))
                    {
                        let params = self.instance_param_scope(h);
                        let w = resolve_type_width(&b, Some(&params), Some(&self.module.typedefs));
                        return Some(w).filter(|w| *w > 0);
                    }
                    if let Some(w) = self.respec_packed_width(&cn, h, prop) {
                        return Some(w);
                    }
                }
                return Some(sig.width).filter(|w| *w > 0);
            }
        }
        None
    }

    /// §7.2.1, §7.4.1: how the declared range of the integral property
    /// `prop` of `class_name` places a select through a handle, where `w` is
    /// its fixed width when known (`class_prop_width_fixed`):
    /// `Some(Some((left, right)))` for a vector of one packed dimension
    /// (`logic [8:1]`) and `[w-1:0]` for an integral type with no packed
    /// dimension; `Some(None)` for a vector declared `[L:0]` whose width is
    /// fixed per specialization, whose labels count from 0 in each. None for
    /// any other type: more than one packed dimension, a packed array of
    /// structs, a real or a string.
    pub(super) fn class_prop_range(
        &self,
        class_name: &str,
        prop: &str,
        w: Option<u32>,
    ) -> Option<Option<(i64, i64)>> {
        use crate::ast::types::PackedDimension;
        use crate::elaborate::const_eval_i64_with_params as eval;
        let owners = self.prop_owners(class_name);
        let (_, cd) = owners.get(prop)?;
        let sig = cd.properties.get(prop)?;
        if sig.is_real || cd.string_properties.contains(prop) {
            return None;
        }
        // Through typedefs to the type the property is, as long as none on
        // the way adds dimensions of its own.
        let mut dt = self.class_prop_decl_type(cd, prop)?;
        for _ in 0..16 {
            let DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } = dt
            else {
                break;
            };
            if !dimensions.is_empty() || !type_args.is_empty() {
                return None;
            }
            dt = if name.has_scope() {
                crate::compiler::elaborate::lookup_scoped_type(name, &self.module.typedef_types)?
            } else {
                self.module.typedef_types.get(&name.name.name)?
            };
        }
        let zero_based = |w: u32| (w > 0).then_some(Some((i64::from(w) - 1, 0)));
        match dt {
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                match dimensions.as_slice() {
                    [] => Some(Some((0, 0))),
                    [PackedDimension::Range { left, right, .. }] => {
                        match (eval(left, None), eval(right, None), w) {
                            (Some(l), Some(r), w) => (w
                                .is_none_or(|w| l.abs_diff(r) + 1 == u64::from(w)))
                            .then_some(Some((l, r))),
                            (None, Some(0), Some(w)) => zero_based(w),
                            (None, Some(0), None) => Some(None),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            DataType::IntegerAtom { .. } => zero_based(crate::elaborate::resolve_type_width(
                dt,
                None,
                Some(&self.module.typedefs),
            )),
            DataType::Enum(_) => zero_based(w?),
            DataType::Struct(su) if su.packed => zero_based(w?),
            _ => None,
        }
    }

    /// `class_prop_width_impl`'s answer when it cannot depend on the instance
    /// (the class tables are fixed at run time): `Some(answer)`, or `None`
    /// for a type-parameter-typed property or a packed range sized by a
    /// class parameter.
    pub(super) fn class_prop_width_fixed(
        &self,
        class_name: &str,
        prop: &str,
    ) -> Option<Option<u32>> {
        let owners = self.prop_owners(class_name);
        let Some((cn, cd)) = owners.get(prop) else {
            return Some(None);
        };
        let Some(sig) = cd.properties.get(prop) else {
            return Some(None);
        };
        if sig.is_real
            || self.class_prop_decl_type(cd, prop).is_some_and(|dt| {
                super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
            })
            || sig
                .type_name
                .as_ref()
                .is_some_and(|t| self.module.classes.contains_key(t.as_str()))
            || cd.string_properties.contains(prop)
            || self.class_prop_typedef_is_string(cd, prop)
        {
            return Some(None);
        }
        if sig
            .type_name
            .as_ref()
            .is_some_and(|t| cd.type_param_names.contains(t))
            || Self::agg_names_type_param(cd, prop)
        {
            return None;
        }
        let raw_dt = cd.property_types.get(prop);
        let decl_dt = self.class_prop_decl_type(cd, prop);
        if Self::property_type_names_specialization(decl_dt) {
            return None;
        }
        let resolved_typedef = matches!(raw_dt, Some(DataType::TypeReference { dimensions, type_args, .. }) if dimensions.is_empty() && type_args.is_empty())
            && decl_dt.is_some_and(|resolved| !std::ptr::eq(resolved, raw_dt.unwrap()));
        let dims = match decl_dt {
            Some(DataType::IntegerVector { dimensions, .. }) if !dimensions.is_empty() => {
                Some(dimensions)
            }
            Some(DataType::Implicit { dimensions, .. }) if !dimensions.is_empty() => {
                Some(dimensions)
            }
            _ => None,
        };
        let has_param_dims = dims.is_some_and(|dims| {
            self.packed_dims_name_class_param(cn, dims) || dims.iter().any(|d| {
                matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                    if crate::elaborate::const_eval_i64_with_params(left, None).is_none()
                        || crate::elaborate::const_eval_i64_with_params(right, None).is_none())
            })
        }) || decl_dt.is_some_and(|dt| {
            // §7.2.1, §8.25: a packed struct laid out by a class value
            // parameter (see `respec_packed_width`).
            matches!(dt, DataType::Struct(su) if su.packed)
                && Self::packed_layout_any_range(dt, 0, &mut |l, r| {
                    crate::elaborate::const_eval_i64_with_params(l, None).is_none()
                        || crate::elaborate::const_eval_i64_with_params(r, None).is_none()
                })
        });
        if has_param_dims
            && (self.class_chain_has_value_params(cn.as_str())
                || self.class_chain_has_type_params(cn.as_str()))
        {
            return None;
        }
        if resolved_typedef
            && !has_param_dims
            && let Some(dt) = decl_dt
            && (dims.is_some()
                || matches!(self.resolve_dt(dt), DataType::Struct(su) if su.packed))
        {
            let w = crate::elaborate::resolve_type_width(dt, None, Some(&self.module.typedefs));
            if w > 0 && w != sig.width {
                return Some(Some(w));
            }
        }
        Some(Some(sig.width).filter(|w| *w > 0))
    }

    /// Where each property of `class_name`'s `extends` chain is declared:
    /// the first class that declares it, as a chain walk finds it (the walk
    /// stops at a class missing from the table). Built once per class; the
    /// class tables are fixed at run time.
    pub(super) fn prop_owners(&self, class_name: &str) -> std::rc::Rc<PropOwners> {
        if let Some(hit) = self.prop_owner_index.borrow().get(class_name) {
            return hit.clone();
        }
        let mut owners: PropOwners = HashMap::default();
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            for p in cd.properties.keys() {
                owners
                    .entry(p.clone())
                    .or_insert_with(|| (cn.to_string(), cd.clone()));
            }
            cur = cd.extends.as_deref();
        }
        let owners = std::rc::Rc::new(owners);
        self.prop_owner_index
            .borrow_mut()
            .insert(class_name.to_string(), owners.clone());
        owners
    }

    /// An explicitly class-qualified property in an instance method uses the
    /// current receiver, with property hiding resolved from the named class.
    pub(super) fn class_qualified_instance_value(
        &mut self,
        scope: &str,
        name: &str,
    ) -> Option<Value> {
        let (handle, key) = self.class_qualified_instance_key(scope, name)?;
        self.read_whole_struct_class_prop(handle, &key).or_else(|| {
            self.heap
                .get(handle)?
                .as_ref()?
                .read_prop(&key)
                .cloned()
        })
    }

    /// §8.23: the object and the property key that `scope::name` names in an
    /// instance method when `scope` is the method's class or one of its
    /// bases and `name` an instance property: the current object, and the
    /// declaration `scope` sees (§8.14).
    pub(super) fn class_qualified_instance_key(
        &self,
        scope: &str,
        name: &str,
    ) -> Option<(usize, String)> {
        // A static method runs with a null `this`: no instance to read.
        let handle = self.this_stack.last().copied().flatten().filter(|&h| h != 0)?;
        let lexical_class = self.class_context_stack.last()?.as_deref()?;
        // The parser also uses member access for a dotted object reference.
        // A visible value declaration supplies that receiver in the usual way.
        if !self.class_is_a(lexical_class, scope)
            || self.method_local_shadows(scope)
            || self.prop_owners(lexical_class).contains_key(scope)
        {
            return None;
        }
        let owners = self.prop_owners(scope);
        let (_, decl) = owners.get(name)?;
        // A static property or a class constant has one cell for the class.
        if decl.static_properties.contains(name)
            || decl.param_defaults.iter().any(|(p, _)| p == name)
        {
            return None;
        }
        let key = self
            .shadowed_prop_key_in(scope, handle, name)
            .unwrap_or_else(|| name.to_string());
        Some((handle, key))
    }

    /// §8.23: `expr` with its class-qualified root (`storage::arr` of
    /// `storage::arr[1]`, `storage::s` of `storage::s.f`, or `storage::depth`
    /// itself) written as a member of `this` under the key
    /// `class_qualified_instance_key` resolves, so the select, member, call
    /// and assignment paths of `this.<member>` reach that declaration.
    pub(super) fn class_qualified_canon(&self, expr: &Expression) -> Option<Expression> {
        let rebuilt = match &expr.kind {
            ExprKind::MemberAccess(bx_member_access) => {let (inner, member) = (&bx_member_access.expr, &bx_member_access.member);
                if let ExprKind::Ident(h) = &inner.kind {
                    if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
                        return None;
                    }
                    let scope = &h.path[0].name.name;
                    if !matches!(self.this_stack.last(), Some(Some(_)))
                        || !self.module.classes.contains_key(scope)
                    {
                        return None;
                    }
                    let (_, key) = self.class_qualified_instance_key(scope, &member.name)?;
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(Expression::new(ExprKind::This, inner.span)),
                        member: crate::ast::Identifier {
                            name: key,
                            span: member.span,
                        },
                        scoped: false,
                    }))
                } else {
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(self.class_qualified_canon(inner)?),
                        member: member.clone(),
                        scoped: false,
                    }))
                }
            }
            ExprKind::Index { expr: inner, index } => ExprKind::Index {
                expr: Box::new(self.class_qualified_canon(inner)?),
                index: index.clone(),
            },
            _ => return None,
        };
        Some(Expression::new(rebuilt, expr.span))
    }

    /// Declared width of `prop` on the object `handle` points at, resolved
    /// against the parameters bound on that instance so `box#(16)` and
    /// `box#(8)` each report their own width.
    pub(super) fn heap_prop_width(&self, handle: usize, prop: &str) -> Option<u32> {
        let inst = self.heap.get(handle)?.as_ref()?;
        self.class_prop_width_impl(&inst.class_name, Some(handle), prop)
    }

    /// Clamp `val` to a class property's declared width. Values that already
    /// fit are returned unchanged, so nothing is disturbed for the common case.
    /// §8.10: the storage key a reference to `name` must use when the property
    /// is SHADOWED — declared by more than one class in the current object's
    /// chain. Each declaration is its own variable: a base method's `s` names
    /// the base's copy even when the object's leaf class re-declares `s`. The
    /// viewing class is the executing method's DECLARING class (the context
    /// stack); `from_super` starts one class higher, which is what makes
    /// `super.s` skip the leaf's declaration. `None` keeps the bare-name path:
    /// unshadowed names, external accesses, and the leaf-most declarer's own
    /// methods all store under the bare key.
    pub(super) fn shadowed_prop_key(&self, name: &str, from_super: bool) -> Option<String> {
        if self.shadowed_prop_names.is_empty() || !self.shadowed_prop_names.contains(name) {
            return None;
        }
        let ctx = self.class_context_stack.last().cloned().flatten()?;
        let viewing = if from_super {
            self.module.classes.get(&ctx)?.extends.clone()?
        } else {
            ctx
        };
        let handle = self.this_stack.last().copied().flatten()?;
        self.shadowed_prop_key_in(&viewing, handle, name)
    }

    /// `shadowed_prop_key` of object `handle` seen from class `viewing`
    /// (a reference's declared class, §8.14), whether or not it is `this`.
    pub(super) fn shadowed_prop_key_in(
        &self,
        viewing: &str,
        handle: usize,
        name: &str,
    ) -> Option<String> {
        if self.shadowed_prop_names.is_empty() || !self.shadowed_prop_names.contains(name) {
            return None;
        }
        // Nearest declarer at or above the viewing class.
        let mut cur = Some(viewing.to_string());
        let mut target: Option<String> = None;
        while let Some(cn) = cur {
            let cd = self.module.classes.get(&cn)?;
            if cd.properties.contains_key(name) {
                target = Some(cn);
                break;
            }
            cur = cd.extends.clone();
        }
        let target = target?;
        // The leaf-most declarer for the object.
        let leaf = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string())?;
        let mut cur = Some(leaf);
        while let Some(cn) = cur {
            let cd = self.module.classes.get(&cn)?;
            if cd.properties.contains_key(name) {
                return if cn == target {
                    None
                } else {
                    Some(format!("{}::{}", target, name))
                };
            }
            cur = cd.extends.clone();
        }
        None
    }

    pub(super) fn fit_class_prop(&self, handle: usize, prop: &str, val: &Value) -> Value {
        if let Some(fitted) = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .and_then(|inst| inst.fit_slotted(prop, val))
        {
            return fitted;
        }
        // §10.7: every integral store takes the destination's signedness,
        // including stores whose width already matches the declaration.
        if val.is_real {
            // §6.12.2: a real into an INTEGRAL property rounds to its declared
            // width (`heap_prop_width` is None for a real, string or handle
            // property, which keep the value).
            return match self.heap_prop_width(handle, prop) {
                Some(w) => {
                    let mut f = Self::real_to_int(val.to_f64(), w);
                    f.is_signed = self.class_prop_signed_of(handle, prop);
                    f
                }
                None => {
                    if self.may_name_real_class_prop(prop) && self.class_prop_shortreal(handle, prop) {
                        Value::from_f64(val.to_f64() as f32 as f64)
                    } else {
                        val.clone()
                    }
                }
            };
        }
        let fitted = match self.heap_prop_width(handle, prop) {
            Some(w) => {
                let mut fitted = val.resize_for_assign(w);
                fitted.is_signed = self.class_prop_signed_of(handle, prop);
                fitted
            }
            None => {
                if self.may_name_real_class_prop(prop) {
                    if self.class_prop_shortreal(handle, prop) {
                        return Value::from_f64(val.to_f64() as f32 as f64);
                    }
                    if self.class_prop_is_real(handle, prop) {
                        return Value::from_f64(val.to_f64());
                    }
                }
                val.clone()
            }
        };
        // §6.11.1/§10.7: a 2-state property drops X/Z on every write.
        if fitted.has_xz() && self.class_prop_two_state(handle, prop) {
            return fitted.to_two_state();
        }
        fitted
    }

    /// Whether property `prop` of the object `handle` is declared with a
    /// 2-state type (`bit`, `int`, a typedef of one, ...).
    pub(super) fn class_prop_two_state(&self, handle: usize, prop: &str) -> bool {
        let Some(Some(inst)) = self.heap.get(handle) else {
            return false;
        };
        let (start, prop) = prop
            .rsplit_once("::")
            .unwrap_or((inst.class_name.as_str(), prop));
        let mut cur = Some(start);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                return false;
            };
            if let Some(dt) = cd.property_types.get(prop) {
                // A class-local typedef first, then the design's.
                let dt = match dt {
                    DataType::TypeReference { name, .. } => {
                        cd.typedef_targets.get(&name.name.name).unwrap_or(dt)
                    }
                    _ => dt,
                };
                // §8.25: the state domain of a type parameter belongs to
                // this object, including when another specialization calls it.
                let bound =
                    self.bind_type_params_in(dt, &|name| self.obj_type_param(handle, cn, name));
                return super::elaborate::is_type_two_state_resolved(
                    bound.as_ref().unwrap_or(dt),
                    &self.module.typedef_types,
                );
            }
            if cd.properties.contains_key(prop) {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// Whether some class declares a property `prop` (or `C::prop`) that can
    /// hold a `real`: one declared real, or one typed by a class type
    /// parameter (`class_real_props`). Keeps the declared-type walks below
    /// off the assignments that cannot name one.
    #[inline]
    pub(super) fn may_name_real_class_prop(&self, prop: &str) -> bool {
        if self.class_real_props.is_empty() {
            return false;
        }
        let leaf = prop.rsplit_once("::").map_or(prop, |(_, l)| l);
        self.class_real_props.contains(leaf)
    }

    /// The `class_real_props` of a design: the class properties declared
    /// `real`, `shortreal` or `realtime` (or a typedef of one), or typed by a
    /// class type parameter, which a specialization can bind to one.
    pub(super) fn collect_class_real_props(module: &ElaboratedModule) -> HashSet<String> {
        let mut out = HashSet::default();
        for cd in module.classes.values() {
            for (name, dt) in cd.property_types.iter() {
                let real = match dt {
                    DataType::TypeReference { name: tn, .. } => {
                        cd.type_param_names.iter().any(|t| *t == tn.name.name)
                            || cd.typedef_targets.get(&tn.name.name).is_some_and(|t| {
                                super::elaborate::is_type_real_resolved(t, &module.typedef_types)
                            })
                            || super::elaborate::is_type_real_resolved(dt, &module.typedef_types)
                    }
                    _ => super::elaborate::is_type_real_resolved(dt, &module.typedef_types),
                };
                if real {
                    out.insert(name.clone());
                }
            }
        }
        out
    }

    /// Whether property `prop` of the object `handle` is declared `real`
    /// (or a typedef of one). The twin of `class_prop_two_state`: a real
    /// property has no integral width, so `class_prop_width_impl` answers
    /// None for it and a caller that must still size a store (an NBA
    /// lvalue) needs the real-ness itself.
    pub(super) fn class_prop_is_real(&self, handle: usize, prop: &str) -> bool {
        let Some(Some(inst)) = self.heap.get(handle) else {
            return false;
        };
        let (start, prop) = prop
            .rsplit_once("::")
            .unwrap_or((inst.class_name.as_str(), prop));
        self.class_prop_is_real_in(start, prop, handle)
    }

    /// The declared-type walk behind `class_prop_is_real`, started from a
    /// class NAME — for an owner-qualified static (`C::prop`) where no
    /// object exists. `handle` 0 (null) leaves a type parameter unbound,
    /// which a real declaration never is.
    pub(super) fn class_prop_is_real_in(&self, start: &str, prop: &str, handle: usize) -> bool {
        if !self.may_name_real_class_prop(prop) {
            return false;
        }
        let mut cur = Some(start);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                return false;
            };
            if let Some(dt) = cd.property_types.get(prop) {
                // A class-local typedef first, then the design's.
                let dt = match dt {
                    DataType::TypeReference { name, .. } => {
                        cd.typedef_targets.get(&name.name.name).unwrap_or(dt)
                    }
                    _ => dt,
                };
                // §8.25: a type parameter the object binds to a real type.
                // `bind_type_params_in` answers only integral bindings.
                if let DataType::TypeReference { name, .. } = dt
                    && !name.has_scope()
                    && cd.type_param_names.iter().any(|t| *t == name.name.name)
                    && let Some(b) = self.obj_type_param(handle, cn, &name.name.name)
                {
                    let b = b.trim();
                    return self.concrete_type_real(b);
                }
                // §8.25: the state domain of a type parameter belongs to
                // this object, including when another specialization calls it.
                let bound =
                    self.bind_type_params_in(dt, &|name| self.obj_type_param(handle, cn, name));
                return super::elaborate::is_type_real_resolved(
                    bound.as_ref().unwrap_or(dt),
                    &self.module.typedef_types,
                );
            }
            if cd.properties.contains_key(prop) {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    pub(super) fn class_prop_shortreal(&self, handle: usize, prop: &str) -> bool {
        if !self.may_name_real_class_prop(prop) {
            return false;
        }
        let Some(Some(inst)) = self.heap.get(handle) else {
            return false;
        };
        let (start, prop) = prop
            .rsplit_once("::")
            .unwrap_or((inst.class_name.as_str(), prop));
        let mut cur = Some(start);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                return false;
            };
            if let Some(dt) = cd.property_types.get(prop) {
                let dt = match dt {
                    DataType::TypeReference { name, .. } => {
                        cd.typedef_targets.get(&name.name.name).unwrap_or(dt)
                    }
                    _ => dt,
                };
                if let DataType::TypeReference { name, .. } = dt
                    && !name.has_scope()
                    && cd.type_param_names.iter().any(|t| *t == name.name.name)
                    && let Some(b) = self.obj_type_param(handle, cn, &name.name.name)
                {
                    let b = b.trim();
                    let td = cd
                        .typedef_targets
                        .get(b)
                        .or_else(|| self.module.typedef_types.get(b))
                        .or_else(|| {
                            b.rsplit_once("::")
                                .and_then(|(_, t)| self.module.typedef_types.get(t))
                        });
                    return b == "shortreal"
                        || td.is_some_and(|td| {
                            super::elaborate::is_type_shortreal_resolved(
                                td,
                                &self.module.typedef_types,
                            )
                        });
                }
                let bound =
                    self.bind_type_params_in(dt, &|name| self.obj_type_param(handle, cn, name));
                return super::elaborate::is_type_shortreal_resolved(
                    bound.as_ref().unwrap_or(dt),
                    &self.module.typedef_types,
                );
            }
            if cd.properties.contains_key(prop) {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §8.4: `var.prop` where `var` is a DECLARED class handle currently
    /// null and `prop` is an instance property of that class — a runtime
    /// fatal. Emits the error and terminates; returns true when it fired.
    /// A STATIC property (readable through null) never reaches here — the
    /// static route runs first at every call site.
    pub(super) fn null_deref_fatal(&mut self, vname: &str, prop: &str) -> bool {
        let Some(cn) = self.class_of_var(vname) else {
            return false;
        };
        let base = cn.split('#').next().unwrap_or(&cn).to_string();
        let mut cur = Some(base);
        let mut declares = false;
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(&c) else {
                break;
            };
            if cd.properties.contains_key(prop) && !cd.static_properties.contains(prop) {
                declares = true;
                break;
            }
            cur = cd.extends.clone();
        }
        if !declares {
            return false;
        }
        // Inside a class method (deep library code), report ONCE and keep
        // going — an emulation gap can leave a handle null where the
        // reference had one, and terminating there kills whole UVM runs.
        // In module/TB context the deref is the user's bug: fatal.
        let in_method = self.this_stack.last().copied().flatten().is_some()
            || self
                .class_context_stack
                .last()
                .cloned()
                .flatten()
                .is_some()
            // any subroutine frame (package/module function or task) — the
            // fatal is reserved for a deref directly in a process body
            || !self.local_stack.is_empty();
        let key = format!("{}.{}", vname, prop);
        if in_method {
            self.null_deref_errors += 1;
            if self.reported_null_derefs.insert(key.clone()) {
                let m = format!(
                    "[xezim][error] null object dereference: '{}' read through \
                     a null handle (t={})",
                    key, self.time
                );
                self.record_output(m.clone());
                self.stdout_writeln(&m);
            }
            return false;
        }
        let m = format!(
            "[xezim][fatal] null object dereference: '{}' read through a \
             null handle (t={})",
            key, self.time
        );
        self.record_output(m.clone());
        self.stdout_writeln(&m);
        self.abort_run();
        true
    }

    /// See `local_type_stack`: record a frame-local's declared CLASS type
    /// in the innermost frame overlay (falls back to the global map at
    /// module scope).
    pub(super) fn record_local_class_type(&mut self, name: &str, cls: &str) {
        if let Some((c, _)) = self.local_type_stack.last_mut() {
            match c.get_mut(name) {
                Some(v) if v.as_str() == cls => {}
                Some(v) => {
                    v.clear();
                    v.push_str(cls);
                }
                None => {
                    c.insert(name.to_string(), cls.to_string());
                }
            }
        }
    }

    /// See `local_type_stack`: typedef/enum flavor.
    pub(super) fn record_local_typedef_type(&mut self, name: &str, tn: &str) {
        if let Some((_, t)) = self.local_type_stack.last_mut() {
            match t.get_mut(name) {
                Some(v) if v.as_str() == tn => {}
                Some(v) => {
                    v.clear();
                    v.push_str(tn);
                }
                None => {
                    t.insert(name.to_string(), tn.to_string());
                }
            }
        }
    }
}

#[cfg(test)]
mod combine_strength_tests {
    use super::Simulator;

    fn combine_strength_ref(a: (i8, i8), b: (i8, i8), wired_and: Option<bool>) -> (i8, i8) {
        let (mut lo, mut hi) = (i8::MAX, i8::MIN);
        for p in a.0..=a.1 {
            for q in b.0..=b.1 {
                let outs: [i8; 2] = if p.abs() > q.abs() {
                    [p, p]
                } else if q.abs() > p.abs() {
                    [q, q]
                } else if let Some(and) = wired_and {
                    let value = if and { p.min(q) } else { p.max(q) };
                    [value, value]
                } else {
                    [p, q]
                };
                for o in outs {
                    lo = lo.min(o);
                    hi = hi.max(o);
                }
            }
        }
        (lo, hi)
    }

    #[test]
    fn combine_strength_exhaustive_43200() {
        let mut count = 0usize;
        for a0 in -7i8..=7 {
            for a1 in a0..=7 {
                for b0 in -7i8..=7 {
                    for b1 in b0..=7 {
                        for wired_and in [None, Some(true), Some(false)] {
                            assert_eq!(
                                Simulator::combine_strength((a0, a1), (b0, b1), wired_and),
                                combine_strength_ref((a0, a1), (b0, b1), wired_and),
                                "mismatch for ({a0}, {a1}), ({b0}, {b1}), {wired_and:?}"
                            );
                            count += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(count, 43_200);
        // Empty intervals match reference sentinel.
        assert_eq!(
            Simulator::combine_strength((3, 1), (0, 5), None),
            combine_strength_ref((3, 1), (0, 5), None)
        );
    }
}

#[cfg(test)]
mod real_format_tests {
    use super::Simulator;

    /// The `%e` core as it was written before it formatted in place.
    fn c_style_exp_ref(x: f64, prec: usize, upper: bool) -> String {
        let s = format!("{:.*e}", prec, x);
        let Some(pos) = s.find(['e', 'E']) else {
            return s;
        };
        let (mantissa, exp) = s.split_at(pos);
        let exp = &exp[1..];
        let (sign, digits) = match exp.strip_prefix('-') {
            Some(d) => ('-', d),
            None => ('+', exp.trim_start_matches('+')),
        };
        format!(
            "{}{}{}{:0>2}",
            mantissa,
            if upper { 'E' } else { 'e' },
            sign,
            digits
        )
    }

    /// The `%g` core as it was written before it converted the value once.
    fn format_g_ref(x: f64, prec: usize, upper: bool) -> String {
        if x == 0.0 {
            return if x.is_sign_negative() { "-0" } else { "0" }.to_string();
        }
        let p = prec.max(1);
        let exp: i32 = format!("{:.*e}", p - 1, x)
            .split(['e', 'E'])
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let raw = if exp < -4 || exp >= p as i32 {
            c_style_exp_ref(x, p.saturating_sub(1), upper)
        } else {
            let decimals = (p as i32 - 1 - exp).max(0) as usize;
            format!("{:.*}", decimals, x)
        };
        if let Some(ei) = raw.find(['e', 'E']) {
            let (mant, exp) = raw.split_at(ei);
            let mant = if mant.contains('.') {
                mant.trim_end_matches('0').trim_end_matches('.')
            } else {
                mant
            };
            format!("{}{}", mant, exp)
        } else if raw.contains('.') {
            raw.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            raw
        }
    }

    fn check(x: f64) {
        for prec in [0usize, 1, 2, 3, 5, 6, 9, 12, 15, 16, 17, 20, 31, 32, 33, 40] {
            for upper in [false, true] {
                assert_eq!(
                    Simulator::format_g(x, prec, upper),
                    format_g_ref(x, prec, upper),
                    "%{}.{}g of {:e} ({:#x})",
                    if upper { "G" } else { "g" },
                    prec,
                    x,
                    x.to_bits()
                );
                assert_eq!(
                    Simulator::c_style_exp(x, prec, upper),
                    c_style_exp_ref(x, prec, upper),
                    "%.{}e of {:e}",
                    prec,
                    x
                );
            }
        }
    }

    /// §21.2.1.1: `%g` and `%e` print what they printed before they were
    /// rewritten to convert the value once and format in place: random bit
    /// patterns, decimal-looking values, rounding boundaries, powers of
    /// ten, the %f/%e switch points and subnormals.
    #[test]
    fn g_and_e_match_the_reference_cores() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..4_000 {
            let x = f64::from_bits(next());
            if x.is_finite() {
                check(x);
            }
            let m = (next() % 2_000_001) as f64 - 1_000_000.0;
            let e = (next() % 40) as i32 - 20;
            check(m * 10f64.powi(e));
            check(m / 7.0 * 10f64.powi(e));
        }
        for e in -310..=308 {
            let t = 10f64.powi(e);
            for x in [
                t,
                -t,
                t * 0.999_999_5,
                t * 9.999_995,
                t * 9.999_999_5,
                t * 0.5,
                t * 1.5,
            ] {
                check(x);
            }
        }
        for x in [
            999_999.5,
            99_999.95,
            0.000_099_999_95,
            0.000_1,
            0.000_099_999_99,
            1.0e-5,
            123_456.0,
            1.0e15,
            0.125,
            2.5,
            f64::MIN_POSITIVE,
            f64::MIN_POSITIVE / 3.0,
            5.0e-324,
            f64::MAX,
            -f64::MAX,
            -0.0,
            1.0 / 3.0,
        ] {
            check(x);
        }
    }
}

impl Simulator {
    /// §6.6.4.1: charge size breaks ties only while both drivers float.
    /// Return the strength of bit zero for %v as well as the resolved bits.
    pub(super) fn switch_charge(&mut self, args: &[Expression]) -> (Value, i8) {
        let own = self.eval_expr(&args[0]);
        let peer = self.eval_expr(&args[1]);
        let ctl = self.eval_expr(&args[2]).get_bit(0);
        let active = self.eval_expr(&args[3]).get_bit(0);
        let levels = [
            self.eval_expr(&args[4]).to_u64().unwrap_or(0) as i8,
            self.eval_expr(&args[5]).to_u64().unwrap_or(0) as i8,
        ];
        let raw = [self.eval_expr(&args[6]), self.eval_expr(&args[7])];
        let mut value = Value::zero(own.width.max(peer.width).max(1));
        let mut strength = 0;
        for i in 0..value.width as usize {
            let a = own.get_bit(i);
            let b = peer.get_bit(i);
            let driven = |k: usize| raw[k].get_bit(i) != LogicBit::Z;
            let rank = |k: usize| if driven(k) { 6 } else { levels[k] };
            let (connected, level) = match rank(0).cmp(&rank(1)) {
                std::cmp::Ordering::Greater => (a, rank(0)),
                std::cmp::Ordering::Less => (b, rank(1)),
                std::cmp::Ordering::Equal => (if a == b { a } else { LogicBit::X }, rank(0)),
            };
            let (bit, level) = if ctl == active {
                (connected, level)
            } else if matches!(ctl, LogicBit::X | LogicBit::Z) && connected != a {
                (LogicBit::X, level)
            } else {
                (a, rank(0))
            };
            value.set_bit(i, bit);
            if i == 0 {
                strength = level;
            }
        }
        (value, strength)
    }
}
