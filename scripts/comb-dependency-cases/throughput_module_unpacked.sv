`timescale 1ns/1ps
// IEEE 1800-2023 §10.3, §11.5.1 and §9.4.1: module-scope unpacked
// repeated-input control. Even inverter depth must preserve each input.
// Check after a nonzero delay so the checker has no active-region race.
module t;
  parameter N = 1024;
  parameter STEPS = 200;
  reg input_value;
  wire n [0:N];
  assign n[0] = input_value;
  for (genvar i = 0; i < N; i++) begin : g
    assign n[i+1] = ~n[i];
  end
  wire output_value;
  assign output_value = n[N];
  integer errors;
  reg expected_value;
  initial begin
    errors = 0;
    input_value = 0;
    for (int step = 0; step < STEPS; step++) begin
      input_value = ~input_value;
      expected_value = (N % 2 == 0) ? input_value : ~input_value;
      #1;
      if (output_value !== expected_value) errors++;
    end
    $display("REPORT N=%0d steps=%0d errors=%0d %s", N, STEPS, errors,
             (errors == 0) ? "PASS" : "FAIL");
    $finish;
  end
endmodule
