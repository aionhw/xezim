//! IEEE 1800-2023 §3.12.1, §6.18, §23.2 (#1687): a module's own typedef or
//! type parameter is visible only in that module. An instance of another
//! module (a child, a grandchild, an interface, a bound checker) resolves the
//! same bare name in its own definition's scope, so a `$unit` typedef keeps
//! its meaning there even when the instantiating module declares a type of
//! that name. A module nested in the declaring module (§23.4) does see it.
//! Expected values checked on the reference simulator.

use xezim::simulate;

/// The `CHECK` lines, in any order.
fn check_output(src: &str, expected: &[&str]) {
    let sim = simulate(src, 10_000).expect("simulate failed");
    let mut actual: Vec<_> = sim
        .output
        .iter()
        .filter_map(|line| line.message.trim().strip_prefix("CHECK "))
        .collect();
    let mut expected = expected.to_vec();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

/// Parameters, localparams and an unpacked array parameter of a child typed
/// by a `$unit` typedef the top module redeclares narrower.
#[test]
fn child_parameters_use_unit_typedef() {
    let src = r#"
typedef int t;
module child #(parameter t HP = 300);
  localparam t LP = 300;
  localparam t A [2] = '{300, -1};
  initial #1 $display("CHECK HP=%0d LP=%0d A0=%0d A1=%0d bits=%0d", HP, LP, A[0], A[1], $bits(LP));
endmodule
module top;
  typedef bit [7:0] t;
  child u();
endmodule
"#;
    check_output(src, &["HP=300 LP=300 A0=300 A1=-1 bits=32"]);
}

/// A `$unit` alias of a package type, shadowed in the top module by a
/// `shortreal` typedef: the child's parameters stay 32-bit integers.
#[test]
fn unit_alias_of_package_type() {
    let src = r#"
package p_int; typedef int i_t; endpackage
typedef p_int::i_t hom_t;
module child #(parameter hom_t HP = 305419896);
  localparam hom_t LP = 305419896;
  initial #1 $display("CHECK HP=%0d LP=%0d bits=%0d/%0d", HP, LP, $bits(HP), $bits(LP));
endmodule
module top;
  typedef shortreal hom_t;
  child u();
endmodule
"#;
    check_output(src, &["HP=305419896 LP=305419896 bits=32/32"]);
}

/// A `$unit` `real` array typedef in the child; the top module's `shortreal`
/// typedef of that name does not round the child's elements.
#[test]
fn unit_real_array_not_rounded_by_top_shortreal() {
    let src = r#"
typedef real t;
module child;
  localparam t A [2] = '{0.1, 0.2};
  localparam real R = A[1];
  initial #1 $display("CHECK R=%h A1=%h cmp=%0d", $realtobits(R), $realtobits(A[1]), A[0] > 0.1);
endmodule
module top;
  typedef shortreal t;
  child u();
endmodule
"#;
    check_output(src, &["R=3fc999999999999a A1=3fc999999999999a cmp=0"]);
}

/// Variables of a child, a grandchild and another module; a typedef the
/// child declares itself still wins in the child. The top module keeps its
/// own type.
#[test]
fn variables_in_child_grandchild_and_sibling() {
    let src = r#"
typedef int t;
typedef struct packed { logic [15:0] a; logic [15:0] b; } s_t;
module gchild;
  t g;
  initial #2 begin g = 300; $display("CHECK gchild g=%0d bits=%0d", g, $bits(g)); end
endmodule
module child;
  typedef logic [3:0] s_t;
  t v;
  s_t s;
  gchild gg();
  initial #1 begin v = 300; s = 5'h1f; $display("CHECK child v=%0d bits=%0d s=%0d sb=%0d", v, $bits(v), s, $bits(s_t)); end
endmodule
module other;
  s_t x;
  initial #3 begin x = 32'h12345678; $display("CHECK other x.a=%h bits=%0d", x.a, $bits(x)); end
endmodule
module top;
  typedef bit [7:0] t;
  typedef byte s_t;
  t tv;
  child u();
  other o();
  initial begin tv = 300; $display("CHECK top tv=%0d bits=%0d", tv, $bits(tv)); end
endmodule
"#;
    check_output(
        src,
        &[
            "top tv=44 bits=8",
            "child v=300 bits=32 s=15 sb=4",
            "gchild g=300 bits=32",
            "other x.a=1234 bits=32",
        ],
    );
}

/// A child's own typedef does not reach a grandchild either; the child's
/// constants still use it.
#[test]
fn child_typedef_does_not_reach_grandchild() {
    let src = r#"
typedef int t;
module gchild #(parameter t P = 300);
  localparam t L = 300;
  initial #1 $display("CHECK %m P=%0d L=%0d", P, L);
endmodule
module child;
  typedef bit [7:0] t;
  localparam t C = 300;
  gchild g();
  initial #1 $display("CHECK %m C=%0d", C);
endmodule
module top;
  child u();
endmodule
"#;
    check_output(src, &["top.u.g P=300 L=300", "top.u C=44"]);
}

/// §6.20.3: the instantiating module's type parameter does not reach the
/// child, which resolves the name to the `$unit` typedef.
#[test]
fn type_parameter_does_not_reach_child() {
    let src = r#"
typedef int T;
module child #(parameter T P = 300);
  localparam T L = 300;
  initial #1 $display("CHECK %m P=%0d L=%0d", P, L);
endmodule
module mid #(parameter type T = byte);
  T m;
  child c();
  initial #1 begin m = 300; $display("CHECK %m m=%0d", m); end
endmodule
module top;
  mid u();
endmodule
"#;
    check_output(src, &["top.u.c P=300 L=300", "top.u m=44"]);
}

/// An interface instance, an instance in a generate block, and a checker
/// bound into a module that declares the typedef (§23.11).
#[test]
fn interface_generate_and_bind_instances() {
    let src = r#"
typedef int t;
interface ifc;
  t w;
endinterface
module chk(input logic clk);
  t v;
  initial #1 begin v = 300; $display("CHECK %m v=%0d bits=%0d", v, $bits(v)); end
endmodule
module dut(input logic clk);
  typedef bit [7:0] t;
  t d;
  initial #2 begin d = 300; $display("CHECK %m d=%0d", d); end
endmodule
module leaf;
  t v;
  initial #1 begin v = 300; $display("CHECK %m v=%0d", v); end
endmodule
module top;
  typedef bit [7:0] t;
  logic clk = 0;
  ifc i();
  if (1) begin : g
    leaf c();
  end
  dut u(.clk(clk));
  bind dut chk k(.clk(clk));
  initial #1 begin i.w = 300; $display("CHECK top i.w=%0d", i.w); end
endmodule
"#;
    check_output(
        src,
        &[
            "top.g.c v=300",
            "top.u.k v=300 bits=32",
            "top.u d=44",
            "top i.w=300",
        ],
    );
}

/// A `$unit` struct typedef in a child: its members, a parameter of it, and
/// `$bits` of the type and a procedural local declared with it.
#[test]
fn struct_typedef_and_statements_in_child() {
    let src = r#"
typedef struct packed { logic [15:0] a; logic [15:0] b; } s_t;
typedef int t;
module child;
  s_t x;
  localparam s_t P = '{a: 16'h1234, b: 16'h5678};
  int b1, d1;
  initial #1 begin
    t tmp;
    tmp = 300;
    b1 = $bits(t);
    d1 = tmp;
    x = 32'hdeadbeef;
    $display("CHECK %m x.a=%h x.b=%h P.a=%h bits=%0d tbits=%0d tmp=%0d", x.a, x.b, P.a, $bits(s_t), b1, d1);
  end
endmodule
module top;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
  typedef bit [7:0] t;
  s_t y;
  child c();
  initial #2 begin y = 8'hab; $display("CHECK top y.a=%h bits=%0d tbits=%0d", y.a, $bits(y), $bits(t)); end
endmodule
"#;
    check_output(
        src,
        &[
            "top.c x.a=dead x.b=beef P.a=1234 bits=32 tbits=32 tmp=300",
            "top y.a=a bits=8 tbits=8",
        ],
    );
}

/// §23.4: a module nested in the top module sees the top module's typedef.
#[test]
fn nested_module_sees_enclosing_typedef() {
    let src = r#"
typedef int t;
module top;
  typedef bit [7:0] t;
  module inner;
    localparam t P = 300;
    initial #1 $display("CHECK inner P=%0d bits=%0d", P, $bits(t));
  endmodule
  inner i();
endmodule
"#;
    check_output(src, &["inner P=44 bits=8"]);
}
