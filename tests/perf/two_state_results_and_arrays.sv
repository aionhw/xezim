// §6.11.1, §7.2.1, §13.4.1: 2-state results and array elements of compiled
// code hold no x or z. r1 to r3 return a 2-state packed array or struct,
// assigned to the result variable or returned; a1 and a2 store x and z bits
// into a function's array of `bit` elements, at a constant and a run-time
// index; the always_comb block does the same with a block-local array. Each
// line holds the compiled values (a continuous assignment and a clocked
// block, or the block's output) and, after `|`, the interpreter's (the
// initial block's call, or the same statements in the initial block).
module top;
  typedef logic [3:0][7:0] w_t;
  typedef w_t [1:0] st_t;
  typedef bit [1:0][3:0][7:0] bt_t;
  typedef struct packed { bit [7:0] a; bit [7:0] b; } bs_t;
  function automatic bt_t r1(input st_t x);
    r1 = x;
  endfunction
  function automatic bt_t r2(input st_t x);
    return x;
  endfunction
  function automatic bs_t r3(input logic [15:0] x);
    return x;
  endfunction
  function automatic logic [31:0] a1(input logic [31:0] x);
    bit [7:0] ba [4];
    ba[0] = x[7:0]; ba[1] = x[15:8]; ba[2] = x[23:16]; ba[3] = x[31:24];
    return {ba[0], ba[1], ba[2], ba[3]};
  endfunction
  function automatic logic [31:0] a2(input logic [31:0] x, input int i);
    bit [7:0] ba [4];
    ba[0] = 0; ba[1] = 0; ba[2] = 0; ba[3] = 0;
    ba[i] = x[7:0];
    ba[(i + 1) % 4] = x[15:8];
    return {ba[0], ba[1], ba[2], ba[3]};
  endfunction
  logic clk = 0;
  st_t s;
  int i;
  st_t c1, q1, c2, q2;
  logic [15:0] c3, q3;
  logic [31:0] c4, q4, c5, q5, cb;
  assign c1 = r1(s);
  assign c2 = r2(s);
  assign c3 = r3(s[0][1:0]);
  assign c4 = a1(s[1]);
  assign c5 = a2(s[1], i);
  always @(posedge clk) begin
    q1 <= r1(s); q2 <= r2(s); q3 <= r3(s[0][1:0]); q4 <= a1(s[1]); q5 <= a2(s[1], i);
  end
  always_comb begin
    automatic bit [7:0] bb [4];
    bb[0] = s[0][0]; bb[1] = s[0][1]; bb[2] = s[1][2]; bb[3] = s[1][3];
    cb = {bb[3], bb[2], bb[1], bb[0]};
  end
  initial begin
    for (int k = 0; k < 4; k++) begin
      bit [7:0] ib [4];
      s = {2{32'h12x4_5z78 ^ (k * 32'h01010101)}};
      s[k % 2][2] = 8'bx1z0_1100;
      i = k;
      #1 clk = 1;
      #1 clk = 0;
      #1;
      ib[0] = s[0][0]; ib[1] = s[0][1]; ib[2] = s[1][2]; ib[3] = s[1][3];
      $display("T|r1 %0d %b %b | %b", k, c1, q1, r1(s));
      $display("T|r2 %0d %b %b | %b", k, c2, q2, r2(s));
      $display("T|r3 %0d %b %b | %b", k, c3, q3, r3(s[0][1:0]));
      $display("T|a1 %0d %b %b | %b", k, c4, q4, a1(s[1]));
      $display("T|a2 %0d %b %b | %b", k, c5, q5, a2(s[1], i));
      $display("T|ab %0d %b | %b", k, cb, {ib[3], ib[2], ib[1], ib[0]});
    end
    $finish;
  end
endmodule
