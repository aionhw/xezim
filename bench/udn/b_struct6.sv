`timescale 1fs/1fs
// s2r_norton_t and resolve_norton: a six-field Norton struct nettype and
// its pure resolution function, as an analog-modelling flow generates them.
package s2r_bench_pkg;
  localparam real V_UNBOUNDED = 1e+30;
  typedef struct {
    real g;     // conductance, piecewise constant per event (S)
    real j;     // Norton short-circuit current at t_ev (A)
    real dj;    // Norton current slope dj/dt until next event (A/s)
    real t_ev;  // event timestamp (s)
    real v_lo;  // lower segment validity bound (V); v_lo >= v_hi unbounded
    real v_hi;  // upper segment validity bound (V)
  } s2r_norton_t;
  function automatic s2r_norton_t resolve_norton(input s2r_norton_t drivers[]);
    s2r_norton_t tot;
    real t_max, lo_k, hi_k;
    tot.g = 0.0;
    tot.j = 0.0;
    tot.dj = 0.0;
    tot.t_ev = 0.0;
    tot.v_lo = -V_UNBOUNDED;
    tot.v_hi = V_UNBOUNDED;
    if (drivers.size() == 0) return tot;
    t_max = drivers[0].t_ev;
    foreach (drivers[k]) begin
      if (drivers[k].t_ev > t_max) t_max = drivers[k].t_ev;
    end
    tot.t_ev = t_max;
    foreach (drivers[k]) begin
      tot.g  += drivers[k].g;
      tot.j  += drivers[k].j + drivers[k].dj * (t_max - drivers[k].t_ev);
      tot.dj += drivers[k].dj;
      lo_k = drivers[k].v_lo;
      hi_k = drivers[k].v_hi;
      if (lo_k < hi_k) begin
        if (lo_k > tot.v_lo) tot.v_lo = lo_k;
        if (hi_k < tot.v_hi) tot.v_hi = hi_k;
      end
    end
    return tot;
  endfunction
  nettype s2r_norton_t s2r_norton with resolve_norton;
endpackage
module top;
  import s2r_bench_pkg::*;
  s2r_norton_t d0, d1, d2, d3;
  s2r_norton n;
  assign n = d0;
  assign n = d1;
  assign n = d2;
  assign n = d3;
  initial begin
    d0.g = 1.0;
    d0.j = 0.0;
    d0.dj = 0.0;
    d0.t_ev = 0.0;
    d0.v_lo = 1.0;
    d0.v_hi = 0.0;
    d1.g = 2.0;
    d1.j = 0.0;
    d1.dj = 0.0;
    d1.t_ev = 0.0;
    d1.v_lo = 1.0;
    d1.v_hi = 0.0;
    d2.g = 3.0;
    d2.j = 0.0;
    d2.dj = 0.0;
    d2.t_ev = 0.0;
    d2.v_lo = 1.0;
    d2.v_hi = 0.0;
    d3.g = 4.0;
    d3.j = 0.0;
    d3.dj = 0.0;
    d3.t_ev = 0.0;
    d3.v_lo = 1.0;
    d3.v_hi = 0.0;
  end
  function automatic string result();
    return $sformatf("%g %g", n.g, n.j);
  endfunction
  int i;
  initial begin
    for (i = 0; i < 1000000; i++) begin
      #1;
      case (i & 3)
        0: d0.j = real'(i);
        1: d1.j = real'(i);
        2: d2.j = real'(i);
        3: d3.j = real'(i);
      endcase
    end
    #1 $display("FINAL %s", result());
    $finish;
  end
endmodule
