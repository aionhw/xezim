//! §7.4.2, §7.8, §6.20.4, §26.3: `[N]` parses alike as an associative
//! dimension keyed by a type `N` and as a fixed size `N`. When `N` names a
//! parameter it is the fixed size, whether or not the second-pass type check
//! knows the parameter's value. A package `parameter` (a synonym for
//! `localparam`, §6.20.4) imported into the module, a scoped `p::N`, an
//! overridable module parameter and a localparam derived from one were all
//! taken for associative key types there, so assigning a fixed-size array to
//! the array was rejected as "an associative array is incompatible with a
//! non-associative array" (the OpenTitan Earl Grey chip stopped on it). A
//! dimension named by a type stays associative.
use xezim::simulate;

fn out(src: &str) -> Vec<String> {
    let mut lines: Vec<String> = simulate(src, 100)
        .unwrap_or_else(|e| panic!("design should simulate: {e}"))
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    lines.sort();
    lines
}

fn rejected(src: &str) -> String {
    match simulate(src, 100) {
        Ok(sim) => panic!(
            "expected the design to be rejected; output: {:?}",
            sim.output
        ),
        Err(e) => e,
    }
}

/// Every way to name the parameter: a package `parameter` through a header
/// import, a body wildcard import and an explicit import; a scoped name; a
/// package localparam derived from a package parameter; an overridable module
/// parameter; and a header localparam derived from one.
#[test]
fn parameter_named_dimension_is_fixed_size() {
    let got = out(r#"
package p;
  parameter int N = 1;
  parameter int M = 3;
  localparam int D = M - 1;
endpackage
module hdr import p::*; (input logic [3:0] a_i [1]);
  logic [3:0] b [N];
  assign b = a_i;
  initial #1 $display("T|hdr %h %0d", b[0], $size(b));
endmodule
module body (input logic [3:0] a_i [1]);
  import p::*;
  logic [3:0] b [N];
  assign b = a_i;
  initial #1 $display("T|body %h %0d", b[0], $size(b));
endmodule
module named (input logic [3:0] a_i [1]);
  import p::N;
  logic [3:0] b [N];
  assign b = a_i;
  initial #1 $display("T|named %h %0d", b[0], $size(b));
endmodule
module scoped (input logic [3:0] a_i [1], input logic [3:0] c_i [2]);
  logic [3:0] b [p::N];
  logic [3:0] c [p::D];
  assign b = a_i;
  assign c = c_i;
  initial #1 $display("T|scoped %h %h %0d", b[0], c[1], $size(c));
endmodule
module derived import p::*; (input logic [3:0] c_i [2]);
  logic [3:0] c [D];
  assign c = c_i;
  initial #1 $display("T|derived %h %0d", c[1], $size(c));
endmodule
module modparam #(parameter int K = 1) (input logic [3:0] a_i [1]);
  logic [3:0] b [K];
  assign b = a_i;
  initial #1 $display("T|modparam %h %0d", b[0], $size(b));
endmodule
module hdrlocal #(parameter bit Two = 1, localparam int NS = Two ? 2 : 1)
  (input logic [3:0] c_i [2]);
  logic [3:0] c [NS];
  assign c = c_i;
  initial #1 $display("T|hdrlocal %h %0d", c[NS-1], $size(c));
endmodule
module top;
  logic [3:0] a [1];
  logic [3:0] c [2];
  hdr u_hdr(.a_i(a));
  body u_body(.a_i(a));
  named u_named(.a_i(a));
  scoped u_scoped(.a_i(a), .c_i(c));
  derived u_derived(.c_i(c));
  modparam u_modparam(.a_i(a));
  hdrlocal u_hdrlocal(.c_i(c));
  initial begin a[0] = 4'h5; c[0] = 4'h6; c[1] = 4'h7; end
endmodule
"#);
    assert_eq!(
        got,
        [
            "T|body 5 1",
            "T|derived 7 2",
            "T|hdr 5 1",
            "T|hdrlocal 7 2",
            "T|modparam 5 1",
            "T|named 5 1",
            "T|scoped 5 7 2",
        ],
        "{got:?}"
    );
}

/// §7.8: a dimension named by a type is still an associative array, and
/// assigning a fixed-size array to it is still an error.
#[test]
fn type_named_dimension_stays_associative() {
    let e = rejected(
        r#"
package p;
  typedef int N;
endpackage
module top;
  import p::*;
  logic [3:0] a [1];
  logic [3:0] b [N];
  initial b = a;
endmodule
"#,
    );
    assert!(e.contains("associative array is incompatible"), "{e}");
}

/// §6.20.4, §7.6: a package `parameter` cannot be overridden, so its value
/// sizes the array, and a fixed-size array of another length is rejected.
#[test]
fn package_parameter_dimension_length_is_checked() {
    let e = rejected(
        r#"
package p;
  parameter int N = 2;
endpackage
module top;
  import p::*;
  logic [3:0] a [1];
  logic [3:0] b [N];
  initial b = a;
endmodule
"#,
    );
    assert!(e.contains("the arrays have 2 and 1 elements"), "{e}");
}

/// §7.4.2: a variable cannot specify the size of a fixed unpacked array.
#[test]
fn variable_named_dimension_requires_a_constant() {
    let err = rejected(
        r#"
package p;
    int n = 2;
endpackage
module top;
    int n = 2;
    int bare[n];
    int scoped[p::n];
endmodule
"#,
    );
    assert!(err.contains("unpacked array 'bare' dimension size must be a constant expression"), "{err}");
    assert!(err.contains("unpacked array 'scoped' dimension size must be a constant expression"), "{err}");
}
