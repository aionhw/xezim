// Natural form: functions that return and take an unpacked struct (§7.2, §13.4).
`timescale 1ns/1ns
module n2_struct_args;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  typedef struct { real V; real I; real R; } ee_t;
  function automatic ee_t thevenin(input real g, input real j);
    ee_t e;
    e.V = j / g;
    e.I = 0.0;
    e.R = 1.0 / g;
    return e;
  endfunction
  function automatic real node_v(input ee_t e, input real g_rest);
    return (e.V / e.R + e.I) / (1.0 / e.R + g_rest);
  endfunction
  real g = 1.0e-3, j = 1.0e-3, acc = 0.0;
  always @(t) begin : blk
    acc = acc + node_v(thevenin(g, j), 1.0e-3);
    j = j * 1.0000001;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n2 wakes=%0d acc=%0.9e", wakes, acc);
    $finish;
  end
endmodule
