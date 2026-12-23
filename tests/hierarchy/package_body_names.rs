//! §26.3: inside a package's function or task a bare name is the package's own
//! declaration, or one it imports, ahead of a same-named one of the module that
//! calls it. Every expected line is Verilator's.

use std::process::Command;

fn run(name: &str, src: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_pkg_body_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().filter_map(|l| l.strip_prefix("T|")).map(str::to_string).collect()
}

const PACKAGES: &str = r#"
package gp;
  function automatic int twice(int a); return 2 * a; endfunction
  function automatic int far(int a); return a + 5; endfunction
endpackage
package p;
  import gp::*;
  int st = 7;
  logic [7:0] vec = 8'hc3;
  function automatic int helper(int a); return a + 100; endfunction
  function automatic int f(int a); return helper(a) + st; endfunction
  function automatic int g(int a); return twice(a) + far(a); endfunction
  function automatic void vf(input int a, output int y); y = helper(a) + vec[a & 7]; endfunction
  task automatic inner(input int a, output int y); y = a + 200; endtask
  task automatic t(input int a, output int y); inner(a, y); y += helper(a) + vec[7:4] + st; endtask
endpackage
"#;

/// Calls from continuous assigns, `always_comb`, a clocked block, a class
/// method and an `initial` block. The module declares its own `helper`,
/// `twice`, `far`, `inner`, `st` and `vec`.
const CALLS: &str = r#"
  import p::f; import p::g; import p::vf; import p::t;
  int st = 1000;
  logic [7:0] vec = 8'h01;
  function automatic int helper(int a); return a - 1; endfunction
  function automatic int twice(int a); return -a; endfunction
  function automatic int far(int a); return -a; endfunction
  task automatic inner(input int a, output int y); y = -a; endtask
  class c;
    function int m(int a); return f(a) + helper(a); endfunction
  endclass
  c o = new;
  int w1, w2, c1, c2, c3, q1, q2, q3, q4, i1, i2, i3, i4;
  assign w1 = f(a) + 0 * p::st;
  assign w2 = g(a) + helper(a) + twice(a);
  always_comb begin c1 = f(a) + 0 * p::st; c2 = g(a); vf(a, c3); end
  always @(posedge clk) begin q1 <= f(a); vf(a, q2); t(a, q3); q4 <= o.m(a); end
  task show;
    i1 = f(a); vf(a, i2); t(a, i3); i4 = o.m(a);
    $display("T|w %0d %0d | c %0d %0d %0d | q %0d %0d %0d %0d | i %0d %0d %0d %0d",
             w1, w2, c1, c2, c3, q1, q2, q3, q4, i1, i2, i3, i4);
  endtask
"#;

const LINES: [&str; 4] = [
    "w 108 7 | c 108 8 102 | q 108 102 321 108 | i 108 102 321 108",
    "w 109 10 | c 109 11 102 | q 109 102 323 110 | i 109 102 323 110",
    "w 110 13 | c 110 14 103 | q 110 103 325 112 | i 110 103 325 112",
    "w 113 16 | c 113 17 104 | q 113 104 329 116 | i 113 104 329 116",
];

#[test]
fn a_package_body_calls_its_own_subroutines_from_the_top_module() {
    let src = format!(
        "{PACKAGES}module top; logic clk = 0; int a = 0;{CALLS}
  initial begin
    repeat (3) begin a++; #1 clk = 1; #1 clk = 0; #1 show; end
    p::st = 9; a++; #1 clk = 1; #1 clk = 0; #1 show;
  end
endmodule"
    );
    assert_eq!(run("top", &src), LINES);
}

#[test]
fn a_package_body_calls_its_own_subroutines_from_an_instance() {
    let src = format!(
        "{PACKAGES}module leaf(input logic clk, input int a);{CALLS}endmodule
module top;
  logic clk = 0; int a = 0; int st = 5000; logic [7:0] vec = 8'hff;
  leaf u(.*);
  initial begin
    repeat (3) begin a++; #1 clk = 1; #1 clk = 0; #1 u.show; end
    p::st = 9; a++; #1 clk = 1; #1 clk = 0; #1 u.show;
  end
endmodule"
    );
    assert_eq!(run("instance", &src), LINES);
}

