// e3_real_block: the real-valued counterpart of e2_int_block. An
// event-driven exact update of a 3-state linear network: one edge-triggered
// block wakes on its input or on its own delayed re-arm (`wake <= #(h) gen`),
// reads $realtime, advances the state over the elapsed time with $exp, and
// picks the next wake from a curvature bound with $sqrt. About 100 real
// operations and 4 math calls per wake.
`timescale 1fs/1fs
module top;
`ifndef N
  `define N 80
`endif
  real u = 0.0;
  real s0 = 0.0, s1 = 0.0, s2 = 0.0;
  real t_last = 0.0;
  int  wake = 0, gen = 0, n_wake = 0;
  localparam real L0 = -2.0e5, L1 = -1.1e6, L2 = -4.3e7;
  localparam real B0 = 3.0e3, B1 = -1.2e3, B2 = 4.0e2;
  localparam real C0 = 0.6, C1 = 0.3, C2 = 0.1;
  localparam real TOL = 1.0e-5;
  real h, z, e, p, v, bnd, h_next, d0, d1, d2;
  always @(u or wake) begin : step
    n_wake = n_wake + 1;
    if ($realtime > t_last) begin
      h = ($realtime - t_last) * 1.0e-15;
      z = L0 * h; e = $exp(z); p = (z > -1.0e-5 && z < 1.0e-5) ? 1.0 + 0.5 * z : (e - 1.0) / z;
      s0 = e * s0 + h * p * B0 * u;
      z = L1 * h; e = $exp(z); p = (z > -1.0e-5 && z < 1.0e-5) ? 1.0 + 0.5 * z : (e - 1.0) / z;
      s1 = e * s1 + h * p * B1 * u;
      z = L2 * h; e = $exp(z); p = (z > -1.0e-5 && z < 1.0e-5) ? 1.0 + 0.5 * z : (e - 1.0) / z;
      s2 = e * s2 + h * p * B2 * u;
    end
    t_last = $realtime;
    v = C0 * s0 + C1 * s1 + C2 * s2;
    d0 = L0 * s0 + B0 * u; d1 = L1 * s1 + B1 * u; d2 = L2 * s2 + B2 * u;
    bnd = (d0 < 0.0 ? -d0 : d0) * C0 * -L0 + (d1 < 0.0 ? -d1 : d1) * C1 * -L1
        + (d2 < 0.0 ? -d2 : d2) * C2 * -L2;
    h_next = (bnd > 0.0) ? $sqrt(2.0 * TOL / bnd) : 1.0e-6;
    if (h_next > 1.0e-9) h_next = 1.0e-9;
    gen = gen + 1;
    wake <= #(h_next * 1.0e15) gen;
  end
  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    repeat (`N) begin
      u = 1.0 - u;
      #(5.0e9);
    end
    $display("CHECKSUM e3_real_block events=%0d v=%0.12g bits=%h,%h,%h,%h",
             n_wake, v, $realtobits(v), $realtobits(s0), $realtobits(s1), $realtobits(s2));
    $finish;
  end
endmodule
