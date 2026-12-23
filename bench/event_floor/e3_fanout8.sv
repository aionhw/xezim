// Event floor (c): one producer updates `q` by NBA; eight readers wake on
// `q`. Per producer step: two clock-loop wakes, one producer wake, one NBA
// update and eight reader wakes.
`timescale 1ns/1ns
module e3_fanout8;
  parameter int N = 1000000;
  bit clk = 0;
  int unsigned q = 0;
  int unsigned r0 = 0, r1 = 0, r2 = 0, r3 = 0, r4 = 0, r5 = 0, r6 = 0, r7 = 0;
  initial forever #1 clk = ~clk;
  always @(posedge clk) q <= q + 1;
  always @(q) r0 = r0 + 1;
  always @(q) r1 = r1 + 1;
  always @(q) r2 = r2 + 1;
  always @(q) r3 = r3 + 1;
  always @(q) r4 = r4 + 1;
  always @(q) r5 = r5 + 1;
  always @(q) r6 = r6 + 1;
  always @(q) r7 = r7 + 1;
  initial begin
    #(2*N);
    $display("e3 q=%0d r=%0d %0d %0d %0d %0d %0d %0d %0d", q, r0, r1, r2, r3, r4, r5, r6, r7);
    $finish;
  end
endmodule
