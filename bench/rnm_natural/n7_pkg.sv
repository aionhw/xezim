// A struct nettype and its resolution function declared in a package (§6.6.7).
package n7_ee;
  typedef struct { real V; real I; real R; } ee_t;
  function automatic ee_t res_ee(input ee_t d[]);
    ee_t r;
    real g, j;
    g = 0.0;
    j = 0.0;
    foreach (d[k]) begin
      g += 1.0 / d[k].R;
      j += d[k].V / d[k].R + d[k].I;
    end
    r.V = j / g;
    r.I = j;
    r.R = 1.0 / g;
    return r;
  endfunction
  nettype ee_t ee_net with res_ee;
endpackage
