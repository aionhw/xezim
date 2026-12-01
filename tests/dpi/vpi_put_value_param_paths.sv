`timescale 1ns/1ps

// Parameters reached through package, interface, generate and specify
// scopes, and members of structure parameters (§6.20, §37.28, §38.34).
package param_pkg;
  parameter int PP = 7;
  localparam logic [7:0] PL = 8'h0f;
endpackage

interface param_ifc #(parameter int W = 6);
  logic [W-1:0] d;
endinterface

module param_spec;
  specify
    specparam SP = 5;
  endspecify
endmodule

module top;
  import "DPI-C" context function int check_parameter_paths();

  typedef struct packed { logic [3:0] a; logic [3:0] b; } packed_t;
  typedef struct { int x; int y; } unpacked_t;
  parameter packed_t S = '{a: 4'h1, b: 4'h2};
  parameter unpacked_t U = '{x: 5, y: 6};

  param_ifc #(.W(8)) i0();
  param_spec s0();
  for (genvar i = 0; i < 2; i++) begin : g
    localparam int GP = i + 20;
  end

  initial begin
    #1;
    if (check_parameter_paths() != 0)
      $display("VPI_PARAMETER_FAILURE");
    #1;
    if (S !== 8'h12 || U.x != 5 || U.y != 6 || i0.W != 8 || g[0].GP != 20 ||
        g[1].GP != 21 || param_pkg::PP != 7 || param_pkg::PL !== 8'h0f)
      $fatal(1, "parameter changed in SystemVerilog");
    $display("VPI_PARAMETER_PASS");
    $finish;
  end
endmodule
