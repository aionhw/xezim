`timescale 1ns/1ps
// IEEE 1800-2023 §10.3 / §11.5.1. Different bits of each SID have
// independent producers; whole-SID single-writer ordering sees a false cycle.
module t;
  reg [1:0] a,b;
  assign a[1]=b[0];
  assign b[1]=a[0];
  initial begin
    a[0]=0; b[0]=1; #1;
    $display("REPORT got=%b%b expect=10 %s",a[1],b[1],({a[1],b[1]} === 2'b10) ? "PASS" : "FAIL");
    a[0]=1; b[0]=0; #1;
    $display("REPORT got=%b%b expect=01 %s",a[1],b[1],({a[1],b[1]} === 2'b01) ? "PASS" : "FAIL");
    $finish;
  end
endmodule
