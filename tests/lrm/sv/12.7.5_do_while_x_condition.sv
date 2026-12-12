// IEEE 1800-2023 12.7.5, 12.4: a do-while loop repeats while its condition is
// true; an x condition is false and ends the loop. The compiled loop branched
// back unless the condition was a definite 0, so `while (r && n < 8)` with
// r = x ran until `n < 8` turned false (and `while (r)` never ended). Checked
// in an initial block and in an edge-triggered block.
module dwx;
  reg clk = 0;
  reg r;
  reg [7:0] n, q, m;
  always @(posedge clk) begin
    n = 0;
    do n = n + 1; while (r && n < 8);
    q <= n;
  end
  initial begin
    m = 0;
    do m = m + 1; while (r && m < 8);
    #1 clk = 1;
    #1 $display("T|12.7.5x|q=%0d m=%0d", q, m);
    r = 1;
    m = 0;
    do m = m + 1; while (r && m < 8);
    #1 clk = 0;
    #1 clk = 1;
    #1 $display("T|12.7.5x|q=%0d m=%0d", q, m);
    $finish;
  end
endmodule
