//! Regression cases for declaration scope, array shapes and procedural overrides.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 100).expect("simulation");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.trim())
        .filter(|m| !m.is_empty())
        .collect();
    assert_eq!(lines, expected);
}

/// IEEE 1800 §8.26.6.1 (#610).
#[test]
fn interface_method_redeclaration() {
    check(
        r#"
class Base; endclass
class Der extends Base; endclass
interface class A; pure virtual function Base f(); endclass
interface class B; pure virtual function Der f(); endclass
interface class Br extends A, B; pure virtual function Der f(); endclass
interface class O; pure virtual function int g(); endclass
interface class D extends Br, O; endclass
class K implements D;
  virtual function Der f(); f = new; endfunction
  virtual function int g(); return 2; endfunction
endclass
module top;
  initial begin K k = new; $display("%0d %0d", k.f() != null, k.g()); $finish; end
endmodule
"#,
        &["1 2"],
    );
}

/// IEEE 1800 §23.10 (#615).
#[test]
fn child_parameter_type() {
    check(
        r#"
module child #(parameter int N = 1);
  localparam logic [N*2-1:0] M = '1;
  initial $display("%s %0d", $typename(M), $bits(M));
endmodule
module top; parameter int N = 2; child #(.N(3)) u(); endmodule
"#,
        &["logic[5:0] 6"],
    );
}

/// IEEE 1800 §5.6 (#636).
#[test]
fn selector_keeps_user_net() {
    check(
        r#"
module top;
  logic a [0:1], b [0:1], sel, other;
  wire d [0:1];
  wire d$arraysel0;
  assign d$arraysel0 = other;
  assign d = sel ? a : b;
  initial begin
    a[0] = 1; a[1] = 0; b[0] = 0; b[1] = 1; sel = 1; other = 0;
    #1 $display("sel=1 other=0 d=%b%b n=%b", d[0], d[1], d$arraysel0);
    sel = 0; other = 1;
    #1 $display("sel=0 other=1 d=%b%b n=%b", d[0], d[1], d$arraysel0);
  end
endmodule
"#,
        &["sel=1 other=0 d=10 n=0", "sel=0 other=1 d=01 n=1"],
    );
}

/// IEEE 1800 §7.6 (#629).
#[test]
fn instance_array_rows() {
    check(
        r#"
module child(input logic p [0:1], output logic [1:0] q);
  assign q = {p[0], p[1]};
endmodule
module same(input logic p [7:6], output logic [1:0] q);
  assign q = {p[7], p[6]};
endmodule
module top;
  logic bus [0:3][7:6];
  logic [1:0] r [3:0], w [3:0], s [3:0];
  child u[3:0](.p(bus[0 +: 4]), .q(r));
  child v[3:0](.p(bus), .q(w));
  same x[3:0](.p(bus[0 +: 4]), .q(s));
  initial begin
    {bus[0][7], bus[0][6]} = 2'b01; {bus[1][7], bus[1][6]} = 2'b10;
    {bus[2][7], bus[2][6]} = 2'b11; {bus[3][7], bus[3][6]} = 2'b00;
    #1 $display("slice %b %b %b %b", r[3], r[2], r[1], r[0]);
    $display("whole %b %b %b %b", w[3], w[2], w[1], w[0]);
    $display("same bounds %b %b %b %b", s[3], s[2], s[1], s[0]);
  end
endmodule
"#,
        &[
            "slice 01 10 11 00",
            "whole 01 10 11 00",
            "same bounds 01 10 11 00",
        ],
    );
}

/// IEEE 1800 §10.3.4 (#631).
#[test]
fn conditional_array_strength() {
    check(
        r#"
module top;
  logic a [0:1], b [0:1], sel;
  wire d [0:1], e [0:1];
  assign (pull0, pull1) d = sel ? a : b;
  assign e = sel ? a : b;
  initial begin
    a[0] = 1; a[1] = 0; b[0] = 0; b[1] = 1; sel = 1;
    #1 $display("sel=1 %b%b %b%b", d[0], d[1], e[0], e[1]);
    sel = 0;
    #1 $display("sel=0 %b%b %b%b", d[0], d[1], e[0], e[1]);
  end
endmodule
"#,
        &["sel=1 10 10", "sel=0 01 01"],
    );
}

/// IEEE 1800 §10.6.2 (#2320).
#[test]
fn method_force() {
    check(
        r#"
package p;
  class D; task stop(); force top.x = 8'd5; endtask task go(); release top.x; endtask endclass
endpackage
module top;
  logic [7:0] x = 0;
  class L; task stop(); force top.y = 8'd7; endtask endclass
  logic [7:0] y = 0;
  initial begin
    p::D k = new; L l = new;
    k.stop(); l.stop(); #1 x = 1; y = 1; #1;
    $display("forced x=%0d y=%0d", x, y);
    k.go(); #1 x = 2; #1;
    $display("released x=%0d", x);
  end
endmodule
"#,
        &["forced x=5 y=7", "released x=2"],
    );
}

/// IEEE 1800 §7.4.5 (#2469).
#[test]
fn local_array_rank() {
    check(
        r#"
module top;
  function automatic int three(int n);
    logic [7:0] a [2][2][2];
    a[1][0][1] = n;
    return a[1][0][1];
  endfunction
  function automatic int two(int n);
    logic [7:0] a [2][2];
    a = '{'{n, n + 1}, '{n + 2, n + 3}};
    return a[1][0];
  endfunction
  function automatic int dims();
    logic [7:0] a [2][2];
    return $dimensions(a);
  endfunction
  int r;
  initial begin
    $display("before: %0d %0d", two(5), dims());
    r = three(1);
    $display("after:  %0d %0d", two(5), dims());
    $finish;
  end
endmodule
"#,
        &["before: 7 3", "after:  7 3"],
    );
}

