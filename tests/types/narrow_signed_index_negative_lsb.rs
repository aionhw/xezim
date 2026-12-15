//! IEEE 1800-2023 §11.5.1 / §11.8.1: a bit-select or indexed part-select of
//! a vector with a negative LSB (`reg [3:-4] din`) rebases the index as
//! `n - (-4)`. With a narrow signed index (`reg signed [4:0] n = -1`) that
//! subtraction is signed, so `n` is sign-extended and selects `din[-1]`.
//! Continuous assignments and `always @*` blocks loaded the bound as an
//! unsigned constant, which zero-extended `n` to 31 and read x; initial
//! blocks and an `integer` index were right.

#[test]
fn narrow_signed_index_into_negative_lsb_vector() {
    let src = r#"
module top;
  reg [3:-4] din = 8'b0001_1000;      // din[0] = 1, din[-1] = 1
  reg [0:7] asc = 8'b0000_0010;       // asc[6] = 1
  reg signed [4:0] n = 0;
  reg signed [3:0] m = 0;
  integer k = 0;
  reg a;
  wire b = din[n];
  wire c = din[k];
  wire [1:0] p = din[n +: 2];
  wire [1:0] q = din[n -: 2];
  wire u = asc[m];
  always @(*) a = din[n];
  initial begin
    #1 n = -1; k = -1; m = 6;
    #1 $display("T|%b %b %b %b %b %b %b %b", a, b, c, p, q, u, din[n], din[n +: 2]);
    n = -4; m = -1;
    #1 $display("T|%b %b %b %b", a, b, p, u);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate narrow signed index");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, ["T|1 1 1 11 10 1 1 11", "T|0 0 00 x"]);
}
