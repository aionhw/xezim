//! §11.8.1: a whole element of a multi-dimensional unpacked array keeps its
//! declared signedness even when its indices are variables. A bit-select of
//! that element remains unsigned.

use xezim::simulate;

#[test]
fn multidim_variable_index_element_sign() {
    let src = r#"module top;
  logic [7:0] u [4][4];
  logic signed [7:0] s [4][4];
  logic signed [31:0] b = -7;
  int i = 1, j = 2;
  logic [63:0] sum, shifted, picked, pick_bit, pick_const;

  always_comb begin
    sum = u[i][j] + b;
    shifted = (u[i][2] >>> 2) + b;
    picked = i == 1 ? b : u[i][j];
    pick_bit = s[i][j][7] + b;
    pick_const = s[1][2][7] + b;
  end

  initial begin
    foreach (u[x, y]) begin
      u[x][y] = 100;
      s[x][y] = -100;
    end
    #1 $display("%h %h %h %h %h", sum, shifted, picked, pick_bit, pick_const);
  end
endmodule
"#;

    let sim = simulate(src, 100).expect("simulate");
    let output: Vec<_> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(
        output,
        ["000000010000005d 0000000100000012 00000000fffffff9 00000000fffffffa 00000000fffffffa"]
    );
}
