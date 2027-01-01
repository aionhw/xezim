// §7.4.6: assignments to a member of an element outside the declared range,
// one by a little and three by so much that the arithmetic for its place
// overflows: 1431655765 times the three bits of an element is 2**32 - 1, and
// the distance from the range to the lowest 64-bit label has 65 bits. They
// write nothing, and all four count as sharing bits with the other drivers.
module top;
  typedef struct packed {
    logic [2:0] f;
  } elem_t;
  elem_t [1:0] near, far;
  elem_t [0:1] low;
  elem_t [2:1] high;
  logic [2:0] n = 0;
  assign near[0].f = n;
  assign near[1].f = ~n;
  assign near[2].f = 3'd1;
  assign far[0].f = n + 3'd1;
  assign far[1].f = n ^ 3'd5;
  assign far[1431655765].f = 3'd1;
  assign low[0].f = n + 3'd2;
  assign low[1].f = n ^ 3'd6;
  assign low[64'sh8000_0000_0000_0000].f = 3'd1;
  assign high[1].f = n + 3'd3;
  assign high[2].f = n ^ 3'd3;
  assign high[64'sh8000_0000_0000_0000].f = 3'd1;
  initial begin
    for (int i = 0; i < 4; i++) begin
      n = 3'(i * 3);
      #1 $display("f%0d: %b %b %b %b", i, near, far, low, high);
    end
    $display("FAR_ELEMENT_DRIVERS_DONE");
  end
endmodule
