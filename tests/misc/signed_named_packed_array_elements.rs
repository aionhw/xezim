//! §7.4.1, §11.8.1: an element selected from a packed array of a named
//! signed type keeps that type's signedness. The exception applies after an
//! unpacked array index as well, so `a[i][1]` and `b[i][j][1]` must not be
//! treated as unsigned bit selects.

use xezim::simulate;

#[test]
fn named_signed_packed_element_survives_unpacked_indices() {
    let src = r#"module top;
  typedef logic signed [3:0] nib_t;
  nib_t [1:0] p, a [3], b [3][3];
  int i = 1, j = 2;
  logic signed [7:0] plain, one, two;

  always_comb plain = p[1];
  always_comb one = a[i][1];
  always_comb two = b[i][j][1];

  initial begin
    p = 8'hf3;
    foreach (a[x]) a[x] = 8'hf3;
    foreach (b[x]) foreach (b[x, y]) b[x][y] = 8'hf3;
    #1 $display("%0d %0d %0d", plain, one, two);
  end
endmodule
"#;

    let sim = simulate(src, 100).expect("simulate");
    let output: Vec<_> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(output, ["-1 -1 -1"]);
}
