//! §12.5: the items of a `case` are compared in the order they are written, so
//! the first of two items with one label is taken. Where every arm assigns a
//! constant to one variable, the block reads a lookup table, and there the last
//! item overwrote the first. Icarus Verilog 13.0 prints the same values.

use xezim::simulate;

#[test]
fn the_first_of_two_items_with_one_label_is_taken() {
    let src = r#"module top;
  logic [1:0] s = 1;
  logic [7:0] c, p, m;
  always_comb case (s) 2'd0: c = 1; 2'd0: c = 2; default: c = 3; endcase
  always_comb priority case (s) 2'd0: p = 1; 2'd0: p = 2; default: p = 3; endcase
  always_comb case (s) 2'd3, 2'd0: m = 4; 2'd0, 2'd1: m = 5; default: m = 6; endcase
  initial begin
    for (int i = 0; i < 4; i++) begin
      s = i[1:0];
      #1 $display("%0d: %0d %0d %0d", i, c, p, m);
    end
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("simulate");
    let out: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(out, ["0: 1 1 4", "1: 3 3 5", "2: 3 3 6", "3: 3 3 4"]);
}
