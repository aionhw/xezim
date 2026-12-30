// Natural form: a function returning an unpacked struct whose result is
// another struct-returning call (`return mk(...)`), assigned whole to a
// struct variable (§7.2, §10.6, §13.4.1).
`timescale 1ns/1ns
package n9_pkg;
  typedef struct { real V; real I; real R; } ee_t;
  function automatic ee_t mk(input real g, input real j);
    if (g == 0.0) return '{V: 0.0, I: j, R: 1.0e30};
    return '{V: j / g, I: 0.0, R: 1.0 / g};
  endfunction
  function automatic ee_t combine(input ee_t a, input real g_more);
    return mk(1.0 / a.R + g_more, a.V / a.R + a.I);
  endfunction
endpackage
module n9_nested_struct;
  import n9_pkg::*;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  ee_t x, y;
  real g = 1.0e-3, acc = 0.0;
  always @(t) begin : blk
    x = mk(g, 0.5 * g);
    y = combine(x, 2.5e-4);
    acc = acc + x.V + y.R * 1.0e-6 + y.I;
    g = g * 1.0000001;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n9 wakes=%0d acc=%0.9e", wakes, acc);
    $finish;
  end
endmodule
