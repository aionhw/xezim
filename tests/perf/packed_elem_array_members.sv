// Selects of an array member of an element of a packed array of packed structs.
package pa;
  typedef struct packed {
    logic v;
    logic [2:0][1:0] pg;
    logic [0:1][3:0] up;
    logic signed [2:0][3:0] sg;
    struct packed { logic [1:0][2:0] z; } h;
  } e_t;
  typedef struct packed { bit [2:0][1:0] pg; bit [3:0] w; } two_t;
endpackage

// one entry per lane; level 0 matches always, the others when the entry's page bit is set
module entries #(parameter int N = 4, parameter int LV = 3) (input pa::e_t [N-1:0] q, output logic [N-1:0][1:0][LV-1:0] hit);
  for (genvar i = 0; i < N; i++) begin : g
    for (genvar z = 0; z < 2; z++) begin : gz
      for (genvar x = 0; x < LV; x++) begin : gx
        assign hit[i][z][x] = x == 0 ? 1 : q[i].pg[LV-1-x][z];
      end
    end
  end
endmodule

module top;
  import pa::*;
  e_t [3:0] q; e_t [1:3] r; e_t u [0:2]; two_t [1:0] t; logic [2:0] i, j, k;
  logic [3:0][1:0][2:0] hit;
  entries e (.q(q), .hit(hit));
  logic a0, a1, a2, a3, a4; logic [3:0] b0, b1, b2, b3; logic [7:0] c0, c1, c2, c3; logic [3:0] d0, d1, d2, d3;
  assign a0 = q[1].pg[2][0], a1 = q[i].pg[j][k], a2 = r[2].pg[1][1], a3 = u[1].pg[2][0], a4 = r[i].pg[j][0];
  assign b0 = q[2].pg[1], b1 = q[i].pg[j], b2 = r[3].up[1], b3 = q[i].up[k];
  assign c0 = q[1].sg[2], c1 = q[i].h.z[1], c2 = q[1].h.z[j][k], c3 = q[i].up[1][2:1];
  assign d0 = t[i].pg[j], d1 = t[1].pg[j][k], d2 = t[k].pg[1], d3 = t[i].pg[j][k] + 4'd2;   // 2-state: 0 out of range
  initial begin
    q = {4{37'h1a_3c5f_3a71}} ^ 148'h123456789abcdef0112233445566778899aa;
    r = {3{37'h0c_951e_7d86}} ^ 111'h0fedcba9876543210f1e2d3c4b5a;
    for (int x = 0; x < 3; x++) u[x] = 37'h1b_e4a2_9c35 >> x;
    t = 20'h9c5a7;
    for (int n = 0; n < 12; n++) begin
      i = 3'(n % 5); j = 3'((n / 2) % 4); k = 3'(n % 3);
      if (n == 10) i = 'x;
      if (n == 11) j = 'x;
      #1 $display("m%0d: %h | %b%b%b%b%b | %h %h %h %h | %h %h %h %h | %h %h %h %h", n, hit, a0, a1, a2, a3, a4, b0, b1, b2, b3, c0, c1, c2, c3, d0, d1, d2, d3);
      q[n % 4] = q[n % 4] ^ 37'h15_5a69_3cc5 ^ 37'(n * 32'h0123_4567);
    end
    $display("ARRAY_MEMBERS_DONE");
    $finish;
  end
endmodule
