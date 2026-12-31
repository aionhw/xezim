// §23.9: an argument, local or member of a method hides the module variable of
// its name, and that variable's packed ranges (§7.4.1) with it. Calls from the
// 33rd on run compiled; only those are counted.
module top;
  logic [3:0][7:0] a, b;
  logic [1:0][15:0] s;
  typedef struct packed { logic [7:0] pad; logic [23:0] f; } word_t;
  typedef struct packed { logic [1:0][3:0] f; } pair_t;
  pair_t p;
  logic [31:0] x;
  int bad [13];

  class C;
    logic [31:0] b;
    function logic [31:0] const_bit(logic [31:0] a); return a[1]; endfunction
    function logic [31:0] var_bit(logic [31:0] a, int i); return a[i]; endfunction
    function logic [31:0] part(logic [31:0] a); return a[3:2]; endfunction
    function logic [31:0] indexed(logic [31:0] a, int i); return a[i +: 2]; endfunction
    function logic [31:0] sum(logic [31:0] a, int i); return a[i] + 32'd1; endfunction
    function logic [31:0] cond(logic [31:0] a); return a[2] ? 32'd5 : 32'd6; endfunction
    function logic [31:0] store(logic [31:0] a, int i, logic [7:0] v); a[i] = v; return a; endfunction
    function logic [31:0] store_part(logic [31:0] a, logic [7:0] v); a[3:2] = v; return a; endfunction
    function logic [31:0] local_bit(int i); logic [31:0] s; s = x; return s[i % 2]; endfunction
    function logic [31:0] member(word_t p, int i); return p.f[i % 24]; endfunction
    task task_bit(input logic [31:0] a, input int i, output logic [31:0] r); r = a[i]; endtask
    // No name of the method: the module's array and its elements.
    function logic [31:0] outer(int i, logic [7:0] v); a[i % 4] = v; return a[i % 4]; endfunction
  endclass

  function automatic logic [31:0] free_bit(logic [31:0] b, int i); return b[i]; endfunction

  C c;

  function automatic void check(int n, int k, logic [31:0] got, logic [31:0] want);
    if (n >= 40 && got !== want) bad[k]++;
  endfunction

  initial begin
    int i;
    logic [7:0] v;
    logic [31:0] r;
    c = new;
    a = 32'h11223344; b = 32'h55667788; s = 32'h99aabbcc; p = 8'h5a;
    for (int n = 0; n < 100; n++) begin
      x = 32'h9e3779b9 * (n + 1);
      i = x[30:26] % 31;
      v = x[23:16];
      check(n, 0, c.const_bit(x), 32'(x >> 1) & 1);
      check(n, 1, c.var_bit(x, i), 32'(x >> i) & 1);
      check(n, 2, c.part(x), 32'(x >> 2) & 3);
      check(n, 3, c.indexed(x, i), 32'(x >> i) & 3);
      check(n, 4, c.sum(x, i), (32'(x >> i) & 1) + 1);
      check(n, 5, c.cond(x), x & 4 ? 5 : 6);
      check(n, 6, c.store(x, i, v), x & ~(32'd1 << i) | (32'(v) & 1) << i);
      check(n, 7, c.store_part(x, v), x & ~32'hc | (32'(v) & 3) << 2);
      check(n, 8, c.local_bit(i), 32'(x >> (i % 2)) & 1);
      check(n, 9, c.member(x, i), 32'(x >> (i % 24)) & 1);
      c.task_bit(x, i, r);
      check(n, 10, r, 32'(x >> i) & 1);
      check(n, 11, c.outer(i, v), 32'(v));
      check(n, 12, free_bit(x, i), 32'(x >> i) & 1);
      #1;
    end
    foreach (bad[k]) if (bad[k] != 0) $display("form %0d: %0d of 60 wrong", k, bad[k]);
    $display("PACKED_ARRAY_NAMES_DONE");
    $finish;
  end
endmodule
