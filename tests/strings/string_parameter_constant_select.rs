//! §6.16, §11.2.1: an index into a `string` parameter reads a character, a
//! `byte`, in a constant expression as it does at run time. Constant folding
//! used to read one bit of the vector that stores the text, so
//! `localparam byte C1 = P[1]` of `"abc"` was 1 instead of 98 (`"b"`),
//! `$bits(P[0])` was 0 and `P[1] == "b"` was false (aionhw/xezim#2272). An
//! untyped parameter set from a string literal is a vector, and its index
//! stays a bit select.

use xezim::simulate;

fn out(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

const DESIGN: &str = r#"
package p;
  parameter string PS = "xyz";
endpackage
module sub #(parameter string Q = "abc");
  localparam byte D = Q[2];
  initial #2 $display("%s override Q[2] %0d", D == 117 ? "PASS" : "FAIL", D);
endmodule
module tb;
  parameter string P = "abc";
  parameter string H = "\xff";
  parameter U = "abc";
  localparam string L = "def";
  localparam byte C1 = P[1];
  localparam byte C3 = P[3];
  localparam byte N = H[0];
  localparam int  W = $bits(L[0]);
  localparam byte K = p::PS[1];
  localparam bit  E = (L[1] == "e");
  localparam int  UB = U[1];
  localparam byte CAT = {P[0]};
  sub #(.Q("stu")) s();
  for (genvar i = 0; i < 3; i++) begin : g
    localparam byte G = P[i];
    initial #1 $display("%s generate P[%0d] %0d", G == P[i] && G == 97 + i ? "PASS" : "FAIL", i, G);
  end
  task automatic check(string what, int got, int want);
    $display("%s %s %0d", got == want ? "PASS" : "FAIL", what, got);
  endtask
  initial begin
    check("localparam P[1]", C1, 98);
    check("out of range P[3]", C3, 0);
    check("signed byte H[0]", N, -1);
    check("$bits(L[0])", W, 8);
    check("package p::PS[1]", K, 121);
    check("L[1] == \"e\"", E, 1);
    check("untyped U[1] bit select", UB, 1);
    check("concatenation {P[0]}", CAT, 97);
    check("run time P[1]", P[1], 98);
  end
endmodule
"#;

#[test]
fn string_parameter_select_reads_a_character_in_a_constant() {
    let o = out(DESIGN);
    let fails: Vec<_> = o.iter().filter(|l| !l.starts_with("PASS")).collect();
    assert!(fails.is_empty(), "{o:#?}");
    assert_eq!(o.len(), 13, "{o:#?}");
}

/// The `string` parameter `NAME` of one module does not make another
/// module's vector parameter `NAME` a string: its index stays a bit select,
/// including in an override its parent writes (§6.16, §23.10).
#[test]
fn string_parameter_select_is_decided_by_the_declaring_module() {
    let o = out(r#"
module vec #(parameter logic [15:0] NAME = 16'h00f2, parameter int W = 0);
  localparam bit X = NAME[1];
  initial $display("%s vec NAME[1] %0d W %0d", X == 1 && W == 98 ? "PASS" : "FAIL", X, W);
endmodule
module str #(parameter string NAME = "abc");
  localparam byte C = NAME[1];
  initial $display("%s str NAME[1] %0d", C == 98 ? "PASS" : "FAIL", C);
endmodule
module tb;
  parameter string NAME = "abc";
  vec #(.W(NAME[1])) v();
  str s();
endmodule
"#);
    assert!(o.iter().all(|l| l.starts_with("PASS")), "{o:#?}");
    assert_eq!(o.len(), 2, "{o:#?}");
}

/// A design elaborated after another on the same thread does not inherit
/// its `string` parameters (§6.16).
#[test]
fn string_parameter_select_does_not_leak_between_designs() {
    let first = out(r#"
module tb;
  parameter string P = "abc";
  localparam byte C = P[1];
  initial $display("%s first %0d", C == 98 ? "PASS" : "FAIL", C);
endmodule
"#);
    let second = out(r#"
module tb;
  parameter logic [15:0] P = 16'h00f2;
  localparam bit C = P[1];
  initial $display("%s second %0d", C == 1 ? "PASS" : "FAIL", C);
endmodule
"#);
    assert_eq!(first, ["PASS first 98"]);
    assert_eq!(second, ["PASS second 1"]);
}
