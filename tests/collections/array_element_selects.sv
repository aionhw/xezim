// §7.4.1, §7.4.5, §11.6.1: elements of local, formal and module arrays, and
// selects into them, in expressions whose width changes the result.
module top;
  typedef logic [8:0] v_t;
  typedef v_t [1:0] vv_t;
  typedef logic [0:8] r_t;
  typedef struct packed { logic [4:0] h; logic [3:0] l; } ps_t;
  logic clk = 0; logic [8:0] a = 9'h1f3, b = 9'h0f9; logic [1:0] k = 1;
  logic [3:0][3:0] q = 16'h1234; // hidden by the functions' own q
  logic [1:0][8:0] mp [2]; logic [0:8] mr [2]; r_t dr [];
  logic [31:0] o [42];
  function automatic logic f0(input logic [8:0] a); r_t q [2]; q[0] = a; q[1] = 0; return q[0][0]; endfunction
  function automatic logic [2:0] f1(input logic [8:0] a); logic [0:8] q [2]; q[0] = a; q[1] = 0; return q[0][1:3]; endfunction
  function automatic logic f2(input logic [8:0] a); logic [9:1] q [2]; q[0] = a; q[1] = 0; return q[0][9]; endfunction
  function automatic logic [2:0] f3(input logic [8:0] a); logic [9:1] q [2]; q[0] = a; q[1] = 0; return q[0][3:1]; endfunction
  function automatic logic [8:0] f4(input logic [8:0] a, b); vv_t q [2]; q[0] = {a, b}; q[1] = {b, a}; return q[1][0]; endfunction
  function automatic logic [8:0] f5(input logic [8:0] a, b); logic [0:1][8:0] q [2]; q[0] = {a, b}; q[1] = {b, a}; return q[0][0]; endfunction
  function automatic logic [8:0] f6(input logic [8:0] a, b); logic [2:1][8:0] q [2]; q[0] = {a, b}; q[1] = {b, a}; return q[0][2]; endfunction
  function automatic logic [17:0] f7(input logic [8:0] a, b); logic [3:0][8:0] q [2]; q[0] = {a, b, 18'h3}; q[1] = 0; return q[0][3:2]; endfunction
  function automatic logic [17:0] f8(input logic [8:0] a, b, input logic [1:0] k); logic [3:0][8:0] q [2]; q[0] = {a, b, a, 9'h3}; q[1] = 0; return q[0][k +: 2]; endfunction
  function automatic logic [8:0] f9(input logic [8:0] a, b); logic [1:0][8:0] q [2]; q[0] = 0; q[1] = 0; q[0][1] = a; q[1][0] = b; return q[0] >> 9 ^ q[1]; endfunction
  function automatic logic [8:0] g0(input logic [8:0] a, b); logic [3:0][8:0] q [2]; q[0] = 0; q[1] = 0; q[0][2:1] = {a, b}; return q[0] >> 18; endfunction
  function automatic logic [8:0] g1(input logic [8:0] a, b); logic [1:0][8:0] q [2]; q[0] = 0; q[1] = 0; q[0][1][3:0] = a; return q[0] >> 9; endfunction
  function automatic logic [8:0] g2(input logic [8:0] a, b); logic [1:0][8:0] q [2]; int s; s = 0; q[0] = {a, b}; q[1] = {b, a}; foreach (q[i]) for (int j = 0; j < 2; j++) s += q[i][j]; return s; endfunction
  function automatic logic [8:0] g3(input logic [1:0][8:0] q [2]); return q[0][1] ^ (q[1][0] >> 1); endfunction
  function automatic logic [8:0] g4(input logic [8:0] a, b); ps_t [1:0] q [2]; q[0] = {a, b}; q[1] = {b, a}; return q[0][1] ^ q[1][0].h; endfunction
  function automatic logic [8:0] g5(input logic [8:0] a, b); logic [1:0][2:0][2:0] q [2]; q[0] = {a, b}; q[1] = {b, a}; return {q[0][1][2], q[1][0][1], q[0][0][k]}; endfunction
  function automatic logic g6(input logic [8:0] a, b); logic [1:0][8:0] q [2]; q[0] = {a, b}; q[1] = {b, a}; return ^q[0][1] ^ (&q[1][0]) ^ (q[0][1] == a); endfunction
  function automatic logic [8:0] g7(input logic [8:0] a, b); logic [1:0][8:0] q [2]; q[0] = {a, b}; q[1] = q[0]; return ~q[1][1]; endfunction
  function automatic logic [3:0] g9(input logic [0:8] q [2]); return {q[0][0], q[1][1:3]}; endfunction
  function automatic logic [3:0] h0(input logic [8:0] a, b); logic [8:0] q [2]; q[0] = a; q[1] = b; case (q[0] ^ q[1]) 9'h10a: return 5; 9'h00a: return 6; default: return 7; endcase endfunction
  function automatic logic [8:0] h1(input logic [8:0] a, b, input logic [1:0] k); logic [8:0] q [4]; q = '{a, b, a ^ b, 9'h55}; return q[k] - q[(k + 1) % 4] >> 2; endfunction
  function automatic logic [8:0] h2(input logic [8:0] a, b); logic [8:0] q [2]; q[0] = a; q[1] = b; return (q[0] > 9'h100 ? q[0] : q[1]) >> 4; endfunction
  function automatic logic [8:0] h3(input logic [8:0] a, b); logic [3:0][8:0] q [2]; q[0] = {a, b, a, b}; q[1] = 0; return q[0][3:2] >> 12; endfunction
  function automatic logic [1:0] n1(input logic [8:0] a, b); logic [8:0] q [2]; q[0] = a; q[1] = b; return (q[0] + q[1]) >> 7; endfunction
  function automatic logic [1:0] n2(input logic [8:0] a, b, input logic [1:0] k); logic [8:0] q [4]; for (int i = 0; i < 4; i++) q[i] = 0; q[1] = a; q[2] = b; return (q[k] + q[k + 1]) >> 7; endfunction
  function automatic logic n4(input logic [8:0] a, b); logic [8:0] q [2]; logic r; q[0] = a; q[1] = b; r = q[0] / q[1]; return r; endfunction
  function automatic logic n5(input logic [8:0] a, b); logic [8:0] q [2]; logic r; q[0] = a; q[1] = b; r = (q[0] ^ q[1]) >> 3; return r; endfunction
  function automatic logic [3:0] n6(input logic [8:0] a, b); logic [8:0] q [2]; logic [3:0] r; q[0] = a; q[1] = b; r = q[0] % q[1]; return r; endfunction
  function automatic logic [3:0] n7(input logic [8:0] a); r_t q [$]; q.push_back(a); return q[0][0:3]; endfunction
  function automatic logic [3:0] n8(input r_t q []); return {q[1][0], q[0][1:3]}; endfunction
  function automatic logic [8:0] n9(input r_t q [2], input int i); q[0][i +: 3] = 0; q[0][7:8] = 1; q[1][0] = 1; return q[0] ^ q[1]; endfunction
  logic [1:0] w1, w2; logic [8:0] w3, w4;
  assign w1 = (mp[0][1] + mp[1][1]) >> 7;
  always_comb w2 = (mp[k-1][1] + mp[k][k]) >> 7;
  assign w3 = {mp[0][1] >> 3, mp[1][0][2:0]};
  always_comb w4 = mp[0][1:0] >> 12;
  always @(posedge clk) begin
    o[0] <= f0(a); o[1] <= f1(a); o[2] <= f2(a); o[3] <= f3(a); o[4] <= f4(a, b); o[5] <= f5(a, b); o[6] <= f6(a, b); o[7] <= f7(a, b); o[8] <= f8(a, b, k); o[9] <= f9(a, b);
    o[10] <= g0(a, b); o[11] <= g1(a, b); o[12] <= g2(a, b); o[13] <= g3(mp); o[14] <= g4(a, b); o[15] <= g5(a, b); o[16] <= g6(a, b); o[17] <= g7(a, b); o[19] <= g9(mr);
    o[20] <= h0(a, b); o[21] <= h1(a, b, k); o[22] <= h2(a, b); o[23] <= h3(a, b);
    o[24] <= w1; o[25] <= w2; o[26] <= w3; o[27] <= w4;
    o[28] <= ~mp[0][1]; o[29] <= (mp[0][1] ^ mp[1][1]) / 3; if (mp[0][1] - mp[1][1] > 9'h0f0) o[30] <= 1; else o[30] <= 2;
    o[31] <= -mp[1][1] >> 1;
    o[18] <= n1(a, b); o[32] <= n2(a, b, k); o[33] <= n4(a, b); o[34] <= n5(a, b); o[35] <= n6(a, b);
    begin automatic logic [8:0] w [2]; w[0] = a; w[1] = b; o[36] <= (w[k - 1] + w[k]) >> 7; end
    o[37] <= n7(a); o[38] <= n8(dr); o[39] <= n9(mr, 1); o[40] <= {(mp[k - 1] + mp[k]) >> 15}; o[41] <= {mp[0] * 2'd3};
  end
  initial begin for (int i = 0; i < 42; i++) o[i] = 0; mp[0] = {a, b}; mp[1] = {b, a}; mr[0] = a; mr[1] = b; dr = new [2]; dr[0] = b; dr[1] = a; #1 clk = 1; #1; for (int i = 0; i < 42; i++) $display("T|%0d %0h", i, o[i]); end
endmodule
