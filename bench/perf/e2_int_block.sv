// e2_int_block: an integer behavioural block of about 200 operations
// (add, multiply, shift, logic, compare, branch) per wake on six 32-bit
// state variables, re-armed by a delayed NBA as in e1_empty_wake.
`timescale 1ns/1ns
module top;
`ifndef N
  `define N 500000
`endif
  int t = 0;
  int a = 1, b = 2, c = 3, d = 4, e = 5, f = 6;
  always @(t) begin
    a = a ^ t;
    a = (a + b) ^ (d << 1);
    b = b * 40 + (a >> 4) - e;
    c = (c ^ f) + (a & 32'h3dde);
    d = (d << 1) | (e >>> 10) ^ a;
    if (d[13]) e = e + b - 151; else e = e - (b ^ 151);
    f = (c > d) ? f + c : f ^ (d + 188);
    a = a + ((b * d) >> 6) + 225;
    b = ~b + (a | e) - (a & e);
    c = (c + f) ^ (a << 12);
    d = d * 85 + (e >> 2) - a;
    e = (e ^ d) + (b & 32'h3556);
    f = (f << 1) | (c >>> 8) ^ d;
    if (b[11]) a = a + d - 196; else a = a - (d ^ 196);
    b = (a > e) ? b + a : b ^ (e + 233);
    c = c + ((f * a) >> 4) + 19;
    d = ~d + (e | a) - (e & a);
    e = (e + d) ^ (b << 10);
    f = f * 130 + (c >> 13) - d;
    a = (a ^ b) + (d & 32'h2cce);
    b = (b << 1) | (a >>> 6) ^ e;
    if (f[9]) c = c + a - 241; else c = c - (a ^ 241);
    d = (e > a) ? d + e : d ^ (a + 27);
    e = e + ((d * b) >> 2) + 64;
    f = ~f + (c | d) - (c & d);
    a = (a + b) ^ (d << 8);
    b = b * 175 + (a >> 11) - e;
    c = (c ^ f) + (a & 32'h2446);
    d = (d << 1) | (e >>> 4) ^ a;
    if (d[7]) e = e + b - 35; else e = e - (b ^ 35);
    f = (c > d) ? f + c : f ^ (d + 72);
    a = a + ((b * d) >> 13) + 109;
    b = ~b + (a | e) - (a & e);
    c = (c + f) ^ (a << 6);
    d = d * 220 + (e >> 9) - a;
    e = (e ^ d) + (b & 32'h1bbe);
    f = (f << 1) | (c >>> 2) ^ d;
    if (b[5]) a = a + d - 80; else a = a - (d ^ 80);
    b = (a > e) ? b + a : b ^ (e + 117);
    c = c + ((f * a) >> 11) + 154;
    d = ~d + (e | a) - (e & a);
    t <= #1 t + 1;
  end
  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    t = 1;
    #(`N);
    $display("CHECKSUM e2_int_block events=%0d sum=%0d a=%0d b=%0d c=%0d d=%0d e=%0d f=%0d",
             t, a ^ b ^ c ^ d ^ e ^ f, a, b, c, d, e, f);
    $finish;
  end
endmodule
