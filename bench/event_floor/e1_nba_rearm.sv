// Event floor (a): one empty `always @(t)` re-armed by a delayed NBA.
// Each wake schedules `t <= #1 ~t`; one wake per time unit.
`timescale 1ns/1ns
module e1_nba_rearm;
  parameter int N = 2000000;
  bit t = 0;
  int unsigned wakes = 0;
  always @(t) begin
    wakes = wakes + 1;
    t <= #1 ~t;
  end
  initial #1 t = 1;
  initial begin
    #(N);
    $display("e1 wakes=%0d t=%0d", wakes, t);
    $finish;
  end
endmodule
