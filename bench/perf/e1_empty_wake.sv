// e1_empty_wake: the per-event floor. One `always @(t)` block whose only
// statement is the delayed NBA that re-arms it, so each time step is one
// wake, one nonblocking update and one delayed-queue entry.
`timescale 1ns/1ns
module top;
`ifndef N
  `define N 2000000
`endif
  int t = 0;
  always @(t) t <= #1 t + 1;
  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    t = 1;
    #(`N);
    $display("CHECKSUM e1_empty_wake events=%0d t=%0d", t, t);
    $finish;
  end
endmodule
