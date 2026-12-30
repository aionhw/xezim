// Natural form: a function with an inout real argument (§13.5.2).
`timescale 1ns/1ns
module n2b_inout_real;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  function automatic void advance(inout real v, input real k);
    v = v * k + 1.0e-6;
  endfunction
  real v = 1.0;
  always @(t) begin : blk
    advance(v, 0.9999999);
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n2b wakes=%0d v=%0.9e", wakes, v);
    $finish;
  end
endmodule
