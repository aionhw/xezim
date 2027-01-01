// A generate block's `default disable iff` that stands after the block's
// assertion guards it in place of the module's (§16.15), from the first tick
// and through every change of either signal.
module top;
  logic clk = 0, ra = 0, rb = 0, a = 1;
  default disable iff (ra);
  a_top: assert property (@(posedge clk) a)
    $display("a_top %0t pass", $time); else $display("a_top %0t fail", $time);
  if (1) begin : g
    a_early: assert property (@(posedge clk) a)
      $display("a_early %0t pass", $time); else $display("a_early %0t fail", $time);
    default disable iff (rb);
    a_late: assert property (@(posedge clk) a)
      $display("a_late %0t pass", $time); else $display("a_late %0t fail", $time);
  end
  always #5 clk = ~clk;
  initial begin
    #12 ra = 1;
    #10 ra = 0; rb = 1;
    #10 rb = 0;
    #10 ra = 1;
    #10 $finish;
  end
endmodule
