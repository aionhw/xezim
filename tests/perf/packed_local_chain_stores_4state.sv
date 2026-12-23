// §11.5.1, §7.4.6, §6.11.1, §11.4.1: stores through two or more selects into
// a 4-state packed local that holds x and z. The bits a store does not
// write keep their values, z included; x and z in the value are stored;
// a 2-state local drops them. An index out of its own dimension (an inner
// one too), negative, wider than 32 bits or x/z writes nothing; a constant
// part-select writes only its bits inside the element. A side-effecting
// index of a compound assignment is evaluated once.
module top;
  typedef logic [3:0][2:0][7:0] cube_t;
  typedef bit [1:0][3:0] g2_t;
  function automatic cube_t put_bit(cube_t c, logic [31:0] x, logic [31:0] y, logic [31:0] z, logic b);
    c[x][y][z] = b;
    return c;
  endfunction
  function automatic cube_t put_lane(cube_t c, logic [31:0] x, logic [31:0] y, logic [7:0] v);
    c[x][y] = v;
    return c;
  endfunction
  function automatic cube_t put_nib(cube_t c, logic [31:0] x, logic [31:0] y, logic [3:0] v);
    c[x][y][5:2] = v;
    c[x][1:0] = {v, v, v, v};
    return c;
  endfunction
  function automatic cube_t put_k(cube_t c, logic [7:0] v);
    c[2][1] = v;
    c[0][2][0] = v[0];
    c[3][1][7:4] = v[3:0];
    c[1]['x] = v;
    c[1][2]['z] = 1'b1;
    return c;
  endfunction
  function automatic cube_t put_oob(cube_t c, logic [31:0] x, logic [31:0] y, logic [7:0] v);
    c[x][y] = v;
    c[1][3] = v;
    c[4][0][0] = 1'b1;
    c[x][y][8] = 1'b1;
    c[x][y][9:6] = 4'b1001;
    return c;
  endfunction
  function automatic cube_t put_wide(cube_t c, logic [63:0] x, logic [7:0] v);
    c[x][1] = v;
    c[64'h1_0000_0002][0] = v;
    c[x][2][x] = 1'b1;
    return c;
  endfunction
  function automatic cube_t put_neg(cube_t c, int signed n, logic [7:0] v);
    c[n][0] = v;
    c[1][n] = v;
    c[1][1][n] = 1'b1;
    c[-1][0] = v;
    return c;
  endfunction
  function automatic cube_t put_side(cube_t c, logic [31:0] x, logic [7:0] v);
    logic [31:0] i;
    i = x;
    c[i++][0] ^= v;
    c[i][1] = v;
    return c;
  endfunction
  function automatic g2_t put2(g2_t g, logic [31:0] x, logic [31:0] y, logic [1:0] v);
    g[x][y] = v[0];
    g[x][3:2] = v;
    return g;
  endfunction

  cube_t cz;
  g2_t gz;
  logic [31:0] x, y, z, xi, zi;
  logic [63:0] wx;
  int n;
  cube_t q8, q9, q10, q11, c8, c11, f8, f10, f11;
  cube_t q1, q2, q3, q4, q5, q6, c1, c2, c5, f1, f2, f5;
  g2_t q7, c7, f7;
  logic clk = 0;
  assign q1 = put_bit(cz, x, y, z, 1'bz);
  assign q2 = put_lane(cz, x, y, 8'b01xz_10zx);
  assign q3 = put_lane(put_lane(cz, xi, 1, 8'hff), 1, zi, 8'hff);
  assign q4 = put_bit(put_bit(cz, 1, 2, xi, 1'b1), zi, 0, 0, 1'b1);
  assign q5 = put_nib(cz, x, y, 4'bzx10);
  assign q6 = put_k(cz, 8'bxxzz_0101);
  assign q7 = put2(gz, 1, y, 2'bx1);
  assign q8 = put_oob(cz, x, y + 1, 8'h3c);
  assign q9 = put_wide(cz, wx, 8'h3c);
  assign q10 = put_neg(cz, n, 8'h3c);
  assign q11 = put_side(cz, x % 3, 8'h3c);
  always_comb begin
    c1 = put_bit(cz, x, y, z, 1'bz);
    c2 = put_lane(cz, x, y, 8'b01xz_10zx);
    c5 = put_nib(cz, x, y, 4'bzx10);
    c7 = put2(gz, 1, y, 2'bx1);
    c8 = put_oob(cz, x, y + 1, 8'h3c);
    c11 = put_side(cz, x % 3, 8'h3c);
  end
  always @(posedge clk) begin
    f1 <= put_bit(cz, x, y, z, 1'bz);
    f2 <= put_lane(cz, x, y, 8'b01xz_10zx);
    f5 <= put_nib(cz, x, y, 4'bzx10);
    f7 <= put2(gz, 1, y, 2'bx1);
    f8 <= put_oob(cz, x, y + 1, 8'h3c);
    f10 <= put_neg(cz, n, 8'h3c);
    f11 <= put_side(cz, x % 3, 8'h3c);
  end
  initial begin
    cz = {12{8'bz1x0_z1x0}};
    gz = 8'b1010_0110;
    xi = 'x;
    zi = 'z;
    for (int i = 0; i < 3; i++) begin
      x = 3 - i; y = i; z = 2 * i + 1;
      wx = i == 0 ? 64'h1_0000_0001 : 64'(i);
      n = 3 * i - 1;
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("T|%0d q1 %b", i, q1);
      $display("T|%0d q2 %b", i, q2);
      $display("T|%0d q5 %b", i, q5);
      $display("T|%0d q7 %b", i, q7);
      $display("T|%0d q8 %b", i, q8);
      $display("T|%0d q9 %b", i, q9);
      $display("T|%0d q10 %b", i, q10);
      $display("T|%0d q11 %b", i, q11);
      $display("T|%0d c %0d %0d %0d %0d %0d %0d", i, c1 === q1, c2 === q2, c5 === q5, c7 === q7, c8 === q8, c11 === q11);
      $display("T|%0d f %0d %0d %0d %0d %0d %0d %0d", i, f1 === q1, f2 === q2, f5 === q5, f7 === q7, f8 === q8, f10 === q10, f11 === q11);
    end
    $display("T|q3 %b", q3);
    $display("T|q4 %b", q4);
    $display("T|q6 %b", q6);
    $finish;
  end
endmodule
