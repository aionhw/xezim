// §11.4.7, §11.6.1: constant left operands of `&&` and `||`. The operators in
// a comparison work at the width of its wider side, so `N + 4'd1` is 16 next to
// `5'd16`. A side is sign-extended only if both sides are signed (§11.8.1).
module operands #(
    parameter logic [3:0] N = 4'd15,
    parameter logic signed [3:0] S = -4'sd1
) (
    input logic en,
    input logic [7:0] x,
    output logic [4:0] wide,
    output logic [6:0] mixed,
    output logic [3:0] leaves,
    output logic [1:0] nested,
    output logic branch
);
  assign wide[0] = (N + 4'd1 == 5'd16) && en;
  assign wide[1] = (~4'd0 == 8'hff) && x[0];
  assign wide[2] = (N + 4'd1 != 5'd16) || !en;
  assign wide[3] = ((N << 1) > 5'd20) && en;
  assign wide[4] = (4'd3 - 4'd5 > 8'd100) && en;

  // Operators on signed operands, on one signed and one unsigned operand, and
  // a negated unsigned one.
  assign mixed[0] = (S - 4'sd7 == -8'sd8) && en;
  assign mixed[1] = (S + 4'sd1 < 6'sd1) && en;
  assign mixed[2] = (S + 4'd1 == 5'd16) && en;
  assign mixed[3] = (~S >= 8'd200) || x[1];
  assign mixed[4] = (-N == 8'hf1) && en;
  assign mixed[5] = (-S > 5'sd0) && en;
  assign mixed[6] = ((S >>> 1) != 8'sd2) && x[0];

  // Comparisons without operators: both sides signed, and one side unsigned.
  assign leaves[0] = (S < 8'sd0) && en;
  assign leaves[1] = (S < 8'd1) && en;
  assign leaves[2] = (S == 8'hff) || x[0];
  assign leaves[3] = (N >= 2'd3) || x[1];

  assign nested[0] = (!(N + 4'd1 == 5'd16) || S < 8'sd0) && en;
  assign nested[1] = !(N == 8'd15 && ~4'd0 == 8'hff) || x[1];

  always_comb if ((N + 4'd1 == 5'd16) && en) branch = 1; else branch = 0;
endmodule

module top;
  localparam logic [3:0] N = 4'd15;
  localparam logic signed [3:0] S = -4'sd1;
  logic en;
  logic [7:0] x;
  logic [4:0] wide;
  logic [2:0] mixed;
  logic branch;
  assign wide[0] = (N + 4'd1 == 5'd16) && en;
  assign wide[1] = (~4'd0 == 8'hff) && x[0];
  assign wide[2] = (N + 4'd1 != 5'd16) || !en;
  assign wide[3] = ((N << 1) > 5'd20) && en;
  assign wide[4] = (4'd3 - 4'd5 > 8'd100) && en;
  assign mixed[0] = (S - 4'sd7 == -8'sd8) && en;
  assign mixed[1] = (S + 4'd1 == 5'd16) && en;
  assign mixed[2] = (S < 8'd1) || x[1];
  always_comb if ((N + 4'd1 == 5'd16) && en) branch = 1; else branch = 0;

  logic [18:0] same, other;
  operands u_same (
      .en,
      .x,
      .wide(same[4:0]),
      .mixed(same[11:5]),
      .leaves(same[15:12]),
      .nested(same[17:16]),
      .branch(same[18])
  );
  operands #(
      .N(4'd9),
      .S(4'sd5)
  ) u_other (
      .en,
      .x,
      .wide(other[4:0]),
      .mixed(other[11:5]),
      .leaves(other[15:12]),
      .nested(other[17:16]),
      .branch(other[18])
  );

  initial begin
    for (int n = 0; n < 4; n++) begin
      en = n[0];
      x = 8'(n * 5 + 1);
      #1;
      $display("c%0d: %b %b %b | %b | %b", n, wide, mixed, branch, same, other);
    end
    $display("CONST_LEFT_OPERANDS_DONE");
    $finish;
  end
endmodule
