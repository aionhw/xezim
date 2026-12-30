// Workaround form: the same working values at module scope.
`timescale 1ns/1ns
module n1_block_locals;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  real x = 0.25, y = 0.0;
  real a, b;
  always @(t) begin : blk
    a = x * 0.999 + 0.001;
    b = a * a + 0.5 * a;
    x = b - 0.5 * a * a;
    y = y + b;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n1 wakes=%0d y=%0.9e", wakes, y);
    $finish;
  end
endmodule
