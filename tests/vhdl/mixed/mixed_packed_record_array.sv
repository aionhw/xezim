// Reads packed_rec's internal record array (mixed_packed_record_array.vhd)
// by a hierarchical name after each clock.
module mixed_packed_record_array;
  logic clk = 0;
  logic [3:0] a = 4'b0010;
  wire y;

  packed_rec dut (.clk(clk), .a(a), .y(y));

  always #5 clk = ~clk;

  initial begin
    @(posedge clk);
    #1;
    $display("m=%b y=%b", dut.m, y);
    a = 4'b1001;
    @(posedge clk);
    #1;
    $display("m=%b y=%b", dut.m, y);
    a = 4'b01zx;
    @(posedge clk);
    #1;
    $display("m=%b y=%b", dut.m, y);
    $finish;
  end
endmodule
