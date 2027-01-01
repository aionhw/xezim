// §23.9: an argument, local or member of a method hides the module's packed
// array of packed structs of its name, and the members and widths of that
// array's elements (§7.2.1, §7.4.1) with it. Calls from the 33rd on run
// compiled; only those are counted.
module top;
  typedef struct packed { logic [7:0] a; logic [7:0] b; } wide_t;
  typedef struct packed { logic [3:0] a; logic [2:0] pad; logic [3:0] b; } nar_t;
  wide_t [3:0] q, r, s, t;
  logic [43:0] x;
  int bad [10];

  class C;
    nar_t [3:0] q;
    function logic [31:0] read_member(int i); return q[i].b; endfunction
    function void store_member(int i, logic [3:0] v); q[i].b = v; endfunction
    function logic [31:0] read_formal(nar_t [3:0] r, int i); return r[i].a; endfunction
    function logic [43:0] store_formal(nar_t [3:0] r, int i, logic [3:0] v); r[i].a = v; return r; endfunction
    function logic [31:0] read_local(int i); nar_t [3:0] s; s = x; return s[i].b; endfunction
    function logic [43:0] store_local(int i, logic [3:0] v); nar_t [3:0] s; s = x; s[i].b = v; return s; endfunction
    task store_out(input nar_t [3:0] r, input int i, input logic [3:0] v, output logic [43:0] y); r[i].b = v; y = r; endtask
    // No name of the method: the module's array.
    function logic [31:0] read_module(int i); return t[i].b; endfunction
    function void store_module(int i, logic [7:0] v); t[i].b = v; endfunction
  endclass

  function automatic logic [43:0] free_store(nar_t [3:0] r, int i, logic [3:0] v); r[i].b = v; return r; endfunction

  C c;

  // The element is 11 bits wide: `a` at 7, `b` at 0.
  function automatic logic [43:0] put(logic [43:0] w, int lo, logic [3:0] v);
    return w & ~(44'hf << lo) | 44'(v) << lo;
  endfunction

  function automatic void check(int n, int k, logic [63:0] got, logic [63:0] want);
    if (n >= 40 && got !== want) bad[k]++;
  endfunction

  initial begin
    int i;
    logic [3:0] v;
    logic [43:0] y;
    logic [63:0] m;
    c = new;
    q = 64'h1122334455667788; r = ~q; s = q ^ 64'hff; t = 64'h99aabbccddeeff00;
    for (int n = 0; n < 100; n++) begin
      x = {32'h9e3779b9 * (n + 1), 12'(n * 77)};
      i = n % 4;
      v = 4'(n * 7 + 3);
      c.q = x;
      check(n, 0, c.read_member(i), 32'(x >> (11 * i)) & 15);
      c.store_member(i, v);
      check(n, 1, c.q, put(x, 11 * i, v));
      check(n, 2, c.read_formal(x, i), 32'(x >> (11 * i + 7)) & 15);
      check(n, 3, c.store_formal(x, i, v), put(x, 11 * i + 7, v));
      check(n, 4, c.read_local(i), 32'(x >> (11 * i)) & 15);
      check(n, 5, c.store_local(i, v), put(x, 11 * i, v));
      c.store_out(x, i, v, y);
      check(n, 6, y, put(x, 11 * i, v));
      m = t;
      check(n, 7, c.read_module(i), 32'(m >> (16 * i)) & 255);
      c.store_module(i, {v, v});
      check(n, 8, t, m & ~(64'hff << (16 * i)) | 64'({v, v}) << (16 * i));
      check(n, 9, free_store(x, i, v), put(x, 11 * i, v));
      #1;
    end
    foreach (bad[k]) if (bad[k] != 0) $display("form %0d: %0d of 60 wrong", k, bad[k]);
    if (q !== 64'h1122334455667788 || r !== ~q || s !== (q ^ 64'hff)) $display("a module variable changed");
    $display("PACKED_STRUCT_ARRAY_NAMES_DONE");
    $finish;
  end
endmodule
