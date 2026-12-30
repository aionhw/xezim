// Workaround form: the same walk over the module array, with the struct's
// members as plain reals and the current written out at each use.
`timescale 1ns/1ns
module n10_walk;
  parameter int N = 1000000;
  localparam int NT = 8;
  bit t = 0;
  int unsigned wakes = 0;
  real curve [0:7] = '{9.0e-3, 8.5e-3, 7.5e-3, 6.0e-3, 4.0e-3, 1.5e-3, -1.0e-3, -4.0e-3};
  real rV = 0.0, rI = 0.0, rR = 100.0;
  int acc = 0;
  function automatic int crossing(input real step, input real vv, input real ii, input real rr);
    int k;
    if (curve[0] + ((rr > 1.0e20) ? ii : (vv - 0.0) / rr + ii) <= 0.0)
      k = -1;
    else if (curve[NT-1] + ((rr > 1.0e20) ? ii : (vv - (NT - 1) * step) / rr + ii) >= 0.0)
      k = NT - 1;
    else begin
      k = 0;
      while (curve[k+1] + ((rr > 1.0e20) ? ii : (vv - (k + 1) * step) / rr + ii) > 0.0)
        k = k + 1;
    end
    return k;
  endfunction
  always @(t) begin : blk
    acc = acc + crossing(0.25, rV, rI, rR);
    rV = rV + 1.0e-3;
    if (rV > 2.5) rV = -0.5;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n10 wakes=%0d acc=%0d", wakes, acc);
    $finish;
  end
endmodule
