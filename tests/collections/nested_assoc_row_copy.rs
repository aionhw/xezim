//! §7.9.9, §7.8.6, §10.9.2: an element of a multidimensional associative
//! array that is itself an associative array (the row `m[k]` of
//! `int m[int][int]`) is a whole associative array. Assigned to another
//! associative array (`a = m[k]`), as a declaration initialiser, an actual,
//! a return value or a queue element it copies every entry; assigned to
//! (`m[k] = a`, `m[j] = m[k]`, a nested pattern `'{1: '{2: 3}}`) it replaces
//! the row's entries. Each path took the row as one scalar value and copied
//! no entries. Issue #1709 (reported by philipaxer); the expected lines are
//! the reference simulator's.

use std::process::Command;

/// Run `src` (top module `top`) and return its display lines: everything on
/// stdout but the banner and the end-of-run note.
fn run_lines(tag: &str, src: &str, env: &[(&str, &str)]) -> Vec<String> {
    let dir =
        std::env::temp_dir().join(format!("xezim_{}_{}_{}", "aarow", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("top.sv");
    std::fs::write(&sv, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .args(["--no-cache", "-s", "top"])
        .arg(&sv)
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text.lines()
        .filter(|l| {
            !(l.starts_with('[')
                || l.starts_with("=== xezim")
                || l.starts_with("git ")
                || l.starts_with("Simulation finished")
                || l.starts_with("$finish"))
        })
        .map(str::to_string)
        .collect()
}

/// Every method tier: compiled on the first call, the default, and
/// interpreted only.
fn check(tag: &str, src: &str, want: &[&str]) {
    assert_eq!(run_lines(tag, src, &[]), want, "{tag}");
    assert_eq!(
        run_lines(&format!("{tag}_t0"), src, &[("XEZIM_METHOD_TIER", "0")]),
        want,
        "{tag} (XEZIM_METHOD_TIER=0)"
    );
    assert_eq!(
        run_lines(&format!("{tag}_i"), src, &[("XEZIM_COMPILE_METHODS", "0")]),
        want,
        "{tag} (XEZIM_COMPILE_METHODS=0)"
    );
}

/// The issue's reproducer.
#[test]
fn row_assigned_to_assoc_copies_entries() {
    check(
        "issue",
        r#"
module top;
    int m[int][int];
    int a[int];
    initial begin
        m[0][0] = 1;
        a = m[0];
        if (a.num() == 1) $display("TEST PASSED");
        else $display("TEST FAILED: a.num() is %0d, expected 1", a.num());
    end
endmodule
"#,
        &["TEST PASSED"],
    );
}

/// Module scope: every index type, rows of deeper arrays, rows of a queue,
/// dynamic and fixed array of associative arrays, a row as an actual and as a
/// local's initialiser, row to row (an independent copy), an associative
/// array into a row, and a missing row (an empty array, §7.8.6).
#[test]
fn rows_copy_entries_at_module_scope() {
    check(
        "module",
        r#"
module top;
    int m[int][int];
    int a[int];
    int q[$][int];
    int d[][int];
    int f[2][int];
    int s[string][string];
    int s1[string];
    bit [7:0] bk[bit[3:0]][byte];
    bit [7:0] b1[byte];
    int w[*][int];
    int m3[int][int][int];
    function automatic int cnt(int x[int]); return x.num(); endfunction
    function automatic int sum_nested(int k);
        int t[int] = m[k];
        int r = 0;
        foreach (t[i]) r += t[i];
        return r;
    endfunction
    initial begin
        m[0][0] = 1; m[0][5] = 7;
        a = m[0]; $display("plain %0d %0d", a.num(), a[5]);
        q.push_back(a); a.delete();
        a = q[0]; $display("queue %0d %0d", a.num(), a[5]);
        d = new[1]; d[0] = m[0]; a = d[0]; $display("dyn %0d %0d", a.num(), a[5]);
        f[1] = m[0]; a.delete(); a = f[1]; $display("fixed %0d %0d", a.num(), a[5]);
        s["x"]["y"] = 3; s1 = s["x"]; $display("str %0d %0d", s1.num(), s1["y"]);
        bk[4'h3][-8'sd2] = 8'h55; b1 = bk[4'h3]; $display("bits %0d %h", b1.num(), b1[-2]);
        w[7][1] = 11; a = w[7]; $display("wild %0d %0d", a.num(), a[1]);
        m3[1][2][3] = 4; m[9] = m3[1][2]; $display("m3 %0d %0d", m[9].num(), m[9][3]);
        a.delete(); a = m3[1][2]; $display("m3b %0d %0d", a.num(), a[3]);
        $display("arg %0d", cnt(m[0]));
        $display("init %0d", sum_nested(0));
        m[4] = m[0]; $display("row2row %0d %0d", m[4].num(), m[4][5]);
        m[0][5] = 8; $display("indep %0d %0d", m[4][5], m[0][5]);
        a = '{1:2}; m[0] = a; $display("torow %0d %0d %0d", m[0].num(), m[0][1], m[0].exists(5));
        a = m[77]; $display("missing %0d %0d", a.num(), m.num());
    end
endmodule
"#,
        &[
            "plain 2 7",
            "queue 2 7",
            "dyn 2 7",
            "fixed 2 7",
            "str 1 3",
            "bits 1 55",
            "wild 1 11",
            "m3 1 4",
            "m3b 1 4",
            "arg 2",
            "init 8",
            "row2row 2 7",
            "indep 7 8",
            "torow 1 2 0",
            "missing 0 3",
        ],
    );
}

/// Class scope: a property row read and written inside and outside methods,
/// into a method local (assigned and as its initialiser), as a property
/// initialiser, as a return value, between objects, a local
/// multidimensional array, and the methods again past the call count at
/// which they are compiled.
#[test]
fn rows_copy_entries_at_class_scope() {
    check(
        "class",
        r#"
module top;
    typedef int aa_t[int];
    class C;
        int m[int][int];
        string ms[string][string];
        int a[int];
        int pinit[int][int] = '{1: '{2: 3}};
        int fromp[int] = pinit[1];
        function void fill(); m[1][2] = 3; m[1][4] = 5; ms["a"]["b"] = "s"; endfunction
        function int take(); a = m[1]; return a.num(); endfunction
        function int take_loc(); int t[int]; t = m[1]; return t.num() * 100 + t[4]; endfunction
        function int take_init(); int t[int] = m[1]; return t.num() * 100 + t[4]; endfunction
        function void put(int k); m[k] = a; endfunction
        function int take_str(); string t[string]; t = ms["a"]; return t.num(); endfunction
        function aa_t ret(int k); return m[k]; endfunction
    endclass
    C c, d;
    int x[int];
    int sum;
    function automatic int loc_rows();
        int lm[int][int];
        int la[int];
        lm[3][1] = 10; lm[3][2] = 20;
        la = lm[3];
        lm[4] = la;
        return la.num() * 1000 + lm[4].num() * 100 + lm[4][2];
    endfunction
    function automatic int argf(int z[int]); return z.num(); endfunction
    initial begin
        c = new; c.fill();
        $display("cls take %0d", c.take());
        $display("cls loc %0d", c.take_loc());
        $display("cls init %0d", c.take_init());
        $display("cls fromp %0d", c.fromp.num());
        c.put(7); $display("cls put %0d %0d", c.m[7].num(), c.m[7][4]);
        $display("cls str %0d", c.take_str());
        x = c.m[1]; $display("outside %0d %0d", x.num(), x[2]);
        x = c.ret(1); $display("ret %0d %0d", x.num(), x[4]);
        d = new; d.m[0] = c.m[1]; $display("obj2obj %0d %0d", d.m[0].num(), d.m[0][4]);
        $display("loc rows %0d", loc_rows());
        $display("arg %0d", argf(c.m[1]));
        sum = 0;
        for (int i = 0; i < 2000; i++) sum += c.take() + c.take_loc();
        $display("hot %0d", sum);
    end
endmodule
"#,
        &[
            "cls take 2",
            "cls loc 205",
            "cls init 205",
            "cls fromp 1",
            "cls put 2 5",
            "cls str 1",
            "outside 2 3",
            "ret 2 5",
            "obj2obj 2 5",
            "loc rows 2220",
            "arg 2",
            "hot 414000",
        ],
    );
}

/// §10.9.2: a nested assignment pattern gives each associative row its
/// entries — a declaration initialiser, a procedural assignment with a
/// `default:` row, a row on its own, string keys, a class property's
/// initialiser and constructor, and associative rows of a queue and a fixed
/// array.
#[test]
fn nested_patterns_fill_assoc_rows() {
    check(
        "pattern",
        r#"
module top;
    int mp[int][int] = '{1: '{2: 3, 4: 5}};
    int mq[int][int];
    string ms[string][string] = '{"a": '{"b": "c"}};
    int qa[$][int];
    int fa[2][int];
    class C;
        int pinit[int][int] = '{1: '{2: 3}};
        int pd[int][int];
        function new(); pd = '{6: '{7: 8}}; endfunction
    endclass
    C c;
    initial begin
        $display("mod init %0d %0d %0d", mp.num(), mp[1].num(), mp[1][4]);
        mq = '{1: '{2: 3}, 9: '{default: 4}};
        $display("proc %0d %0d %0d %0d", mq.num(), mq[1][2], mq[9].num(), mq[9][123]);
        mq[5] = '{8: 9};
        $display("row pat %0d %0d", mq[5].num(), mq[5][8]);
        $display("str %0d %s", ms["a"].num(), ms["a"]["b"]);
        c = new;
        $display("cls init %0d %0d", c.pinit[1].num(), c.pinit[1][2]);
        $display("cls new %0d %0d", c.pd[6].num(), c.pd[6][7]);
        qa = '{'{5: 6}, '{7: 8, 9: 10}};
        $display("qa %0d %0d %0d", qa.size(), qa[1].num(), qa[1][9]);
        fa = '{'{1: 2}, '{3: 4}};
        $display("fa %0d %0d", fa[1].num(), fa[1][3]);
    end
