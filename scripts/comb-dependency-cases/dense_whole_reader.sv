`timescale 1ns/1ps
// IEEE 1800-2023 §10.3, §11.5.1: a bus written bit by bit and read WHOLE by
// many entries. The relation is real, but the legacy constructor carried it
// with one join node (W + R edges); a precise path that has no join yet must
// not silently expand it into the W x R product.
module t;
  parameter W = 128;
  parameter R = 128;
  reg [W-1:0] src;
  wire [W-1:0] bus;
  wire [R-1:0] out;
  for (genvar i = 0; i < W; i++) begin : w
    assign bus[i] = src[i];
  end
  for (genvar j = 0; j < R; j++) begin : r
    assign out[j] = ~^bus;
  end
  integer errors;
  initial begin
    errors = 0;
    src = {W{1'b0}};
    #1;
    for (int j = 0; j < R; j++) if (out[j] !== ~^bus) errors++;
    src = {W{1'b1}};
    #1;
    for (int j = 0; j < R; j++) if (out[j] !== ~^bus) errors++;
    src = {{(W-1){1'b0}}, 1'b1};
    #1;
    for (int j = 0; j < R; j++) if (out[j] !== ~^bus) errors++;
    $display("REPORT W=%0d R=%0d errors=%0d %s", W, R, errors,
             (errors == 0) ? "PASS" : "FAIL");
    $finish;
  end
endmodule
