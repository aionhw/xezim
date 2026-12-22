`timescale 1ns/1ps
// IEEE 1800-2023 §10.3, §11.5.1: an even inverter chain preserves
// known inputs and propagates X for X/Z. Check after settling, without races.
module t;
  parameter N = 1024;
  parameter REVERSE = 0;
  parameter ASCENDING = 0;
  parameter BACKWARD = 0;
  reg input_value;
  wire [(ASCENDING ? 0 : N):(ASCENDING ? N : 0)] n;
  assign n[BACKWARD ? N : 0] = input_value;
  for (genvar j = 0; j < N; j++) begin : g
    localparam I = REVERSE ? N-1-j : j;
    assign n[BACKWARD ? N-I-1 : I+1] = ~n[BACKWARD ? N-I : I];
  end
  task check(input reg expected_value);
    #1;
    $display("REPORT got=%b expect=%b %s", n[BACKWARD ? 0 : N], expected_value,
             (n[BACKWARD ? 0 : N] === expected_value) ? "PASS" : "FAIL");
  endtask
  initial begin
    input_value = 0; check(0);
    input_value = 1; check(1);
    input_value = 0; check(0);
    input_value = 1'bx; check(1'bx);
    input_value = 1'bz; check(1'bx);
    input_value = 1; check(1);
    $finish;
  end
endmodule
