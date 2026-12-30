// Workaround form: the same members assigned one by one.
`timescale 1ns/1ns
module n3_struct_assign;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  typedef struct { real V; real I; real R; } ee_t;
  ee_t d;
  real g = 1.0e-3, j = 1.0e-3, acc = 0.0;
  always @(t) begin : blk
    d.V = j / g;
    d.I = 0.0;
    d.R = 1.0 / g;
    acc = acc + d.V + d.R * 1.0e-6;
    j = j * 1.0000001;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n3 wakes=%0d acc=%0.9e", wakes, acc);
    $finish;
  end
endmodule
