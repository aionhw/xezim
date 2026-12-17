`timescale 1ns/1ps
// Equivalent unpacked chain; see parity.sv for the semantic oracle.
module t;
  parameter N = 1024;
  wire n [0:N];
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
