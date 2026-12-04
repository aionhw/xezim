// A constant of the module that has the name of a parameter of the class
// (IEEE 1800-2023 8.25, 6.20.2): in the argument of a specialization it is the
// module's constant, because the argument is written outside the class. With
// W = 4, box#(W)::item_t is 8 bits wide, not the 12 of the class's default.
// Prints PASS or FAIL.
module top;
  localparam int W = 4;
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
  box#(W)::item_t v;
  initial begin
    if ($bits(v) == 8) $display("PASS v is 8 bits");
    else $display("FAIL v is %0d bits, expected 8", $bits(v));
    $finish;
  end
endmodule
