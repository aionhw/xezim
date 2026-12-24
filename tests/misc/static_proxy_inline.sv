module top;
  class C; static logic [7:0] data [2]; endclass
  logic [7:0] y;
  always_comb y = C::data[1] + 1;
  initial begin
    #1 C::data[1] = 8'h34;
    #1 $display("%h", y);
    $finish;
  end
endmodule
