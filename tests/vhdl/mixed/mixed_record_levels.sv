// Two instances of a module that holds the VHDL design, with different
// inputs that change between the clock edges at 5, 15, 25, ... ns.
module holder(input logic clk, input logic [4:0] d, output wire [4:0] long, short, output wire long_odd, short_odd);
  record_levels u (.clk(clk), .d(d), .long(long), .short(short), .long_odd(long_odd), .short_odd(short_odd));
endmodule

module mixed_record_levels;
  timeunit 1ns; timeprecision 1ns;
  logic clk = 0;
  logic [4:0] d, e;
  wire [4:0] dl, ds, el, es;
  wire dlo, dso, elo, eso;

  holder x (.clk(clk), .d(d), .long(dl), .short(ds), .long_odd(dlo), .short_odd(dso));
  holder y (.clk(clk), .d(e), .long(el), .short(es), .long_odd(elo), .short_odd(eso));

  always #5 clk = ~clk;

  initial begin
    for (int i = 1; i <= 8; i++) begin
      d = 5'(3 * i);
      e = i == 3 ? 5'b1xz0x : 5'(31 - i);
      #10 $display("%0d: long %b %b short %b %b | %b %b %b %b", i, dl, dlo, ds, dso, el, elo, es, eso);
    end
    $finish;
  end
endmodule
