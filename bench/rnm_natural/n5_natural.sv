// Natural form: a user-defined nettype resolution function that counts its
// drivers with `n++` (§6.6.7, §11.4.2).
`timescale 1ns/1ns
module n5_resolver_incr;
  parameter int N = 1000000;
  function automatic real ravg(input real d[]);
    real s;
    int n;
    s = 0.0;
    n = 0;
    foreach (d[i]) begin
      s += d[i];
      n++;
    end
    return (n > 0) ? s / n : 0.0;
  endfunction
  nettype real rnet with ravg;
  rnet r;
  real a = 0.0, b = 0.5;
  assign r = a;
  assign r = b;
  int unsigned wakes = 0;
  real acc = 0.0;
  always @(r) begin
    wakes = wakes + 1;
    acc = acc + r;
  end
  initial forever #1 a = (a == 0.0) ? 1.0 : 0.0;
  initial begin
    #(N);
    #0;
    $display("n5 wakes=%0d acc=%0.1f", wakes, acc);
    $finish;
  end
endmodule
