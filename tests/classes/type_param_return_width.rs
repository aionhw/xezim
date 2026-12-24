//! §8.25, §13.4.1: a class function whose return type is a type parameter of
//! the class (`function T get();`) returns the type bound to it. The planned
//! width of a bare `T` was 32 bits, so a compiled call cut a wider value, and
//! `get = v;` did in every mode. The values are those of Verilator 5.046.

use std::process::Command;

const MODES: [&[(&str, &str)]; 3] = [
    &[],
    &[("XEZIM_METHOD_TIER", "0")],
    &[("XEZIM_COMPILE_METHODS", "0")],
];

fn run(name: &str, src: &str, env: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_type_param_ret_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tag: String = env.iter().map(|(k, _)| *k).collect();
    let file = dir.join(format!("{name}{tag}.sv"));
    std::fs::write(&file, src).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&file)
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_file(&file);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{name} {env:?}:\n{text}");
    text.lines()
        .filter(|l| l.starts_with("T|"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Methods compile after 32 calls, so every form is called 50 times.
#[test]
fn a_type_parameter_return_keeps_the_bound_width() {
    let src = r#"
module top;
  typedef logic [43:0] w44_t;
  typedef logic signed [39:0] s40_t;
  typedef bit [99:0] b100_t;
  typedef struct packed { logic [31:0] hi; logic [31:0] lo; } pair_t;
  class box #(type T = int);
    T v; static T sv; T q[$];
    function T ret(); return v; endfunction
    function T named(); named = v; endfunction
    function T through(T x); T y; y = x; return y; endfunction
    static function T stat(T x); return x; endfunction
    static function T stat_named(); stat_named = sv; endfunction
    virtual function T virt(); return v; endfunction
    function T pop(); return q.pop_front(); endfunction
    function T nest(); return ret(); endfunction
    function T sum(int unsigned a, int unsigned b); return a + b; endfunction
    function T sum_named(int unsigned a, int unsigned b); sum_named = a + b; endfunction
    function T ones(); return '1; endfunction
    function T minus(); return -1; endfunction
    function T top_bit(int k); top_bit = 0; top_bit[k] = 1'b1; endfunction
  endclass
  class sub #(type T = byte) extends box #(T);
    virtual function T virt(); return super.virt(); endfunction
  endclass
  class check #(type T = int);
    static function void all(string name, T x);
      box #(T) b; sub #(T) s; int bad, w; T one, r;
      w = $bits(T); one = 1; bad = 0;
      for (int n = 0; n < 50; n++) begin
        b = new; s = new; b.v = x; s.v = x; box#(T)::sv = x; b.q.push_back(x);
        r = b.ret(); if (r !== x) bad |= 1;
        r = b.named(); if (r !== x) bad |= 2;
        r = b.through(x); if (r !== x) bad |= 4;
        r = box#(T)::stat(x); if (r !== x) bad |= 8;
        r = box#(T)::stat_named(); if (r !== x) bad |= 16;
        r = s.virt(); if (r !== x) bad |= 32;
        r = b.pop(); if (r !== x) bad |= 64;
        r = b.nest(); if (r !== x) bad |= 128;
        r = b.top_bit(w - 1); if (r !== one << (w - 1)) bad |= 256;
        if (b.ret() !== x) bad |= 512;
      end
      $display("T|%s %0d bits, wrong %b: ret %h ones %h minus %h", name, w, bad, b.ret(), b.ones(), b.minus());
      $display("T|%s sum %h %h", name, b.sum(32'hffff_fff0, 32'h20), b.sum_named(32'hffff_fff0, 32'h20));
    endfunction
  endclass
  box #(s40_t) neg; box #(longint) lneg; int below;
  initial begin
    check#(longint)::all("longint", 64'h1234_5678_9abc_def0);
    check#(w44_t)::all("w44", 44'habc_de65_4321);
    check#(s40_t)::all("s40", -40'sd77777777777);
    check#(b100_t)::all("b100", 100'h9_8765_4321_0fed_cba9_8765_4321);
    check#(pair_t)::all("pair", 64'hfedc_ba98_7654_3210);
    check#(int)::all("int", 32'h8765_4321);
    check#(byte)::all("byte", 8'h9a);
    // The bound type's sign, too (§11.8.1).
    neg = new; neg.v = -5; lneg = new; lneg.v = -5; below = 0;
    for (int n = 0; n < 50; n++) begin
      if (neg.ret() < 0) below++;
      if (neg.named() < 0) below++;
      if (lneg.ret() < 0) below++;
      if (lneg.named() < 0) below++;
    end
    $display("T|below zero %0d of 200, %0d %0d", below, neg.ret(), lneg.named());
  end
endmodule
"#;
    let want = "\
T|longint 64 bits, wrong 00000000000000000000000000000000: ret 123456789abcdef0 ones ffffffffffffffff minus ffffffffffffffff
T|longint sum 0000000100000010 0000000100000010
T|w44 44 bits, wrong 00000000000000000000000000000000: ret abcde654321 ones fffffffffff minus fffffffffff
T|w44 sum 00100000010 00100000010
T|s40 40 bits, wrong 00000000000000000000000000000000: ret ede4154b8f ones ffffffffff minus ffffffffff
T|s40 sum 0100000010 0100000010
T|b100 100 bits, wrong 00000000000000000000000000000000: ret 9876543210fedcba987654321 ones fffffffffffffffffffffffff minus fffffffffffffffffffffffff
T|b100 sum 0000000000000000100000010 0000000000000000100000010
T|pair 64 bits, wrong 00000000000000000000000000000000: ret fedcba9876543210 ones ffffffffffffffff minus ffffffffffffffff
T|pair sum 0000000100000010 0000000100000010
T|int 32 bits, wrong 00000000000000000000000000000000: ret 87654321 ones ffffffff minus ffffffff
T|int sum 00000010 00000010
T|byte 8 bits, wrong 00000000000000000000000000000000: ret 9a ones ff minus ff
T|byte sum 10 10
T|below zero 200 of 200, -5 -5
";
    for env in MODES {
        assert_eq!(run("widths", src, env), want, "{env:?}");
    }
}

/// §13.4.1: a function that sets nothing returns the default value of its
/// type: x for a 4-state binding of any width, 0 for a 2-state one.
#[test]
fn an_unset_type_parameter_return_has_the_bound_types_default() {
    let src = r#"
module top;
  typedef logic [4:0] w5_t;
  typedef logic [43:0] w44_t;
  typedef bit [43:0] b44_t;
  class box #(type T = int);
    function T unset(); endfunction
    function T low(); low[3:0] = 4'h5; endfunction
    function T some(bit c); if (c) return 7; endfunction
    function T count(int n); if (n > 0) void'(count(n - 1)); count = count + 1; endfunction
  endclass
  box #(w5_t) a; box #(w44_t) b; box #(b44_t) c; box #(longint) d;
  int bad;
  initial begin
    a = new; b = new; c = new; d = new; bad = 0;
    for (int n = 0; n < 50; n++) begin
      if (a.unset() !== 5'bx) bad |= 1;
      if (b.unset() !== 44'bx) bad |= 2;
      if (c.unset() !== 44'd0) bad |= 4;
      if (d.unset() !== 64'd0) bad |= 8;
      if (b.low() !== {40'bx, 4'h5}) bad |= 16;
      if (c.low() !== 44'd5) bad |= 32;
      if (b.some(1) !== 44'd7) bad |= 64;
      if (b.some(0) !== 44'bx) bad |= 128;
      if (d.count(3) !== 64'd1) bad |= 256;
    end
    $display("T|wrong %b: %b %h %h %h", bad, a.unset(), b.low(), c.low(), d.unset());
  end
endmodule
"#;
    let want = "T|wrong 00000000000000000000000000000000: xxxxx xxxxxxxxxx5 00000000005 0000000000000000\n";
    for env in MODES {
        assert_eq!(run("unset", src, env), want, "{env:?}");
    }
}

/// The return variable has the bound type when that is not a vector, too: a
/// `logic` is one bit, a real keeps its fraction (§6.12.1), and `make = new(i);` constructs the
/// class (§8.7). Subclasses without parameters of their own, which share the
/// compiled methods, each keep their binding (§8.13).
#[test]
fn a_type_parameter_return_variable_has_the_bound_type() {
    let src = r#"
module top;
  typedef logic [59:0] w60_t;
  class item; int id; function new(int i = 0); id = i; endfunction endclass
  class item2 extends item; function new(int i = 0); super.new(i + 1000); endfunction endclass
  class box #(type T = int);
    T v;
    function T ret(); return v; endfunction
    function T named(); named = v; endfunction
    function T half(); half = v; half = half / 2; endfunction
    function T unset(); endfunction
  endclass
  class maker #(type T = item);
    function T make(int i); make = new(i); endfunction
    function T none(); endfunction
  endclass
  class plain #(type T = int); T v; function T ret(); return v; endfunction function T named(); named = v; endfunction endclass
  class of_w60 extends plain #(w60_t); endclass
  class of_byte extends plain #(byte); endclass
  class of_item extends plain #(item); endclass
  class of_string extends plain #(string); endclass
  class of_real extends plain #(real); endclass
  // Calls from a compiled method: the class binding first.
  class user;
    of_item c; of_byte b; of_w60 a; of_string d; of_real e;
    function int check(); item cr; byte br; w60_t ar; string dr; real er; int wrong; wrong = 0;
      cr = c.named(); br = b.named(); ar = a.named(); dr = d.named(); er = e.named();
      if (cr != c.v || br !== b.v || ar !== a.v || dr != d.v || er != e.v) wrong = 1;
      return wrong;
    endfunction
  endclass
  user u;
  box #(real) r; box #(shortreal) s; plain #(logic) g; maker #(item) m; maker #(item2) m2;
  of_w60 a; of_byte b; of_item c; of_string d; of_real e; item x, y; int bad;
  initial begin
    r = new; s = new; g = new; m = new; m2 = new; a = new; b = new; c = new; d = new; e = new; bad = 0;
    u = new; u.a = a; u.b = b; u.c = c; u.d = d; u.e = e;
    for (int n = 0; n < 50; n++) begin
      r.v = 2.75 + n; s.v = 1.5 + n; a.v = 60'habc_def0_1234_5678 + n; b.v = n - 100;
      c.v = new(n); d.v = $sformatf("a string of more than four characters %0d", n); e.v = 0.125 * n;
      if (r.ret() != r.v || r.named() != r.v || r.half() != r.v / 2 || r.unset() != 0.0) bad |= 1;
      if (s.ret() != s.v || s.named() != s.v || s.half() != s.v / 2 || s.unset() != 0.0) bad |= 2;
      g.v = n[0];
      if ({g.ret(), 3'd5} !== {28'd0, n[0], 3'd5} || {g.named(), 3'd5} !== {28'd0, n[0], 3'd5}) bad |= 512;
      x = m.make(n); y = m2.make(n);
      if (x == null || y == null || x.id != n || y.id != n + 1000) bad |= 4;
      if (m.none() != null) bad |= 8;
      if (a.ret() !== a.v || a.named() !== a.v) bad |= 16;
      if (b.ret() !== b.v || b.named() !== b.v) bad |= 32;
      if (c.ret() != c.v || c.named() != c.v) bad |= 64;
      if (d.ret() != d.v || d.named() != d.v) bad |= 128;
      if (u.check() != 0) bad |= 1024;
      if (e.ret() != e.v || e.named() != e.v) bad |= 256;
    end
    $display("T|wrong %b: %g %g %h %0d %s %g", bad, r.named(), s.named(), a.named(), b.named(), d.named(), e.named());
  end
endmodule
"#;
    let want = "T|wrong 00000000000000000000000000000000: 51.75 50.5 abcdef0123456a9 -51 a string of more than four characters 49 6.125\n";
    for env in MODES {
        assert_eq!(run("types", src, env), want, "{env:?}");
    }
}

/// §7.2, §13.4.1: `T` bound to an unpacked struct. The function's name has the
/// struct's members, for a whole assignment and for one member at a time, and
/// a module variable with a member's name keeps its value. The subclasses
/// bind a vector first, so a plan made for one is not used for the other.
#[test]
fn a_return_with_a_struct_bound_to_t_has_its_members() {
    let src = r#"
module top;
  typedef struct { int a; longint b; string s; } us_t;
  typedef logic [59:0] w60_t;
  class box #(type T = int);
    T v;
    function T ret(); return v; endfunction
    function T named(); named = v; endfunction
    function T twice(); twice = v; twice = twice; endfunction
  endclass
  class fill extends box #(us_t);
    function us_t next(); us_t t; t = named(); t.b = t.b + 1; return t; endfunction
  endclass
  class plain #(type T = int); T v; function T ret(); return v; endfunction function T named(); named = v; endfunction endclass
  class of_w60 extends plain #(w60_t); endclass
  class of_struct extends plain #(us_t); endclass
  class of_int extends plain #(int); endclass
  int a = 5; longint b = 6; string s = "kept";
  box #(us_t) u; fill f; of_w60 w; of_struct p; of_int i; us_t r; int bad;
  function int differs(us_t x, us_t y); return x.a != y.a || x.b != y.b || x.s != y.s; endfunction
  initial begin
    u = new; f = new; w = new; p = new; i = new; bad = 0;
    for (int n = 0; n < 50; n++) begin
      u.v.a = n; u.v.b = 64'h5_0000_0000 + n; u.v.s = $sformatf("entry %0d", n);
      f.v = u.v; p.v = u.v; w.v = 60'habc_def0_1234_5678 + n; i.v = -n;
      if (w.ret() !== w.v || w.named() !== w.v) bad |= 1;
      r = p.ret(); if (differs(r, u.v)) bad |= 2;
      r = p.named(); if (differs(r, u.v)) bad |= 4;
      if (i.ret() != i.v || i.named() != i.v) bad |= 8;
      r = u.ret(); if (differs(r, u.v)) bad |= 16;
      r = u.named(); if (differs(r, u.v)) bad |= 32;
      r = u.twice(); if (differs(r, u.v)) bad |= 64;
      r = f.next(); if (r.a != n || r.b != u.v.b + 1 || r.s != u.v.s) bad |= 128;
      if (a != 5 || b != 6 || s != "kept") bad |= 256;
    end
    r = u.named(); $display("T|wrong %b: %0d %h %s | %0d %0d %s", bad, r.a, r.b, r.s, a, b, s);
  end
endmodule
"#;
    let want =
        "T|wrong 00000000000000000000000000000000: 49 0000000500000031 entry 49 | 5 6 kept\n";
    for env in MODES {
        assert_eq!(run("structs", src, env), want, "{env:?}");
    }
}

/// A binding with a range is not taken for its bare keyword: a value that
/// fits the type comes back whole however the range is spelled and wherever
/// the type is given, and only `logic`, `bit` and `reg` alone are one bit.
#[test]
fn a_binding_with_a_range_is_not_cut_to_one_bit() {
    let src = r#"
package pk;
  parameter Q = 40;
  typedef logic [Q-1:0] qt;
  function automatic int f(int a); return a * 2; endfunction
endpackage
class box #(type T = int);
  function T ret(logic [63:0] x); return x; endfunction
  static function T stat(logic [63:0] x); return x; endfunction
endclass
class dflt #(int W = 40, type T = logic [W-1:0]) extends box #(T); endclass
class arg #(int W = 40); box #(logic [W-1:0]) b = new; endclass
class pass #(type U = logic [39:0]); box #(U) b = new; endclass
class base #(int W = 40) extends box #(logic [W-1:0]); endclass
module unit #(parameter type T = logic, parameter string N = "") (input logic [63:0] x);
  box #(T) b = new;
  initial begin
    #1 for (int n = 0; n < 49; n++) void'(b.ret(x));
    $display("T|%s %h", N, 64'(b.ret(x)));
  end
endmodule
module top;
  parameter P = 40;
  logic [63:0] x = 64'h9a_bcde_f013;
  unit #(logic [39:0], "module literal") u2 (x);
  unit #(.T(logic [P-1:0]), .N("module named")) u3 (x);
  box #(logic) l = new; box #(bit) b = new; box #(reg) r = new; dflt #(8, logic) dl = new;
  box #(logic [39:0]) literal = new;
  box #(logic [P-1:0]) param = new;
  box #(.T(reg [0:P-1])) named = new;
  box #(bit signed [P:0]) sgn = new;
  box #(logic [pk::f(20)-1:0]) call = new;
  box #(logic [$bits(pk::qt)-1:0]) bits = new;
  box #(logic [1:0][P/2-1:0]) dims = new;
  box #(pk::qt) alias_t = new;
  dflt d = new; dflt #(48) d48 = new; dflt #(8, logic [P-1:0]) dx = new;
  arg a = new; pass p = new; pass #(logic [P-1:0]) px = new; base e = new;
  `define SHOW(name, o) \
    begin \
      for (int n = 0; n < 49; n++) void'(o.ret(x)); \
      $display("T|%s %h", name, 64'(o.ret(x))); \
    end
  initial begin
    `SHOW("logic", l) `SHOW("bit", b) `SHOW("reg", r) `SHOW("default logic", dl)
    `SHOW("literal", literal) `SHOW("param", param) `SHOW("named", named) `SHOW("signed", sgn)
    `SHOW("call", call) `SHOW("bits", bits) `SHOW("dims", dims) `SHOW("typedef", alias_t)
    `SHOW("default", d) `SHOW("default 48", d48) `SHOW("default given", dx)
    `SHOW("in class", a.b) `SHOW("passed default", p.b) `SHOW("passed", px.b) `SHOW("base", e)
    for (int n = 0; n < 49; n++) void'(box#(logic [P-1:0])::stat(x));
    $display("T|static %h %h", 64'(box#(logic [P-1:0])::stat(x)), 64'(box#(logic)::stat(x)));
  end
endmodule
"#;
    let whole = "0000009abcdef013";
    let one = "0000000000000001";
    let mut want = String::new();
    for name in ["logic", "bit", "reg", "default logic"] {
        want += &format!("T|{name} {one}\n");
    }
    for name in [
        "literal",
        "param",
        "named",
        "signed",
        "call",
        "bits",
        "dims",
        "typedef",
        "default",
        "default 48",
        "default given",
        "in class",
        "passed default",
        "passed",
        "base",
    ] {
        want += &format!("T|{name} {whole}\n");
    }
    want += &format!("T|static {whole} {one}\n");
    want += &format!("T|module literal {whole}\nT|module named {whole}\n");
    for env in MODES {
        assert_eq!(run("ranges", src, env), want, "{env:?}");
    }
}
