// Natural form: in a module instance, a struct-returning function's result
// assigned whole to the instance's struct variables (§7.2, §10.6, §23.3).
`timescale 1ns/1ns
package n11_pkg;
  typedef struct { real V; real I; real R; } ee_t;
  function automatic ee_t mk(input real g, input real j);
    if (g == 0.0) return '{V: 0.0, I: j, R: 1.0e30};
    return '{V: j / g, I: 0.0, R: 1.0 / g};
  endfunction
  function automatic ee_t combine(input ee_t a, input real g_more);
    return mk(1.0 / a.R + g_more, a.V / a.R + a.I);
  endfunction
endpackage
module n11_cell(input bit t, output real acc_o);
  import n11_pkg::*;
  ee_t x, y;
  real g = 1.0e-3, acc = 0.0;
  always @(t) begin : blk
    x = mk(g, 0.5 * g);
    y = combine(x, 2.5e-4);
    acc = acc + x.V + y.R * 1.0e-6 + y.I;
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
