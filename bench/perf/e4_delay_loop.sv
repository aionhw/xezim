// e4_delay_loop: a free-running `always begin #(d); ... end` loop with a
// real-valued delay that reads $realtime and calls $exp on every pass.
`timescale 1ns/1ps
module top;
`ifndef N
  `define N 1000000
`endif
  real d = 0.5, x = 1.0, t_last = 0.0;
  int  n = 0;
  always begin
    #(d);
    x = x * $exp(-0.001 * ($realtime - t_last)) + 0.001;
    t_last = $realtime;
    n = n + 1;
  end
  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    #(`N * 0.5 + 0.25);
    $display("CHECKSUM e4_delay_loop events=%0d x=%0.15g bits=%h", n, x, $realtobits(x));
    $finish;
  end
endmodule
