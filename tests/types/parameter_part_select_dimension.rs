//! IEEE 1800-2023 §11.5.1, §7.4.1: a part-select of a parameter is a constant
//! expression and may bound a dimension (`logic [C[9:7]:0] v`). The integer
//! constant evaluator had no part-select arm, so the bound evaluated to nothing
//! and the variable was declared one bit wide. A bit-select already worked.
//! Expected values are from the reference simulator.

use xezim::simulate;

#[test]
fn a_part_select_of_a_parameter_bounds_a_dimension() {
    let sim = simulate(
        "module top;
  localparam logic [9:0] C5 = 10'b1010000000;
  localparam int P = 10'b1010000000;
  logic [C5[9:7]:0] v5;
  logic [P[9:7]:0] v6;
  logic [C5[9]:0] v7;
  localparam int K = C5[9:7];
  logic [K:0] v8;
  initial $display(\"bits %0d %0d %0d %0d\", $bits(v5), $bits(v6), $bits(v7), $bits(v8));
endmodule",
        100,
    )
    .expect("simulate failed");
    let msgs: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect();
    assert!(msgs.iter().any(|m| m == "bits 6 6 2 6"), "{msgs:#?}");
}
