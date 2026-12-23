// Event floor (d): 1000 independent blocks, each re-armed by
// `t <= #1000 ~t` at a distinct phase, so the delayed queue always holds
// ~1000 pending updates. One wake per time unit overall.
`timescale 1ns/1ns
module e4_queue1k;
  parameter int N = 2000000;
  int unsigned wakes = 0;
  for (genvar i = 0; i < 1000; i++) begin : g
    bit t = 0;
    always @(t) begin
      wakes = wakes + 1;
      t <= #1000 ~t;
    end
    initial #(i + 1) t = 1;
  end
  initial begin
    #(N);
    $display("e4 wakes=%0d", wakes);
    $finish;
  end
endmodule
