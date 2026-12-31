// §11.5.1, §7.4.6: bits of a member of a packed struct formal, by an index
// that can lie outside the member's range or be x. From a 2-state member such
// a bit is 0, in a struct of 2-state members (`two_t`) and in one with 4-state
// members beside them (`mix_t`); from a 4-state member it is x.
module top;
  typedef struct packed {
    int i; bit [7:4] h; bit [0:3] u; bit [2:0][3:0] arr; logic [3:0] l;
    logic [1:0][1:0] q;
  } mix_t;
  typedef struct packed { int i; bit [7:4] h; bit [2:0][3:0] arr; } two_t;

  function automatic logic       bit_i(mix_t c, int k); return c.i[k]; endfunction
  function automatic logic [3:0] up_i(mix_t c, int k); return c.i[k +: 4]; endfunction
  function automatic logic [3:0] down_i(mix_t c, int k); return c.i[k -: 4]; endfunction
  function automatic logic       bit_h(mix_t c, int k); return c.h[k]; endfunction
  function automatic logic       bit_u(mix_t c, int k); return c.u[k]; endfunction
  function automatic logic [3:0] elem(mix_t c, int k); return c.arr[k]; endfunction
  function automatic logic       label_h(mix_t c); return c.h[9]; endfunction
  function automatic logic [3:0] range_h(mix_t c); return c.h[5:2]; endfunction
  function automatic logic       x_h(mix_t c, logic [3:0] k); return c.h[k]; endfunction
  function automatic logic       bit_l(mix_t c, int k); return c.l[k]; endfunction
  function automatic logic [1:0] elem_q(mix_t c, int k); return c.q[k]; endfunction
  function automatic logic       two_i(two_t c, int k); return c.i[k]; endfunction
  function automatic logic [3:0] two_up(two_t c, int k); return c.i[k +: 4]; endfunction
  function automatic logic [3:0] two_h(two_t c); return c.h[5:2]; endfunction
  function automatic logic [3:0] two_elem(two_t c, int k); return c.arr[k]; endfunction

  mix_t c = '1;
  two_t d = '1;
  int k;
  logic [3:0] kx;
  logic y1, y4, y5, y7, y9, y10, z1;
  logic [1:0] y11;
  logic [3:0] y2, y3, y6, y8, z2, z3, z4;
  assign y1 = bit_i(c, k);
  assign y2 = up_i(c, k);
  assign y3 = down_i(c, k);
  assign y4 = bit_h(c, k);
  assign y5 = bit_u(c, k);
  assign y6 = elem(c, k);
  assign y7 = label_h(c);
  assign y8 = range_h(c);
  assign y9 = x_h(c, kx);
  assign y10 = bit_l(c, k);
  assign y11 = elem_q(c, k);
  assign z1 = two_i(d, k);
  assign z2 = two_up(d, k);
  assign z3 = two_h(d);
  assign z4 = two_elem(d, k);

  // The last one is 0 modulo 2^32 when it is multiplied by an element's bits.
  int at [8] = '{4, -1, 32, 30, 100, 1, 0, 32'h8000_0000};
  initial begin
    foreach (at[n]) begin
      k = at[n]; kx = n == 3 ? 'x : 4'(n + 2);
      #1 $display("T %0d %b %b %b %b %b %b %b %b %b %b %b | %b %b %b %b",
                  k, y1, y2, y3, y4, y5, y6, y7, y8, y9, y10, y11, z1, z2, z3, z4);
    end
    $finish;
  end
endmodule
