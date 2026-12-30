`timescale 1ns/1ps
module mixed_wake;
  logic [3:0] a = 0, b = 0;
  wire [3:0] y, q;
  direct_gate comb(.a(a), .b(b), .y(y));
  timed_gate delay_gate(.d(y), .q(q));
  initial begin
    #4 $display("init %b %b",y,q);
    a <= 4'b1x00; b <= 4'b0011;
    #1 $display("first %b %b",y,q);
    a <= 4'b0z10; b <= 4'b1100;
    #1 $display("second %b %b",y,q);
    a <= 4'b0110; b <= 4'b1100;
    #1.5 $display("queued %b %b",y,q);
    #1 $display("next %b %b",y,q);
    #1 $display("idle %b %b",y,q);
    $finish;
  end
endmodule
