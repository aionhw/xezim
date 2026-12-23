// A free-running timed loop with a real-valued delay that reads the time
// and calls a real math function on every pass: 200000 passes.
`timescale 1ns/1ps
module top;
  real d = 0.5, x = 1.0, t_last = 0.0;
  int  n = 0;
  always begin
    #(d);
    x = x * $exp(-0.001 * ($realtime - t_last)) + 0.001;
    t_last = $realtime;
    n = n + 1;
  end
  initial begin
    #(200000 * 0.5 + 0.25);
    $display("n=%0d x=%0.15g", n, x);
    $finish;
  end
endmodule
