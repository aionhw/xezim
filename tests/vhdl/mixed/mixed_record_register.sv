// A VHDL entity with record ports and registers of record type. `d` changes
// between the clock edges at 5, 15, 25 and 35 ns.
module mixed_record_register;
  timeunit 1ns; timeprecision 1ns;
  logic clk = 0;
  logic [4:0] d;
  wire [4:0] q;
  wire [7:0] qv;
  wire neg;

  record_register u (.clk(clk), .d(d), .q(q), .qv(qv), .neg(neg));

  always #5 clk = ~clk;

  initial begin
    d = 5'b10110;
    #12 $display("d=%b q=%b qv=%b neg=%b", d, q, qv, neg);
    d = 5'b0111x;
    #10 $display("d=%b q=%b qv=%b neg=%b", d, q, qv, neg);
    d = 5'bz0011;
    #10 $display("d=%b q=%b qv=%b neg=%b", d, q, qv, neg);
    #10 $display("d=%b q=%b qv=%b neg=%b", d, q, qv, neg);
    $finish;
  end
endmodule
