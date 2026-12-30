// Natural form: a function over an open-array formal and an unpacked-struct
// formal walks a while loop that passes the struct formal whole to another
// function (§7.2, §7.5, §12.7.4, §13.5).
`timescale 1ns/1ns
package n10_pkg;
  typedef struct { real V; real I; real R; } ee_t;
  function automatic real current(input ee_t d, input real v);
    if (d.R > 1.0e20) return d.I;
    return (d.V - v) / d.R + d.I;
  endfunction
  function automatic int crossing(input real tab[], input real step, input ee_t rest);
    int n, k;
    n = tab.size();
    if (tab[0] + current(rest, 0.0) <= 0.0)
      k = -1;
    else if (tab[n-1] + current(rest, (n - 1) * step) >= 0.0)
      k = n - 1;
    else begin
      k = 0;
      while (tab[k+1] + current(rest, (k + 1) * step) > 0.0)
        k = k + 1;
    end
    return k;
  endfunction
endpackage
module n10_walk;
  import n10_pkg::*;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  real curve [0:7] = '{9.0e-3, 8.5e-3, 7.5e-3, 6.0e-3, 4.0e-3, 1.5e-3, -1.0e-3, -4.0e-3};
  ee_t rest = '{V: 0.0, I: 0.0, R: 100.0};
  int acc = 0;
  always @(t) begin : blk
    acc = acc + crossing(curve, 0.25, rest);
    rest.V = rest.V + 1.0e-3;
    if (rest.V > 2.5) rest.V = -0.5;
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