/// `p::t(...)` as a statement calls the package's task or void function, not
/// the module's or the calling package's own of that name.
#[test]
fn a_qualified_call_statement_names_the_package() {
    let src = r#"
package gp;
  function automatic void vf(input int a, output int y); y = a + 10; endfunction
  task automatic t(input int a, output int y); y = a + 20; endtask
endpackage
package p;
  function automatic void vf(input int a, output int y); y = a + 100; endfunction
  task automatic t(input int a, output int y); y = a + 200; endtask
  task automatic both(input int a, output int y, output int z); gp::t(a, y); gp::vf(a, z); endtask
endpackage
module sub(input logic clk, input int a);
  function automatic void vf(input int a, output int y); y = -a; endfunction
  task automatic t(input int a, output int y); y = -2 * a; endtask
  int c, q1, q2, q3, q4;
  always_comb p::vf(a, c);
  always @(posedge clk) begin p::t(a, q1); p::both(a, q2, q3); t(a, q4); end
endmodule
module top;
  function automatic void vf(input int a, output int y); y = -a; endfunction
  task automatic t(input int a, output int y); y = -2 * a; endtask
  logic clk = 0; int a = 1;
  int c, q1, q2, q3, q4;
  always_comb p::vf(a, c);
  always @(posedge clk) begin p::t(a, q1); p::both(a, q2, q3); t(a, q4); end
  sub u(.*);
  initial begin
    #1 clk = 1; #1 $display("T|%0d %0d %0d %0d %0d | %0d %0d %0d %0d %0d", c, q1, q2, q3, q4, u.c, u.q1, u.q2, u.q3, u.q4);
  end
endmodule
"#;
    assert_eq!(run("qualified", src), ["101 201 21 11 -2 | 101 201 21 11 -2"]);
}

/// The helper comes from a package that the body's package imports and that
/// itself re-exports it.
#[test]
fn a_package_body_calls_what_its_package_imports() {
    let src = r#"
package a;
  int n = 3;
  function automatic int inc(int x); return x + n; endfunction
endpackage
package b;
  import a::*;
  export a::*;
  function automatic int two(int x); return inc(inc(x)); endfunction
endpackage
package c;
  import b::*;
  function automatic int four(int x); return two(two(x)) + inc(x); endfunction
  task automatic tk(input int x, output int y); int t; t = four(x); y = t + inc(t); endtask
endpackage
module m #(parameter int W = 4) (input logic clk, input int v, output int o1, o2, o3, o4);
  import c::four; import c::tk;
  int n = 400;
  function automatic int inc(int x); return x - W; endfunction
  function automatic int two(int x); return inc(x) - 1; endfunction
  assign o1 = four(v) + two(v);
  always_comb o2 = c::four(v) + inc(v);
  always @(posedge clk) begin tk(v, o3); o4 <= inc(v) + four(v); end
endmodule
module top;
  logic clk = 0; int v = 1; int n = 9000;
  function automatic int inc(int x); return -x; endfunction
  function automatic int two(int x); return -2 * x; endfunction
  int a1, a2, a3, a4, b1, b2, b3, b4, t1;
  m #(4) u0(clk, v, a1, a2, a3, a4);
  m #(7) u1(clk, v, b1, b2, b3, b4);
  assign t1 = c::four(v) + inc(v);
  initial begin
    repeat (4) begin
      #1 clk = 1; #1 clk = 0;
      #1 $display("T|%0d: %0d %0d %0d %0d | %0d %0d %0d %0d | %0d %0d", v, a1, a2, a3, a4, b1, b2, b3, b4, t1, c::four(v));
      v++;
    end
  end
endmodule
"#;
    assert_eq!(
        run("reexport", src),
        [
            "1: 13 14 37 14 | 10 11 37 11 | 16 17",
            "2: 16 17 41 17 | 13 14 41 14 | 17 19",
            "3: 19 20 45 20 | 16 17 45 17 | 18 21",
            "4: 22 23 49 23 | 19 20 49 20 | 19 23",
        ]
    );
}

