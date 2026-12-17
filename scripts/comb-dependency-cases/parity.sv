`timescale 1ns/1ps
// Minimal packed inverter chain, adapted from the preserved upstream repro.
// IEEE 1800-2023 §10.3: continuous assignments; §11.4.8: bitwise negation.
// The reference simulator confirms n[N] = 1 for even N, 0 for odd N.
module t;
  parameter N = 1024;
  wire [N:0] n;
  assign n[0] = 1'b1;
  genvar i;
  generate
    for (i = 0; i < N; i = i + 1) begin : g
      assign n[i+1] = ~n[i];
    end
  endgenerate
  reg exp;
  initial begin
    exp = (N % 2 == 0) ? 1'b1 : 1'b0;
    #5;
    $display("REPORT N=%0d got=%b expect=%b %s",
             N, n[N], exp, (n[N] === exp) ? "PASS" : "FAIL");
    $finish;
  end
endmodule
