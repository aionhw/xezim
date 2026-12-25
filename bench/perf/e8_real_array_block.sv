// e8_real_array_block: an event-driven exact update of a 4-node linear
// network in modal form, written with unpacked real arrays and loops: the
// state goes to modal coordinates (q = Vi * x), each mode advances over the
// elapsed time with $exp and a phi1(z) function, the state comes back
// (x = Vm * q), and a sweep with an early exit bounds the curvature for the
// next wake ($sqrt). 1-D and 2-D real arrays are indexed by loop variables;
// the block re-arms itself with a real delay (`wake <= #(h) gen`), as in
// e3_real_block.
`timescale 1fs/1fs
module top;
`ifndef N
  `define N 8
`endif
  localparam int NC = 4;
  localparam real TOL = 1.0e-5;
  real u = 0.0;
  real lam [0:NC-1];
  real bv [0:NC-1];
  real cv [0:NC-1];
  real vm [0:NC-1][0:NC-1];
  real vi [0:NC-1][0:NC-1];
  real x [0:NC-1];
  real q [0:NC-1];
  real t_last = 0.0, v = 0.0;
  int  wake = 0, gen = 0, n_wake = 0, n_sweep = 0;

  // phi1(z) = (e^z - 1) / z, with its series near 0.
  function automatic real phi1(input real z);
    if (z > -1.0e-5 && z < 1.0e-5) return 1.0 + 0.5 * z;
    return ($exp(z) - 1.0) / z;
  endfunction

  initial begin : init
    int i, k;
    for (k = 0; k < NC; k = k + 1) begin
      lam[k] = -2.0e5 * (k + 1) * (k + 1);
      bv[k] = 3.0e3 / (k + 1);
      cv[k] = 0.4 - 0.1 * k;
      x[k] = 0.0;
      q[k] = 0.0;
    end
    // A symmetric orthogonal basis (a scaled Hadamard matrix): vi = vm.
    for (i = 0; i < NC; i = i + 1)
      for (k = 0; k < NC; k = k + 1) begin
        vm[i][k] = ((i & k) == 0 || (i & k) == 3) ? 0.5 : -0.5;
        vi[i][k] = vm[i][k];
      end
  end

  real h, z, acc, d, off, bnd, h_next;
  int  i, k, it;
  always @(u or wake) begin : step
    n_wake = n_wake + 1;
    h = ($realtime - t_last) * 1.0e-15;
    t_last = $realtime;
    for (k = 0; k < NC; k = k + 1) begin
      acc = 0.0;
      for (i = 0; i < NC; i = i + 1) acc = acc + vi[k][i] * x[i];
      z = lam[k] * h;
      q[k] = $exp(z) * acc + h * phi1(z) * bv[k] * u;
    end
    v = 0.0;
    for (i = 0; i < NC; i = i + 1) begin
      acc = 0.0;
      for (k = 0; k < NC; k = k + 1) acc = acc + vm[i][k] * q[k];
      x[i] = acc;
      v = v + cv[i] * acc;
    end
    bnd = 0.0;
    for (it = 0; it < 6; it = it + 1) begin
      off = 0.0;
      for (k = 0; k < NC; k = k + 1) begin
        d = lam[k] * q[k] + bv[k] * u;
        off = off + (d < 0.0 ? -d : d) * -lam[k];
      end
      bnd = bnd + off * 0.5;
      n_sweep = n_sweep + 1;
      if (off < 3.0e9) break;
    end
    h_next = (bnd > 0.0) ? $sqrt(2.0 * TOL / bnd) : 1.0e-6;
    if (h_next > 1.0e-9) h_next = 1.0e-9;
    gen = gen + 1;
    wake <= #(h_next * 1.0e15) gen;
  end

  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    #1;  // after the arrays are set up, with the block waiting
    repeat (`N) begin
      u = 1.0 - u;
      #(5.0e9);
    end
    $display("CHECKSUM e8_real_array_block events=%0d sweeps=%0d v=%0.12g bits=%h,%h,%h",
             n_wake, n_sweep, v, $realtobits(v), $realtobits(x[0]), $realtobits(q[3]));
    $finish;
  end
endmodule
