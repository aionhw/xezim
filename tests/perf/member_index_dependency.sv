// §23.9, §9.2.2.2.1, §10.3.2: an index that is a member of a variable, where
// the top module has a parameter of the member's name. The member follows the
// input a delta later than the array does, so each reader must run again for
// it. An index that is a package's parameter stays constant (§11.5.3): its
// reader runs for the element that it names, and for no other.
package pk;
  parameter LO = 2;
endpackage

module reader (input logic [1:0] n, input logic [15:0] v, output logic [23:0] y);
  struct packed { logic a; logic [1:0] LO; } pm;
  struct { logic a; logic [1:0] LO; } um;
  logic [3:0] un [4];
  assign un = '{v[3:0], v[7:4], v[11:8], v[15:12]};
  assign pm = {1'b1, n};
  assign um.LO = n;
  assign um.a = 1'b1;
  assign y[3:0] = un[pm.LO];
  assign y[7:4] = un[um.LO];
  always_comb y[11:8] = un[pm.LO];
  always_comb y[15:12] = un[pm.LO - 2'd1];
  assign y[19:16] = {4{v[um.LO]}};
  assign y[23:20] = un[pk::LO];
  // Measure the constant read independently of sibling writes to y.
  always_comb $display("T read %h", un[pk::LO]);
endmodule

module top;
  parameter LO = 0;
  struct packed { logic a; logic [1:0] LO; } pm;
  logic [3:0] un [4];
  logic [1:0] n = 0;
  logic [15:0] v = 16'h4321;
  logic [3:0] z;
  logic [23:0] y;
  reader u_reader (.*);
  assign un = '{v[3:0], v[7:4], v[11:8], v[15:12]};
  assign pm = {1'b1, n};
  assign z = un[pm.LO];
  initial begin
    for (int i = 1; i < 9; i++) begin
      #1 n = 2'(i * 3);
      v = {v[15:12] + 4'd1, v[11:8] + 4'(i == 4), v[7:4] + 4'd3, v[3:0] + 4'd5};
      #1 $display("T %0d %h %h %h", n, v, y, z);
    end
    $display("T %0d", LO + pk::LO);
    $finish;
  end
endmodule
