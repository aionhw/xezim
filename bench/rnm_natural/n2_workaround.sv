// Workaround form: the same arithmetic through a function on plain real inputs.
`timescale 1ns/1ns
module n2_struct_args;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  function automatic real node_v3(input real v, input real i, input real r, input real g_rest);
    return (v / r + i) / (1.0 / r + g_rest);
  endfunction
  real g = 1.0e-3, j = 1.0e-3, acc = 0.0;
  always @(t) begin : blk
    acc = acc + node_v3(j / g, 0.0, 1.0 / g, 1.0e-3);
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
