//! §6.11.3, §7.4.2, §11.8.1: an element of a signed array is signed, so it is
//! sign-extended in a wider signed expression. The cells started without their
//! sign, which a store in the two-state executor leaves as it is, so `m[1] * b`
//! was unsigned until another kind of write reached `m[1]`. Icarus Verilog 13.0
//! and the reference run print the same values.

use xezim::simulate;

fn printed(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn an_element_driven_by_combinational_logic_keeps_its_sign() {
    let src = r#"module top;
  logic signed [7:0] a = 0, b = 3;
  logic signed [7:0] m [4];
  byte n [2];
  logic signed [7:0] g [2][2];
  logic [7:0] u [2];
  int i = 1;
  logic signed [15:0] sum, product, wide, nested, plain;
  logic less;
  assign m[1] = a;
  always_comb n[1] = a;
  always_comb g[1][1] = a;
  assign u[1] = a;
  always_comb begin
    sum = m[i] + b;
    product = m[1] * b;
    less = m[i] < b;
  end
  always_comb wide = n[1] * b;
  always_comb nested = g[i][1] * b;
  always_comb plain = u[1] * b;
  initial begin
    #1 a = -5;
    #1 $display("%0d %0d %0d", sum, product, less);
    $display("%0d %0d %0d", wide, nested, plain);
    $finish;
  end
endmodule
"#;
    assert_eq!(printed(src), ["-2 -15 1", "-15 -15 753"]);
}
