// §7.4.1, §11.5.1: stores through two or more selects into register-backed
// packed locals of two or more dimensions, called from continuous
// assignments, an always_comb block and a clocked block: bit, element and
// trailing part-select stores with constant and run-time indices, formals,
// declared locals and the function's result as targets, reads back in the
// same loop, compound assignment, values wider, narrower and signed, a
// 2-state local, parameter-sized dimensions, and automatic block locals.
// A member of a packed struct, the function's result, and ascending and
// offset ranges are left to the interpreter. Every index is in range here;
// the out-of-range ones are in packed_local_chain_stores_4state.sv.
module top;
  typedef logic [3:0][2:0][7:0] cube_t;
  typedef bit [2:0][4:0] grid2_t;
  localparam int N = 3;
  typedef logic [N:0][N-1:0][3:0] pcube_t;
  typedef struct packed { logic [1:0][3:0] a; logic [3:0] b; } sm_t;

  function automatic cube_t put_bit(cube_t c, int x, int y, int z, logic b);
    c[x][y][z] = b;
    return c;
  endfunction
  function automatic cube_t put_lane(cube_t c, int x, int y, logic [15:0] v);
    c[x][y] = v;
    return c;
  endfunction
  function automatic cube_t put_nib(cube_t c, int x, int y, logic [3:0] v);
    c[x][y][7:4] = v;
    c[x][y][1 +: 2] = v[1:0];
    c[x][1:0] = {v, v, v, v};
    c[x][y][6 -: 2] = ~v[3:2];
    return c;
  endfunction
  function automatic cube_t put_const(cube_t c, logic [7:0] v);
    c[3][2] = v;
    c[0][0][7] = v[0];
    c[1][2][3:0] = v[7:4];
    c[2][2:1] = {v, ~v};
    return c;
  endfunction
  function automatic cube_t put_signed(cube_t c, int x, int y, logic signed [3:0] s, int signed n);
    c[x][y] = s;
    c[n][y] = 8'hee;
    c[x][n % 3][n] = 1'b1;
    return c;
  endfunction
  function automatic cube_t put_xor(cube_t c, int x, int y, logic [7:0] v);
    c[x][y] ^= v;
    c[x][y][0] ^= 1'b1;
    c[x][y][7:6] += 2'd1;
    return c;
  endfunction
  function automatic cube_t build(logic [95:0] s);
    for (int x = 0; x < 4; x++)
      for (int y = 0; y < 3; y++)
        for (int z = 0; z < 8; z++)
          build[x][y][z] = s[24*x + 8*y + z] ^ (z > 0 ? build[x][y][z-1] : 1'b0);
  endfunction
  function automatic grid2_t put2(grid2_t g, int x, int y, logic v);
    g[x][y] = v;
    g[x][4:3] = {v, ~v};
    return g;
  endfunction
  function automatic pcube_t putp(pcube_t p, int x, int y, logic [3:0] v);
    p[x][y] = v;
    p[N][N-1][0] = 1'b1;
    p[x][y][N:1] = v[2:0];
    return p;
  endfunction
  function automatic logic [31:0] sum_box(logic [95:0] s, int k);
    cube_t b;
    logic [31:0] acc;
    b = '0;
    for (int x = 0; x < 4; x++)
      for (int y = 0; y < 3; y++) b[x][y] = s[24*x + 8*y +: 8] + 8'(k);
    b[k % 4][k % 3][k % 8] = ~b[k % 4][k % 3][k % 8];
    acc = 0;
    for (int x = 0; x < 4; x++)
      for (int y = 0; y < 3; y++) acc = acc * 3 + b[x][y];
    return acc;
  endfunction
  function automatic sm_t put_sm(sm_t s, int x, int y, logic v);
    s.a[x][y] = v;
    s.b[x +: 2] = 2'b11;
    return s;
  endfunction
  function automatic logic [31:0] put_asc(logic [31:0] w, int x, int y, logic [3:0] v);
    logic [0:3][7:0] a;
    a = w;
    a[x][y] = v[0];
    a[x][3:0] = v;
    a[3 - x][7 - y] = v[1];
    return a;
  endfunction
  function automatic logic [31:0] put_off(logic [31:0] w, int x, int y, logic [3:0] v);
    logic [4:1][7:0] o;
    o = w;
    o[x + 1][y] = v[1];
    return o;
  endfunction

  logic clk = 0;
  logic [95:0] s;
  cube_t c;
  int x, y, z, n;
  logic [15:0] v;
  logic signed [3:0] sv;
  grid2_t g;
  pcube_t p;
  sm_t sm;
  logic [31:0] w;

  cube_t a_bit, a_bit2, a_lane, a_nib, a_const, a_signed, a_xor, a_build;
  grid2_t a_2;
  pcube_t a_p;
  logic [31:0] a_sum, a_asc, a_off;
  sm_t a_sm;
  assign a_bit = put_bit(c, x, y, z, v[0]);
  assign a_bit2 = put_bit(a_bit, 3 - x, 2 - y, 7 - z, ~v[1]);
  assign a_lane = put_lane(c, x, y, v);
  assign a_nib = put_nib(c, x, y, v[3:0]);
  assign a_const = put_const(c, v[7:0]);
  assign a_signed = put_signed(c, x, y, sv, n);
  assign a_xor = put_xor(c, x, y, v[7:0]);
  assign a_build = build(s);
  assign a_2 = put2(g, x % 3, z % 5, v[2]);
  assign a_p = putp(p, x, y, v[3:0]);
  assign a_sum = sum_box(s, z + x);
  assign a_sm = put_sm(sm, x % 2, z % 4, v[4]);
  assign a_asc = put_asc(w, x, z, v[3:0]);
  assign a_off = put_off(w, x, z, v[3:0]);

  cube_t b_bit, b_lane, b_nib, b_const, b_signed, b_xor, b_build;
  logic [31:0] b_sum, b_asc;
  grid2_t b_2;
  always_comb begin
    b_bit = put_bit(c, x, y, z, v[0]);
    b_bit = put_bit(b_bit, 3 - x, 2 - y, 7 - z, ~v[1]);
    b_lane = put_lane(c, x, y, v);
    b_nib = put_nib(c, x, y, v[3:0]);
    b_const = put_const(c, v[7:0]);
    b_signed = put_signed(c, x, y, sv, n);
    b_xor = put_xor(c, x, y, v[7:0]);
    b_build = build(s);
    b_sum = sum_box(s, z + x);
    b_2 = put2(g, x % 3, z % 5, v[2]);
    b_asc = put_asc(w, x, z, v[3:0]);
  end

  cube_t f_bit, f_lane, f_nib, f_xor, f_build;
  logic [31:0] f_sum;
  pcube_t f_p;
  always @(posedge clk) begin
    f_bit <= put_bit(put_bit(c, x, y, z, v[0]), 3 - x, 2 - y, 7 - z, ~v[1]);
    f_lane <= put_lane(c, x, y, v);
    f_nib <= put_nib(c, x, y, v[3:0]);
    f_xor <= put_xor(c, x, y, v[7:0]);
    f_build <= build(s);
    f_sum <= sum_box(s, z + x);
    f_p <= putp(p, x, y, v[3:0]);
  end

  cube_t d_comb, d_ff;
  always_comb begin
    automatic cube_t t = c;
    t[x][y] = v[7:0];
    t[3 - x][2 - y][z] = ~t[3 - x][2 - y][z];
    d_comb = t;
  end
  always @(posedge clk) begin
    automatic cube_t t = c;
    t[x][y][z] = v[0];
    t[x][1:0] = v;
    d_ff <= t;
  end

  logic [31:0] h;
  function automatic logic [31:0] mix(logic [31:0] h, logic [95:0] d);
    for (int i = 0; i < 3; i++) h = (h ^ d[32*i +: 32]) * 32'h0100_0193;
    return h;
  endfunction
  initial begin
    s = 96'h0123_4567_89ab_cdef_f00d_cafe;
    for (int i = 0; i < 12; i++) begin
      c = {s[31:0], ~s[95:64], s[63:32]} ^ (96'(i) << (3 * i));
      s = {s[94:0], s[95] ^ s[7] ^ s[3]} ^ 96'(i * 37);
      x = i % 4; y = i % 3; z = (i * 5) % 8;
      n = i % 3;
      v = 16'(i * 16'h1357) ^ 16'h5a3c;
      sv = 4'(i * 3 - 7);
      g = 15'(i * 977);
      p = 48'(i) * 48'h0001_2345_6789;
      sm = 12'(i * 331);
      w = 32'(i) * 32'h9e37_79b9;
      #1 clk = 1;
      #1 clk = 0;
      #1;
      h = 0;
      h = mix(h, a_bit); h = mix(h, a_bit2); h = mix(h, a_lane); h = mix(h, a_nib);
      h = mix(h, a_const); h = mix(h, a_signed);
      h = mix(h, a_xor); h = mix(h, a_build); h = mix(h, {a_2, a_p});
      h = mix(h, {a_sm, a_sum});
      $display("T|a %0d %h %h %h %h", i, h, a_nib, a_asc, a_off);
      h = 0;
      h = mix(h, b_bit); h = mix(h, b_lane); h = mix(h, b_nib); h = mix(h, b_const);
      h = mix(h, b_signed); h = mix(h, b_xor); h = mix(h, b_build); h = mix(h, {b_2, b_sum, b_asc});
      $display("T|b %0d %h %h", i, h, b_xor);
      h = 0;
      h = mix(h, f_bit); h = mix(h, f_lane); h = mix(h, f_nib);
      h = mix(h, f_xor); h = mix(h, f_build); h = mix(h, {f_p, f_sum});
      $display("T|f %0d %h %h %h %h", i, h, f_build, d_comb, d_ff);
    end
    $finish;
  end
endmodule
