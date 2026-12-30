// Workaround form: the same lookup over the module array itself, with its
// length written as a constant.
`timescale 1ns/1ns
module n8_open_array;
  parameter int N = 1000000;
  localparam int NT = 8;
  bit t = 0;
  int unsigned wakes = 0;
  real curve [0:7] = '{9.0e-3, 8.5e-3, 7.5e-3, 6.0e-3, 4.0e-3, 1.5e-3, -1.0e-3, -4.0e-3};
  real v = 0.0, acc = 0.0;
  function automatic real lookup(input real step, input real v);
    int k;
    if (v < 0.0)                   k = -1;
    else if (v >= (NT - 1) * step) k = NT - 1;
    else                           k = int'($floor(v / step));
    if (k < 0) return curve[0];
    if (k >= NT - 1) return curve[NT-1];
    return curve[k] + (curve[k+1] - curve[k]) * (v - k * step) / step;
  endfunction
  always @(t) begin : blk
    acc = acc + lookup(0.25, v);
    v = v + 1.0e-3;
    if (v > 2.2) v = -0.1;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n8 wakes=%0d acc=%0.9e", wakes, acc);
    $finish;
  end
endmodule
