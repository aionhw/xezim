// Natural form: package functions over an open-array formal `real tab[]`
// (§7.5, §13.5), called with a fixed-size module array and passing the
// formal on to another such function, reading its length with size()
// (§7.5.1).
`timescale 1ns/1ns
package n8_pkg;
  function automatic int segment(input real tab[], input real step, input real v);
    int n, k;
    n = tab.size();
    if (v < 0.0)                  k = -1;
    else if (v >= (n - 1) * step) k = n - 1;
    else                          k = int'($floor(v / step));
    return k;
  endfunction
  function automatic real lookup(input real tab[], input real step, input real v);
    int n, k;
    n = tab.size();
    k = segment(tab, step, v);
    if (k < 0) return tab[0];
    if (k >= n - 1) return tab[n-1];
    return tab[k] + (tab[k+1] - tab[k]) * (v - k * step) / step;
  endfunction
endpackage
module n8_open_array;
  import n8_pkg::*;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  real curve [0:7] = '{9.0e-3, 8.5e-3, 7.5e-3, 6.0e-3, 4.0e-3, 1.5e-3, -1.0e-3, -4.0e-3};
  real v = 0.0, acc = 0.0;
  always @(t) begin : blk
    acc = acc + lookup(curve, 0.25, v);
    v = v + 1.0e-3;
    if (v > 2.2) v = -0.1;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n8 wakes=%0d acc=%0.9e", wakes, acc);
    $finish;
  end
endmodule
