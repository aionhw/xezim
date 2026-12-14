//! §7.4.6: an index outside an unpacked dimension reads x and a write
//! through it is discarded, whatever the index's width. A compiled 2-D
//! element access with a negative lower bound narrowed a 64-bit index to 32
//! bits, so `a[i][0]` with `i = 2**32` read and wrote `a[0][0]`.

#[test]
fn wide_index_past_a_negative_bound_dimension_misses_every_element() {
    let src = r#"
module top;
  logic [7:0] a [-1:1][0:1];
  logic clk = 0;
  longint i, k;
  logic [7:0] r, n;
  always @(posedge clk) begin
    r = a[i][0];
    a[i][0] <= 8'hee;
    n = a[k][1];
  end
  initial begin
    foreach (a[x, y]) a[x][y] = 8'(x * 2 + y + 10);
    i = 64'h1_0000_0000;
    k = -1;
    repeat (2) begin #1 clk = 1; #1 clk = 0; end
    $display("read %h kept %h neg %h", r, a[0][0], n);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect();
    assert_eq!(lines, ["read xx kept 0a neg 09"], "{lines:#?}");
}
