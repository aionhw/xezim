// top: c16sp
// §16.5.1: a standalone sequence sample is taken in the Preponed region.
// A live write to `a` in the Active region of the same slot as the clock
// edge does not change the sample the sequence matched on: at the t=10
// posedge `a` is driven low in the Active region, yet the preponed (high)
// sample makes `@(sa)` fire there. #1717.
module c16sp;
  logic clk = 0;
  logic a = 0;
  always #2 clk = ~clk;                 // posedges at 2,6,10,14,18,22
  sequence sa; @(posedge clk) a; endsequence
  initial begin
    repeat (3) begin
      @(sa)
      $display("T|prep|sa t=%0t clk=%b a=%b", $time, clk, a);
    end
    $display("T|done");
  end
  initial begin #4 a = 1; #6 a = 0; #2 a = 1; #12 a = 0; end
  initial begin #40 $finish; end
endmodule