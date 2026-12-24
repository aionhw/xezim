// §7.4.1, §11.5.1: element selects and part-selects of a packed local read
// beside a store through several selects into it, in the same function:
// the part-select picks whole elements of its dimension, not bits.
module top;
  typedef logic [0:0][0:0][0:0][7:0] t3_t;
  typedef logic [1:0][3:0][3:0] u3_t;
  function automatic logic [7:0] rb1(logic [7:0] w, int j, logic [31:0] v);
    t3_t t;
    t = w;
    t[j % 1][j % 1][0 +: 1] ^= v;
    return t;
  endfunction
  function automatic logic [15:0] rb2(logic [31:0] w, int x, int i, logic [3:0] v);
    u3_t t;
    t = w;
    t[x % 2][i % 4] = v;
    return {t[x % 2][(i % 3) +: 2], t[1][3:2]};
  endfunction
  function automatic logic [31:0] rb3(logic [31:0] w, int x, int i, logic [7:0] v);
    u3_t t;
    t = w;
    t[x % 2][3:2] ^= v;
    t[x % 2][i % 4][3:1] += v[2:0];
    return {t[x % 2][(i % 3) +: 2], t[1 - x % 2][1:0]};
  endfunction
  // A run-time part-select base in the store is left to the interpreter.
  function automatic logic [31:0] rb4(logic [31:0] w, int x, int i);
    u3_t t;
    t = w;
    t[1 - x % 2][(i % 2) +: 2] = {t[x % 2][1], t[x % 2][0]};
    return t;
  endfunction
  logic clk = 0;
  logic [31:0] w, v;
  int x, i;
  logic [7:0] a1, b1, f1;
  logic [15:0] a2, b2, f2;
  logic [31:0] a3, b3, f3, a4;
  assign a4 = rb4(w, x, i);
  assign a1 = rb1(w[7:0], i, v);
  assign a2 = rb2(w, x, i, v[3:0]);
  assign a3 = rb3(w, x, i, v[7:0]);
  always_comb begin
    b1 = rb1(w[15:8], x, ~v);
    b2 = rb2(~w, i, x, v[7:4]);
    b3 = rb3(w ^ v, i, x, v[15:8]);
  end
  always @(posedge clk) begin
    f1 <= rb1(w[31:24], i + 1, v);
    f2 <= rb2(w, x + 1, i, ~v[3:0]);
    f3 <= rb3(~w, x, i + 1, v[23:16]);
  end
  initial begin
    for (int k = 0; k < 8; k++) begin
      w = 32'h9e3779b9 * (k + 1); v = 32'h7f4a7c15 * (k + 3);
      x = k * 5 + 1; i = k * 3 + 2;
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %h %h %h %h %h %h %h %h %h %h", k, a1, b1, f1, a2, b2, f2, a3, b3, f3, a4);
    end
    $finish;
  end
endmodule
