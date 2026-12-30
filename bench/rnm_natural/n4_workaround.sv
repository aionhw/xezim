// Workaround form: the loop ends on a flag and the function returns once.
`timescale 1ns/1ns
module n4_loop_return;
  parameter int N = 1000000;
  bit t = 0;
  int unsigned wakes = 0;
  real TAB [0:15] = '{0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6};
  function automatic int seg_of(input real v);
    int k, r;
    bit found;
    r = 16;
    found = 1'b0;
    for (k = 0; k < 16 && !found; k++)
      if (v < TAB[k]) begin
        r = k;
        found = 1'b1;
      end
    return r;
  endfunction
  real v = 0.0;
  int unsigned sum = 0;
  always @(t) begin : blk
    sum = sum + seg_of(v);
    v = (v > 1.7) ? 0.0 : v + 0.013;
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("n4 wakes=%0d sum=%0d", wakes, sum);
    $finish;
  end
endmodule
