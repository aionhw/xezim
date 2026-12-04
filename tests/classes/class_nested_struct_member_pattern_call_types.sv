typedef struct { string s; int v[3]; real r; } leafy_t;
typedef struct { int x; leafy_t inner; } item_t;
class node; int id; function new(int i); id = i; endfunction endclass
typedef struct { node h; int k; } hs_t;
typedef struct { int x; hs_t hi; } hitem_t;
class box;
  item_t arr[2];
  item_t q[$];
  hitem_t ha[2];
  function leafy_t mk(); mk.s = "made_by_call"; mk.v = '{4, 5, 6}; mk.r = 2.5; endfunction
  function void run();
    node n = new(7);
    q.push_back(arr[0]);
    arr[0].inner = '{s: "pattern_string", v: '{1, 2, 3}, r: 1.25};
    q[0].inner = mk();
    arr[1].inner = '{default: 0, s: "dflt"};
    ha[1].hi = '{n, 9};
    $display("T|p [%s] %0d %0d %0d %0.2f", arr[0].inner.s, arr[0].inner.v[0], arr[0].inner.v[1], arr[0].inner.v[2], arr[0].inner.r);
    $display("T|c [%s] %0d %0d %0d %0.2f", q[0].inner.s, q[0].inner.v[0], q[0].inner.v[1], q[0].inner.v[2], q[0].inner.r);
    $display("T|d [%s] %0d %0.2f", arr[1].inner.s, arr[1].inner.v[2], arr[1].inner.r);
    $display("T|h %0d %0d", ha[1].hi.h.id, ha[1].hi.k);
  endfunction
endclass
module top;
  box b;
  initial begin b = new(); b.run(); $finish; end
endmodule
