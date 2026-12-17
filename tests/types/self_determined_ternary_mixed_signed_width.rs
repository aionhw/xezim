//! IEEE 1800-2023 §11.4.11 / §11.6.1: the operands of `?:` are extended to
//! the wider of the two widths, also when the conditional is self-determined
//! (the operand of a reduction, a concatenation item). Signed operands are
//! sign-extended. Compiled code (continuous assignments, `always_comb`) kept
//! the selected arm's own width, so `^(a ? b : c)` with a 2-bit signed `b`
//! and a 3-bit `c` reduced 2 bits instead of 3.

#[test]
fn self_determined_ternary_extends_to_wider_arm() {
    let src = r#"
module top;
  reg a = 1;
  reg signed [1:0] b = 2'sb11;
  reg signed [2:0] c = 3'sb000;
  reg [1:0] ub = 2'b11;
  reg [2:0] uc = 3'b000;
  wire y = ^(a ? b : c);
  wire [5:0] cat = {a ? b : c, 3'b000};
  wire yu = ^(a ? ub : uc);
  wire [2:0] sel = a ? b : c;
  reg z;
  always_comb z = ^(a ? b : c);
  initial #1 $display("T|%b %b %b %b %b %b", y, cat, yu, sel, z, ^(a ? b : c));
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate self-determined ternary");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, ["T|1 111000 0 111 1 1"]);
}
