// IEEE 1800-2023 12.4: an `if` whose condition is x takes the else arm. With
// r = x, `!r` is x, so a clocked `if (!r)` must not run its then-arm. The
// peephole pass fuses `!r` and the branch into one jump; the two-state edge
// path's x-aware executor fell through into the then-arm on x.
module ifx;
  reg clk = 0;
  reg r, en;
  reg [1:0] a, b;
  reg [3:0] p;
  always @(posedge clk) if (!r) a <= 2'b00; else a <= 2'b11;
  always @(posedge clk) if (!(r)) b <= 2'b01; else b <= 2'b10;
  always @(posedge clk) begin
    if (!r) p[3:2] <= 2'b00;
    else if (en) p <= 4'd5;
  end
  initial begin
    #1 clk = 1;
    #1 $display("T|12.4x|a=%b b=%b p=%b", a, b, p);
    r = 0;
    #1 clk = 0;
    #1 clk = 1;
    #1 $display("T|12.4x|a=%b b=%b p=%b", a, b, p);
    $finish;
  end
endmodule
