// Analog of e5 for simulators without nettypes: the two-driver sum as one
// continuous assignment of `a + b`.
`timescale 1ns/1ns
module e5v_real_sum;
  parameter int N = 1000000;
  real a = 0.0, b = 0.5;
  real n;
  assign n = a + b;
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
