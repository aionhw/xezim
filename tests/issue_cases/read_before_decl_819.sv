// Reads of module data bind declarations that appear later in the module.
module t;
  logic y1, y2;

  assign y1 = w1;
  logic w1 = 1'b1;

  always_comb y2 = w2;
  logic w2 = 1'b1;

  initial begin
    #1;
    $display("T|read before declaration accepted, y1 = %b y2 = %b", y1, y2);
    $finish;
  end
endmodule
