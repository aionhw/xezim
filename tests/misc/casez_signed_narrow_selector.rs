//! IEEE 1800-2023 §12.5 sizes a `casez`/`casex` selector and every label to
//! the wider of them; §11.8.2 sign-extends a signed operand to that wider
//! width. On the two-state executor a signed selector narrower than a signed
//! label was zero-extended before the masked wildcard compare, so a negative
//! selector did not match the wider label (its sign bits were missing).
//!
//! Plain `case` already matches the four-state VM here; the regression covers
//! the negative selector under both `casez` and `casex`.

use xezim::simulate;

fn printed(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn signed_narrow_selector_sign_extends_to_the_wider_label() {
    let src = r#"module top;
  logic signed [1:0] s = 2'b01;
  logic [7:0] y, z, yx, zx;
  always_comb casez (s) 3'sb011: y = 1; default: y = 4; endcase
  always_comb case  (s) 3'sb011: z = 1; default: z = 4; endcase
  always_comb casex (s) 3'sb011: yx = 1; default: yx = 4; endcase
  always_comb case  (s) 3'sb011: zx = 1; default: zx = 4; endcase
  initial begin
    #1 s = 2'b11;
    #1 $display("casez %0d case %0d casex %0d case %0d", y, z, yx, zx);
    $finish;
  end
endmodule
"#;
    // s = 2'sb11 = -1; the label 3'sb011 = 3, so the selector cannot match;
    // every arm must take the default (4), as the reference simulator prints.
    assert_eq!(printed(src), ["casez 4 case 4 casex 4 case 4"]);
}
