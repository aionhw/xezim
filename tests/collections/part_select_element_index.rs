//! IEEE 1800-2023 §7.4.5, §7.8.2, §11.5.1: an index of an array element may be
//! a part-select of a variable (`h.a[k[3:0]] = v`). The write was taken for a
//! slice of the array, and once a class object existed (§8.4) the search for
//! the element's storage called itself without end: "stack overflow". Issue
//! #2659. Verilator 5.046 prints the expected lines for valid indices; it
//! wraps an index out of range and takes x for 0 (§7.4.6 ignores such a write).

use std::process::Command;

/// Run `src` (top module `top`) and return the lines that start with `T `.
fn run_lines(tag: &str, src: &str, env: &[(&str, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_partidx_{tag}_{}", std::process::id()));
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
        .filter_map(|l| l.strip_prefix("T "))
        .map(str::to_string)
        .collect()
}

/// Methods interpreted, compiled on the first call, and as run by default.
fn check(tag: &str, src: &str, want: &[&str]) {
    for (mode, env) in [
        ("default", vec![]),
        ("t0", vec![("XEZIM_METHOD_TIER", "0")]),
        ("interp", vec![("XEZIM_COMPILE_METHODS", "0")]),
    ] {
        let got = run_lines(&format!("{tag}_{mode}"), src, &env);
        assert_eq!(got, want, "{tag} ({mode})");
    }
}

/// The issue's reproducer: a memory of the module and an associative array of
/// a class, while an object exists.
#[test]
fn module_memory_and_class_log() {
    let src = r#"
class Log;
  int seen [int];
  function void add(bit [63:0] addr, int value); seen[addr[31:0]] = value; endfunction
endclass
module top;
  logic [31:0] mem [64]; logic [63:0] addr = 7; int data = 1; Log log;
  initial begin
    log = new;
    mem[addr[5:0]] = data;
    log.add(addr, data);
    $display("T %0d %0d", mem[7], log.seen[7]);
    $finish;
  end
endmodule
"#;
    check("issue", src, &["1 1"]);
}

/// §7.5, §7.8, §7.10, §8.9: every kind of class collection, by handle, by
/// `this` and by its bare name, for each form of part-select (§11.5.1).
#[test]
fn class_collections_take_a_part_select_index() {
    let src = r#"
class C;
  int a [int]; int f [4]; int d []; int q [$]; int m [4][3]; int n [int][int]; static int s [4];
  function void own(bit [63:0] k, int v); a[k[31:0]] = v; this.f[k[3:0]] = v; s[k[3:0]] = v; endfunction
endclass
module top;
  C c;
  function automatic void show(string form);
    $display("T %s %0d %0d %0d %0d %0d %0d %0d %0d %0d", form, c.a[2], c.f[2], c.d[2], c.q[2],
             c.m[2][1], c.m[1][2], c.n[2][1], c.n[1][2], C::s[2]);
    c = new; c.d = new[4]; c.q = '{0, 0, 0, 0}; C::s[2] = 0;
  endfunction
  function automatic void put(bit [63:0] k, bit [31:0] j, int v);
    c.a[k[31:0]] = v; c.f[k[3:0]] = v; c.d[k[3:0]] = v; c.q[k[3:0]] = v; c.m[k[3:0]][1] = v;
    c.m[1][k[3:0]] = v; c.n[k[31:0]][1] = v; c.n[1][k[31:0]] = v; C::s[k[3:0]] = v;
    show("[3:0]");
    c.a[k[0 +: 32]] = v; c.f[k[0 +: 4]] = v; c.d[k[0 +: 4]] = v; c.q[k[0 +: 4]] = v;
    c.m[k[0 +: 4]][1] = v; c.m[1][k[0 +: 4]] = v; c.n[k[0 +: 4]][1] = v; c.n[1][k[0 +: 4]] = v;
    C::s[k[0 +: 4]] = v;
    show("[0+:4]");
    c.a[j[11 -: 4]] = v; c.f[j[11 -: 4]] = v; c.d[j[11 -: 4]] = v; c.q[j[11 -: 4]] = v;
    c.m[j[11 -: 4]][1] = v; c.m[1][j[11 -: 4]] = v; c.n[j[11 -: 4]][1] = v; c.n[1][j[11 -: 4]] = v;
    C::s[j[11 -: 4]] = v;
    show("[11-:4]");
    c.own(k, v); $display("T own %0d %0d %0d", c.a[2], c.f[2], C::s[2]);
  endfunction
  initial begin
    c = new; c.d = new[4]; c.q = '{0, 0, 0, 0};
    put(64'h2, 32'hf2ff, 5);
    $finish;
  end
endmodule
"#;
    check(
        "class",
        src,
        &[
            "[3:0] 5 5 5 5 5 5 5 5 5",
            "[0+:4] 5 5 5 5 5 5 5 5 5",
            "[11-:4] 5 5 5 5 5 5 5 5 5",
            "own 5 5 5",
        ],
    );
}

/// §7.2.2, §7.4.5, §7.6: elements that are unpacked structs, whole and by
/// member, and a whole row.
#[test]
fn struct_elements_and_rows() {
    let src = r#"
typedef struct { int f; int g; int h [3]; } st_t;
class C;
  st_t a [int]; st_t f [4]; st_t d []; st_t q [$]; int m [4][3]; static st_t s [4];
endclass
module top;
  C c; st_t ms [4]; int mm [4][3];
  function automatic void clear();
    st_t e;
    e.f = 0; e.g = 0; e.h = '{0, 0, 0};
    c = new; c.d = new[4];
    for (int i = 0; i < 4; i++) begin
      c.f[i] = e; c.d[i] = e; c.q.push_back(e); C::s[i] = e; ms[i] = e;
    end
  endfunction
  function automatic void show(string form);
    $display("T %s %0d%0d %0d%0d %0d%0d %0d%0d %0d%0d %0d%0d", form, c.a[2].f, c.a[2].g, c.f[2].f,
             c.f[2].g, c.d[2].f, c.d[2].g, c.q[2].f, c.q[2].g, C::s[2].f, C::s[2].g, ms[2].f, ms[2].g);
  endfunction
  function automatic void put(bit [63:0] k, int v);
    st_t x;
    int row [3];
    x.f = 6; x.g = 7; x.h = '{0, 0, 0}; row = '{7, 8, 9};
    clear();
    c.a[k[31:0]] = x; c.f[k[3:0]] = x; c.d[k[3:0]] = x; c.q[k[3:0]] = x; C::s[k[3:0]] = x;
    ms[k[3:0]] = x;
    show("whole");
    c.a[k[31:0]].f = v; c.f[k[3:0]].f = v; c.d[k[3:0]].f = v; c.q[k[3:0]].f = v;
    C::s[k[3:0]].f = v; ms[k[3:0]].f = v;
    show("member");
    c.f[k[3:0]].h[1] = v; c.f[1].h[k[3:0]] = v; $display("T nested %0d %0d", c.f[2].h[1], c.f[1].h[2]);
    c.m[k[3:0]] = row; mm[k[3:0]] = row; $display("T row %p %p", c.m[2], mm[2]);
    c.m[k[3:0]] = '{1, 2, 3}; $display("T pattern %p", c.m[2]);
  endfunction
  initial begin put(2, 5); $finish; end
endmodule
"#;
    check(
        "structs",
        src,
        &[
            "whole 67 67 67 67 67 67",
            "member 57 57 57 57 57 57",
            "nested 5 5",
            "row '{7, 8, 9} '{7, 8, 9}",
            "pattern '{1, 2, 3}",
        ],
    );
}

/// §7.4.5, §10.4: module code, where a class with a static variable is enough:
/// a function, a task, an `always`, a package function and a struct member.
#[test]
fn module_code_next_to_a_static_class_variable() {
    let src = r#"
package p; int g [16]; function automatic void store(bit [63:0] a, int d); g[a[3:0]] = d; endfunction endpackage
class C; static int count; static int s [16]; endclass
module top;
  typedef struct { int f [16]; } st_t;
  int fn [16]; int tk [int]; int al [int]; int lo; st_t st; logic [63:0] k = 7; int v = 1; logic go = 0;
  function automatic void f(bit [63:0] a, int d); fn[a[3:0]] = d; st.f[a[3:0]] = d; endfunction
  task automatic t(bit [63:0] a, int d); #1 tk[a[31:0]] = d; endtask
  function automatic int local_array(bit [63:0] a, int d);
    int l [16];
    l[a[3:0]] = d;
    return l[7];
  endfunction
  always @(posedge go) al[k[31:0]] = v;
  initial begin
    C::count = 1; f(k, v); t(k, v); p::store(k, v); lo = local_array(k, v); C::s[k[3:0]] = v; go = 1;
    #1 $display("T %0d %0d %0d %0d %0d %0d %0d", fn[7], st.f[7], tk[7], p::g[7], lo, C::s[7], al[7]);
    $finish;
  end
endmodule
"#;
    check("module", src, &["1 1 1 1 1 1 1"]);
}

/// §§7.4.6, 7.8.4, 7.8.6, 7.10.1, 11.5.1: a part-select with X bits
/// is invalid for fixed arrays, queues and four-state keys. Conversion
/// to an int key clears those bits before lookup.
#[test]
fn an_invalid_part_select_index_writes_nothing() {
    let src = r#"
typedef struct { int f; int g; } st_t;
class C; int a [int]; int f [4]; int q [$]; st_t s [4]; st_t e [int]; int m [4][3]; endclass
module top;
  C c; int g [4]; st_t ms [4];
  function automatic void put(logic [63:0] k, int v);
    st_t x;
    x.f = v; x.g = v;
    c.f[k[3:0]] = v; c.q[k[3:0]] = v; g[k[3:0]] = v; ms[k[3:0]] = x; ms[k[3:0]].f = v;
  endfunction
  function automatic void nested(logic [63:0] k, int v);
    st_t x;
    x.f = v; x.g = v;
    c.s[k[3:0]] = x; c.s[k[3:0]].f = v; c.m[k[3:0]][1] = v; c.m[1][k[3:0]] = v;
  endfunction
  function automatic void keyed(logic [63:0] k, int v);
    st_t x;
    x.f = v; x.g = v;
    c.a[k[31:0]] = v; c.e[k[31:0]] = x; c.e[k[31:0]].f = v;
  endfunction
  function automatic void show();
    int sum = 0;
    foreach (c.s[i]) sum += c.s[i].f + c.s[i].g + ms[i].f + ms[i].g;
    foreach (c.m[i, j]) sum += c.m[i][j];
    $display("T %p %p %p sum %0d num %0d %0d", c.f, c.q, g, sum, c.a.num(), c.e.num());
  endfunction
  initial begin
    c = new; c.q = '{0, 0, 0, 0};
    foreach (c.s[i]) begin c.s[i].f = 0; c.s[i].g = 0; ms[i].f = 0; ms[i].g = 0; end
    put(64'hf9, 9); nested(64'hf9, 9); show();
    put(64'hfx, 9); keyed(64'hx, 9); show();
    put(64'hf2, 9); nested(64'hf2, 9); keyed(64'hf2, 9); show();
    $finish;
  end
endmodule
"#;
    let none = "'{0, 0, 0, 0} '{0, 0, 0, 0} '{0, 0, 0, 0} sum 0 num 0 0";
    check(
        "converted",
        src,
        &[
            none,
            "'{0, 0, 0, 0} '{0, 0, 0, 0} '{0, 0, 0, 0} sum 0 num 1 1",
            "'{0, 0, 9, 0} '{0, 0, 9, 0} '{0, 0, 9, 0} sum 54 num 2 2",
        ],
    );
    check(
        "invalid",
        &src.replace("[int]", "[integer]"),
        &[
            none,
            none,
            "'{0, 0, 9, 0} '{0, 0, 9, 0} '{0, 0, 9, 0} sum 54 num 1 1",
        ],
    );
}

/// §11.4.2: a side effect inside the part-select happens once.
#[test]
fn a_side_effect_in_the_index_happens_once() {
    let src = r#"
typedef struct { int f; int g; } st_t;
class C; int f [4]; int a [int]; st_t s [4]; endclass
module top;
  C c; logic [7:0] t [8];
  function automatic void go(int v);
    int i, j, n, m;
    st_t x;
    x.f = 6; x.g = 7;
    c.f[t[i++][3:0]] = v; c.a[t[j++][3:0]] = v; c.s[t[n++][3:0]] = x; c.s[t[m++][3:0]].f = v;
    $display("T %0d %0d %0d %0d: %0d %0d %0d %0d", i, j, n, m, c.f[1], c.a[1], c.s[1].f, c.s[1].g);
  endfunction
  initial begin c = new; foreach (t[i]) t[i] = 1; go(5); $finish; end
endmodule
"#;
    check("side_effect", src, &["1 1 1 1: 5 5 5 7"]);
}
