// §11.5.1, §6.3.1, §11.6.1, §6.11.1: stores into the packed locals of
// compiled functions, each called from a continuous assignment and a
// clocked block, beside the interpreter's value (`i`, the initial block's
// call). z1 and z2 store one element beside a z bit, z2 beside a store
// through two selects; every other bit keeps its value, z included. g1 and
// g2 store a signed value narrower than the element; it fills that
// element only. d1 to d5 copy through a 2-state packed array or struct (a
// local, one written out of range, a formal, an initializer); no x or z
// stays. An x index writes nothing.
module top;
  typedef logic [3:0][7:0] w_t;
  typedef w_t [3:0] st_t;
  typedef bit [3:0][3:0][7:0] bt_t;
  typedef struct packed { bit [7:0] a; bit [23:0] b; } bs_t;
  function automatic st_t z1(input st_t s, input logic [1:0] i);
    st_t t; t = s; t[3 - i] = s[i]; return t;
  endfunction
  function automatic st_t z2(input st_t s, input logic [1:0] i);
    st_t t; t = s; t[i][i] = 8'h5z; t[i][~i] = s[i][~i]; t[3 - i] = s[i]; return t;
  endfunction
  function automatic st_t g1(input st_t s, input logic signed [7:0] x);
    st_t t; t = s; t[2] = x; t[0] = x + 8'sd1; return t;
  endfunction
  function automatic st_t g2(input st_t s, input logic [1:0] i, input logic signed [7:0] x);
    st_t t; t = s; t[i][0] = 8'h11; t[2] = x; return t;
  endfunction
  function automatic st_t d1(input st_t s);
    st_t t; bt_t b; t = s; b = t; t = b; return t;
  endfunction
  function automatic st_t d2(input st_t s, input logic [1:0] i, input int n);
    st_t t; bt_t b; t = s; b = t; b[i][1] = 8'h22; b[n] = 32'h5; t = b; return t;
  endfunction
  function automatic st_t d3(input bt_t b);
    return b;
  endfunction
  function automatic st_t d4(input st_t s);
    bt_t b = s; return b;
  endfunction
  function automatic st_t d5(input st_t s, input logic [1:0] i);
    st_t t; bs_t p; t = s; p = t[i]; t[0] = p; return t;
  endfunction
  logic clk = 0;
  st_t s;
  logic [1:0] i;
  logic signed [7:0] x;
  int n;
  st_t az1, rz1, az2, rz2, ag1, rg1, ag2, rg2, ad1, rd1, ad2, rd2, ad3, rd3, ad4, rd4, ad5, rd5;
  assign az1 = z1(s, i);
  assign az2 = z2(s, i);
  assign ag1 = g1(s, x);
  assign ag2 = g2(s, i, x);
  assign ad1 = d1(s);
  assign ad2 = d2(s, i, n);
  assign ad3 = d3(s);
  assign ad4 = d4(s);
  assign ad5 = d5(s, i);
  always @(posedge clk) begin
    rz1 <= z1(s, i); rz2 <= z2(s, i); rg1 <= g1(s, x); rg2 <= g2(s, i, x);
    rd1 <= d1(s); rd2 <= d2(s, i, n); rd3 <= d3(s); rd4 <= d4(s); rd5 <= d5(s, i);
  end
  initial begin
    for (int k = 0; k < 8; k++) begin
      s = {4{32'(k * 32'h9e3779b1)}};
      s[k % 4][1][5:2] = 4'bzx1z;
      s[(k + 2) % 4][3] = 8'bz0x1_0z10;
      i = 2'(k);
      x = 8'(k * 37 - 120);
      n = k - 2;
      if (k == 5 || k == 6) i[1] = 1'bx;
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("T|z1 %0d %b %b | %b", k, az1, rz1, z1(s, i));
      $display("T|z2 %0d %b %b | %b", k, az2, rz2, z2(s, i));
      $display("T|g1 %0d %b %b | %b", k, ag1, rg1, g1(s, x));
      $display("T|g2 %0d %b %b | %b", k, ag2, rg2, g2(s, i, x));
      $display("T|d1 %0d %b %b | %b", k, ad1, rd1, d1(s));
      $display("T|d2 %0d %b %b | %b", k, ad2, rd2, d2(s, i, n));
      $display("T|d3 %0d %b %b | %b", k, ad3, rd3, d3(s));
      $display("T|d4 %0d %b %b | %b", k, ad4, rd4, d4(s));
      $display("T|d5 %0d %b %b | %b", k, ad5, rd5, d5(s, i));
    end
    $finish;
  end
endmodule