endmodule
"#,
        &[
            "mod init 1 2 5",
            "proc 2 3 0 4",
            "row pat 1 9",
            "str 1 c",
            "cls init 1 3",
            "cls new 1 8",
            "qa 2 2 10",
            "fa 1 4",
        ],
    );
}

/// A row pushed and patterned into a queue of associative arrays, a row of
/// a narrow signed element type (each entry takes the element type), `ref`
/// and `output` row actuals (an absent one is created), a select with a side
/// effect (evaluated once), `foreach` over the rows, and a self-assignment.
#[test]
fn row_operands_in_other_positions() {
    check(
        "positions",
        r#"
module top;
    int m[int][int];
    int q[$][int];
    int a[int];
    byte bm[int][int];
    byte ba[int];
    int idx;
    function automatic void refmod(ref int z[int]); z[42] = 1; endfunction
    function automatic void outrow(output int z[int]); z[3] = 33; endfunction
    function automatic int cnt(input int z[int]); return z.num(); endfunction
    initial begin
        m[1][2] = 3; m[1][4] = 5; m[2][9] = 9;
        q.push_back(m[1]); $display("push %0d %0d", q[0].num(), q[0][4]);
        q = '{m[2], m[1]}; $display("qpat %0d %0d %0d", q.size(), q[0][9], q[1].num());
        q = {m[1]}; $display("qcat %0d %0d", q.size(), q[0].num());
        bm[1][2] = -3; bm[1][3] = 8'h7f; ba = bm[1]; $display("byte %0d %0d %0d", ba.num(), ba[2], ba[3]);
        bm[5] = '{6: 200}; $display("byte pat %0d", bm[5][6]);
        m[7] = m[1]; m[7].delete(); $display("emptied %0d %0d", m[7].num(), m.num());
        refmod(m[7]); $display("ref %0d %0d", m[7].num(), m[7][42]);
        outrow(m[8]); $display("out %0d %0d", m[8].num(), m[8][3]);
        idx = 0;
        a = m[idx++ + 7]; $display("sidefx %0d idx=%0d", a.num(), idx);
        foreach (m[k]) begin a = m[k]; $display("fe %0d %0d", k, a.num()); end
        $display("cnt %0d", cnt(m[8]));
        m[8] = m[8]; $display("self %0d", m[8].num());
    end
endmodule
"#,
        &[
            "push 2 5",
            "qpat 2 9 2",
            "qcat 1 2",
            "byte 2 -3 127",
            "byte pat -56",
            "emptied 0 3",
            "ref 1 1",
            "out 1 33",
            "sidefx 1 idx=1",
            "fe 1 2",
            "fe 2 1",
            "fe 7 1",
            "fe 8 1",
            "cnt 1",
            "self 1",
        ],
    );
}
