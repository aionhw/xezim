`timescale 1ns/1ps

// Parameter overrides and local constants (§6.20.2–§6.20.4).
module param_child #(parameter int IP = 12, parameter real PR = 1.25);
endmodule

module param_shadow;
  int IP = 0;
endmodule

module top;
  import "DPI-C" context function int check_parameter_puts();

  parameter real PR = 3.25;
  localparam real LR = -1.5;
  parameter shortreal PS = 2.5;
  localparam shortreal LS = -2.5;
  parameter int IP = 19;
  localparam int LI = -11;
  parameter logic [7:0] IL = 8'ha5;
  localparam logic [7:0] LL = 8'h3c;
  parameter string PT = "parameter";
  localparam string LT = "localparam";
  parameter int AP [0:1] = '{31, 32};
  parameter int GRID [0:1][0:1] = '{'{41, 42}, '{43, 44}};

  real rv = 0.0;
  shortreal sr = 0.0;
  int iv = 0;
  logic [7:0] bits = 8'h01;
  int words [0:1] = '{1, 2};

  param_child #(.IP(44), .PR(8.5)) u();
  param_shadow v();
  if (1) begin : g
    real PR = 0.0;
  end

  initial begin
    #1;
    // §35.5 context call into VPI. Sample after any attempted delayed put.
    if (check_parameter_puts() != 0)
      $display("VPI_PARAMETER_FAILURE");
    #2;
    if (PR != 3.25 || LR != -1.5 || PS != 2.5 || LS != -2.5 ||
        IP != 19 || LI != -11 || IL !== 8'ha5 || LL !== 8'h3c ||
        PT != "parameter" || LT != "localparam" || AP[0] != 31 || AP[1] != 32 ||
        GRID[0][0] != 41 || GRID[0][1] != 42 || u.IP != 44 || u.PR != 8.5)
      $fatal(1, "parameter changed in SystemVerilog");
    if (rv != 9.5 || sr != 9.5 || iv != 90 || bits !== 8'h5a ||
        words[0] != 90 || words[1] != 2 || g.PR != 9.5 || v.IP != 90)
      $fatal(1, "writable control did not change in SystemVerilog");
    $display("VPI_PARAMETER_PASS");
    $finish;
  end
endmodule
