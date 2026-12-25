// e10_pole_bank: a bank of complex poles stepped by recursive convolution,
// the inner loop of a rational (pole-residue) macromodel. Each time step
// the block forms the output as a weighted sum of the pole states
// (y = d*u + sum Re(r_k * w_k)), then advances every state by one step
// (w_k = q_k * w_k + u) on separate real and imaginary arrays, writes the
// output into a circular delay line that feeds back into the next input,
// and re-arms itself with a delay (`tick <= #(TSTEP) ~tick`). The state
// arrays are larger than a two-state bail can save up front, so their
// stores are journaled.
`timescale 1ps/1ps
module top;
`ifndef N
  `define N 20000
`endif
`ifndef NP
  `define NP 512
`endif
  localparam int NP = `NP;
  localparam int ND = 4096;
  localparam real TSTEP = 5.0;
  real q_r [0:NP-1];
  real q_i [0:NP-1];
  real r_r [0:NP-1];
  real r_i [0:NP-1];
  real w_r [0:NP-1];
  real w_i [0:NP-1];
  real dly [0:ND-1];
  real u = 0.0, y = 0.0, acc, tmp, chk = 0.0;
  int  n = 0, k;
  bit  tick = 1'b0;

  initial begin : init
    int i;
    real rho, th;
    for (i = 0; i < NP; i = i + 1) begin
      rho = 0.90 + 0.009 * (i % 10);
      th = 3.141592653589793 * (i + 1) / (NP + 1);
      q_r[i] = rho * $cos(th);
      q_i[i] = rho * $sin(th);
      r_r[i] = ((i & 1) ? -1.0 : 1.0) / (i + 1);
      r_i[i] = 0.5 / (i + 2);
      w_r[i] = 0.0;
      w_i[i] = 0.0;
    end
    for (i = 0; i < ND; i = i + 1) dly[i] = 0.0;
  end

  always @(tick) begin : step
    u = (((n % 64) < 32) ? 1.0 : -1.0) + 0.25 * dly[(n - 37) & (ND - 1)];
    acc = 0.0;
    for (k = 0; k < NP; k = k + 1)
      acc = acc + r_r[k] * w_r[k] - r_i[k] * w_i[k];
    y = 0.5 * u + acc * 1.0e-2;
    for (k = 0; k < NP; k = k + 1) begin
      tmp = q_r[k] * w_r[k] - q_i[k] * w_i[k] + u;
      w_i[k] = q_r[k] * w_i[k] + q_i[k] * w_r[k];
      w_r[k] = tmp;
    end
    dly[n & (ND - 1)] = y;
    chk = chk + y * ((n & 7) + 1);
    n = n + 1;
    if (n < `N) tick <= #(TSTEP) ~tick;
  end

  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    #1;  // after the arrays are set up, with the block waiting
    tick = 1'b1;
    wait (n == `N);
    $display("CHECKSUM e10_pole_bank steps=%0d y=%0.12g chk=%0.12g bits=%h,%h,%h",
             n, y, chk, $realtobits(chk), $realtobits(w_r[NP-1]), $realtobits(w_i[7]));
    $finish;
  end
endmodule