/// Variables: an int, an unpacked array, a packed vector and a packed struct.
#[test]
fn a_package_body_reads_its_own_variables() {
    let src = r#"
package p;
  int state = 7;
  int tab [4] = '{1, 2, 3, 4};
  logic [7:0] vec = 8'hc3;
  typedef struct packed {logic [3:0] a; logic [3:0] b;} s_t;
  s_t cfg = 8'h5a;
  function automatic int fr(int x); return x + state; endfunction
  function automatic int fa(int x); return x + tab[x & 3]; endfunction
  function automatic int fv(int x); return x + vec[x & 7] + vec[7:4]; endfunction
  function automatic int fc(int x); return x + cfg.a; endfunction
  task automatic tr(input int x, output int y); y = x + state; endtask
  task automatic ta(input int x, output int y); y = x + tab[x & 3]; y += fr(x); endtask
  task automatic tv(input int x, output int y);
    int t;
    t = x;
    for (int i = 0; i < 3; i++) t += vec[i] + cfg.b;
    y = t;
  endtask
  task automatic tw(input int x); state = x; endtask
  function automatic int hid(int x); int state; state = x * 2; return state; endfunction
endpackage
module leaf(input logic clk, input int a);
  import p::fr; import p::fa; import p::fv; import p::fc;
  import p::tr; import p::ta; import p::tv; import p::tw; import p::hid;
  int state = 1000;
  int tab [4] = '{100, 200, 300, 400};
  logic [7:0] vec = 8'h01;
  p::s_t cfg = 8'h11;
  int y1, y2, y3, y4, y5, o1, o2, o3, r1, r2;
  assign y1 = fr(a) + 0 * p::state;
  assign y2 = fa(a);
  assign y3 = fv(a);
  assign y4 = fc(a);
  assign y5 = hid(a);
  always @(posedge clk) begin
    tr(a, o1);
    ta(a, o2);
    tv(a, o3);
    r1 <= fr(a) + state;
    r2 <= p::fa(a) + tab[1];
  end
endmodule
module bare(input logic clk, input int a);
  import p::*;
  int y1, y2, y3, y4, o1, o2, o3;
  assign y1 = fr(a) + 0 * state;
  assign y2 = fa(a);
  assign y3 = fv(a);
  assign y4 = fc(a);
  always @(posedge clk) begin
    tr(a, o1);
    ta(a, o2);
    tv(a, o3);
  end
  always @(negedge clk) if (a == 20) tw(50);
endmodule
module top;
  logic clk = 0;
  int a = 0;
  int state = 5000;
  int z;
  leaf u(.*);
  bare b(.*);
  assign z = p::fr(a) + 0 * p::state;
  initial begin
    for (int i = 0; i < 40; i++) begin
      a = i;
      #1 clk = 1;
      #1 clk = 0;
      #1;
      if (i % 6 == 1 || i > 37) begin
        $display("T|%0d u %0d %0d %0d %0d %0d | %0d %0d %0d %0d %0d", i, u.y1, u.y2, u.y3, u.y4,
                 u.y5, u.o1, u.o2, u.o3, u.r1, u.r2);
        $display("T|%0d b %0d %0d %0d %0d | %0d %0d %0d z %0d", i, b.y1, b.y2, b.y3, b.y4, b.o1,
                 b.o2, b.o3, z);
      end
    end
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run("variables", src),
        [
            "1 u 8 3 14 6 2 | 8 11 33 1008 203",
            "1 b 8 3 14 6 | 8 11 33 z 8",
            "7 u 14 11 20 12 14 | 14 25 39 1014 211",
            "7 b 14 11 20 12 | 14 25 39 z 14",
            "13 u 20 15 25 18 26 | 20 35 45 1020 215",
            "13 b 20 15 25 18 | 20 35 45 z 20",
            "19 u 26 23 31 24 38 | 26 49 51 1026 223",
            "19 b 26 23 31 24 | 26 49 51 z 26",
            "25 u 75 27 38 30 50 | 75 102 57 1075 227",
            "25 b 75 27 38 30 | 75 102 57 z 75",
            "31 u 81 35 44 36 62 | 81 116 63 1081 235",
            "31 b 81 35 44 36 | 81 116 63 z 81",
            "37 u 87 39 49 42 74 | 87 126 69 1087 239",
            "37 b 87 39 49 42 | 87 126 69 z 87",
            "38 u 88 41 51 43 76 | 88 129 70 1088 241",
            "38 b 88 41 51 43 | 88 129 70 z 88",
            "39 u 89 43 52 44 78 | 89 132 71 1089 243",
            "39 b 89 43 52 44 | 89 132 71 z 89",
        ]
    );
}
