// e5_nba_fanout: one clocked process writes a nonblocking update every
// cycle, and eight processes sensitive to that variable wake on each update.
// Per cycle: two clock edges, one clocked wake, one NBA, eight fan-out wakes.
`timescale 1ns/1ns
module top;
`ifndef N
  `define N 600000
`endif
  bit clk = 0;
  int v = 1, cyc = 0;
  int r0 = 0, r1 = 0, r2 = 0, r3 = 0, r4 = 0, r5 = 0, r6 = 0, r7 = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    v <= v * 1664525 + 1013904223;
    cyc <= cyc + 1;
  end
  always @(v) r0 = r0 + v;
  always @(v) r1 = r1 ^ (v >> 1);
  always @(v) r2 = r2 + (v & 32'hffff);
  always @(v) r3 = (r3 << 1) ^ v;
  always @(v) r4 = r4 - (v >>> 3);
  always @(v) r5 = r5 + (v[0] ? 5 : 7);
  always @(v) r6 = r6 ^ (v + 32'h9e3779b9);
  always @(v) r7 = r7 + (v > 0 ? 1 : -1);
  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    #(`N * 10);
    $display("CHECKSUM e5_nba_fanout cycles=%0d v=%0d r=%0d,%0d,%0d,%0d,%0d,%0d,%0d,%0d",
             cyc, v, r0, r1, r2, r3, r4, r5, r6, r7);
    $finish;
  end
endmodule
