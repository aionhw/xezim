// Workaround form: the same instance with each struct member a real.
`timescale 1ns/1ns
module n11_cell(input bit t, output real acc_o);
  real xV, xI, xR, yV, yI, yR, gg, jj;
  real g = 1.0e-3, acc = 0.0;
  always @(t) begin : blk
    if (g == 0.0) begin xV = 0.0; xI = 0.5 * g; xR = 1.0e30; end
    else begin xV = (0.5 * g) / g; xI = 0.0; xR = 1.0 / g; end
    gg = 1.0 / xR + 2.5e-4;
    jj = xV / xR + xI;
    if (gg == 0.0) begin yV = 0.0; yI = jj; yR = 1.0e30; end
    else begin yV = jj / gg; yI = 0.0; yR = 1.0 / gg; end
    acc = acc + xV + yR * 1.0e-6 + yI;
    g = g * 1.0000001;
  end
  assign acc_o = acc;
endmodule
module n11_instance_struct;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  real acc;
  n11_cell u0(.t(t), .acc_o(acc));
  always @(t) begin
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    #0 $display("n11 wakes=%0d acc=%0.9e", wakes, acc);
    $finish;
  end
endmodule
