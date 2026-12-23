// Event floor (b): the same empty `always @(t)`, toggled by a blocking
// `#1` loop. Two wakes per time unit (the loop and the reader).
`timescale 1ns/1ns
module e2_block_loop;
  parameter int N = 2000000;
  bit t = 0;
  int unsigned wakes = 0;
  always @(t) wakes = wakes + 1;
  initial forever #1 t = ~t;
  initial begin
    #(N);
    #0;
    $display("e2 wakes=%0d t=%0d", wakes, t);
    $finish;
  end
endmodule
