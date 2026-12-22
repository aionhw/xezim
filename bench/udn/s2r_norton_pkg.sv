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
