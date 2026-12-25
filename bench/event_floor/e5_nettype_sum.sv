// Event floor (e): a real nettype resolved by summing its drivers. Two
// continuous drivers; one toggles each time unit, and one reader wakes on
// the resolved net.
`timescale 1ns/1ns
module e5_nettype_sum;
  parameter int N = 1000000;
  function automatic real rsum(input real d[]);
    real s = 0.0;
    foreach (d[i]) s += d[i];
    return s;
  endfunction
  nettype real rnet with rsum;
  rnet n;
  real a = 0.0, b = 0.5;
  assign n = a;
  assign n = b;
  int unsigned wakes = 0;
  real acc = 0.0;
  always @(n) begin
    wakes = wakes + 1;
    acc = acc + n;
  end
  initial forever #1 a = (a == 0.0) ? 1.0 : 0.0;
  initial begin
    #(N);
    #0;
    $display("e5 wakes=%0d acc=%0.1f", wakes, acc);
    $finish;
  end
endmodule