/// IEEE 1800 §8.25 (#2492).
#[test]
fn interface_specialized_static() {
    check(
        r#"
interface bus_if; logic a; endinterface
class res #(type T = int, int N = 1);
  static int n;
  T v;
  function void bump(); n += N; endfunction
endclass
module top;
  bus_if b ();
  res #(virtual bus_if, 2) r;
  initial begin
    r = new; r.bump(); r.bump();
    $display("%0d %0d", r.n, res#(virtual bus_if, 2)::n);
    r.n = 40;
    $display("%0d %0d", r.n, res#(virtual bus_if, 2)::n);
  end
endmodule
"#,
        &["4 4", "40 40"],
    );
}

/// IEEE 1800 §23.3.3.7 (#2514).
#[test]
fn port_force_boundary() {
    check(
        r#"
module leaf(input i, output o); assign o = ~i; endmodule
module top;
  logic d = 0, e = 0; wire src, n0, n1, o, p;
  and (src, d, e);
  assign n0 = src; assign n1 = src;
  leaf a(.i(n0), .o(o)); leaf c(.i(n1), .o(p));
  initial begin
    #1 force a.i = 1'b1;
    #1 $display("src=%b n1=%b o=%b p=%b", src, n1, o, p);
  end
endmodule
"#,
        &["src=0 n1=0 o=0 p=1"],
    );
}

/// IEEE 1800 §11.8.1 (#2560).
#[test]
fn unsigned_select_arm() {
    check(
        r#"
module top;
  function automatic logic [7:0] f(input logic signed [3:0] s, input logic [3:0] u, input logic c);
    return c ? s : u[1];
  endfunction
  logic signed [3:0] s=-3; logic [3:0] u=6; logic c=1;
  logic [7:0] y, z;
  initial begin
    y = c ? s : (u[1] ^ u[2]);
    z = !c ? u[1] : s;
    $display("%h %h %h", y,z,f(s,u,c));
  end
endmodule
"#,
        &["0d 0d 0d"],
    );
}

/// IEEE 1800 §13.4.1 (#2561).
#[test]
fn ascending_return() {
    check(
        r#"
module top;
  function automatic logic [1:8] f(input logic [7:0] a);
    f = a;
    for (int t = 0; t < 3; t++) a = a + 1;
    return f[6:8];
  endfunction
  initial $display("%b", f(8'b1111_0110));
endmodule
"#,
        &["00000110"],
    );
}

/// IEEE 1800 §7.4.5 (#2570).
#[test]
fn nested_collection_width() {
    check(
        r#"
module top;
  logic [3:0] m [string][2];
  task automatic t;
    logic [3:0] d [2][];
    logic [3:0] q [2][$];
    logic [3:0] qq [$][$];
    logic [3:0] dd [][];
    d[1] = new[2];
    d[1][1] = 8'hff;
    q[1].push_back(1);
    q[1][0] = 8'hff;
    qq.push_back('{1, 2});
    qq[0][1] = 8'hff;
    dd = new[2];
    dd[1] = new[2];
    dd[1][0] = 8'hff;
    $display("%b %b %b %b", d[1][1], q[1][0], qq[0][1], dd[1][0]);
  endtask
  initial begin
    m["x"][1] = 8'hff;
    $display("%b", m["x"][1]);
    t();
  end
endmodule
"#,
        &["1111", "1111 1111 1111 1111"],
    );
}

/// IEEE 1800 §7.6 (#2583).
#[test]
fn wide_labels() {
    check(
        r#"
module top;
  int a [64'd4294967296:64'd4294967297];
  int b [0:1], c [0:1];
  int d [64'd4294967296:64'd4294967297];
  logic clk = 0;
  always @(posedge clk) begin b = a; d = c; end
  initial begin
    a[64'd4294967296] = 11; a[64'd4294967297] = 22; c = '{3, 4};
    #1 clk = 1; #1;
    $display("%0d %0d", b[0], b[1]);
    $display("%0d %0d", d[64'd4294967296], d[64'd4294967297]);
  end
endmodule
"#,
        &["11 22", "3 4"],
    );
}

/// IEEE 1800 §10.6.2 (#2588).
#[test]
fn release_unforced() {
    check(
        r#"
module top;
  wire w;
  logic other;
  initial begin
    $deposit(w, 1'b1); #1 $display("deposited         w=%b", w);
    release w;         #1 $display("nothing forced    w=%b", w);
    force other = 1;
    release w;         #1 $display("other is forced   w=%b", w);
  end
endmodule
"#,
        &[
            "deposited         w=1",
            "nothing forced    w=1",
            "other is forced   w=1",
        ],
    );
}

/// §8.9. Late static array proxies may lie beyond the inline mirror (#2495).
#[test]
fn inline_static_array() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env("XEZIM_INLINE_BITS", "1")
        .env("XEZIM_VERIFY_INLINE_BITS", "1")
        .arg("--no-cache")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/misc/static_proxy_inline.sv"
        ))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|s| s.trim() == "35"),
        "{output:?}"
    );
}
