// IEEE 1800-2023 §8.4, §11.4.5, §13.5.1, §13.5.2: class methods that compare
// a class-handle member of an unpacked-struct input formal. See
// struct_formal_handle_members.rs for the derivation of every expected value.
package sfh;
  typedef class late_c;
  class obj_c;
    int id;
    function new(int i);
      id = i;
    endfunction
  endclass
  typedef struct {
    obj_c       h;
    string      nm;
    int         n;
    logic [3:0] b;
  } pair_t;
  // A member whose class is only forward-declared here.
  typedef struct { late_c f; int k; } late_t;
  typedef struct { pair_t in1; obj_c o2; } nest_t;
  class late_c;
    int v;
  endclass

  class sb;
    // The factory's type-pair match: compared with null and with a formal.
    function bit match_pair(pair_t p, obj_c req, string nm);
      return ((p.h != null) && (p.h == req)
              || (p.nm != "<unknown>" && p.nm != "" && p.nm == nm));
    endfunction
    // Every equality operator, either side, through parentheses.
    function int cmp4(pair_t p, obj_c req);
      return ((p.h) === req) + 2 * (p.h !== null) + 4 * (null == p.h)
             + 8 * (((p.h)) != req);
    endfunction
    // A handle leaf next to a 4-state member that may hold x.
    function int with_x(pair_t p);
      return $isunknown(p.b) ? 100 + (p.h == null) : p.b + 16 * (p.h == null);
    endfunction
    // A member write stays in the callee (pass by value).
    function int local_write(pair_t p, obj_c req);
      p.n = p.n + 1000;
      return (p.h == req) * 100000 + p.n;
    endfunction
    function bit late_null(late_t x);
      return x.f == null && x.k > 0;
    endfunction
    function int nest(nest_t x, obj_c req);
      return (x.in1.h == req) + 2 * (x.o2 == x.in1.h);
    endfunction
    function bit two(pair_t a, pair_t b);
      return a.h == b.h;
    endfunction
    // Still declined: a member read through the handle leaf, a write of
    // it, and the handle leaf as a call argument.
    function int deref(pair_t p);
      return p.h == null ? -1 : p.h.id;
    endfunction
    function bit assign_h(pair_t p, obj_c o);
      p.h = o;
      return p.h == o;
    endfunction
    function int pass_h(pair_t p);
      return id_of(p.h);
    endfunction
    function int id_of(obj_c o);
      return o == null ? -1 : o.id;
    endfunction
  endclass

  class tsb #(type T = int);
    int hits;
    function void see(T t, obj_c o);
      if (t.h == o) hits++;
    endfunction
  endclass
endpackage

module top;
  import sfh::*;
  sb s;
  tsb #(pair_t) ts;
  obj_c objs[4];
  obj_c req;
  pair_t p, q, z;
  late_t lt;
  nest_t nt;
  int fails;
  int match_sum, cmp_sum, x_sum, write_sum, late_sum, nest_sum, two_sum;
  int deref_sum, assign_sum, pass_sum, zero_sum;

  task automatic check(string what, int got, int exp);
    if (got !== exp) begin
      $display("TAG_FAIL %s: got %0d expected %0d", what, got, exp);
      fails++;
    end
  endtask

  initial begin
    s = new;
    ts = new;
    foreach (objs[k]) objs[k] = new(k);
    for (int i = 0; i < 200; i++) begin
      p.h = (i % 4 == 3) ? null : objs[i % 4];
      p.nm = (i % 3 == 0) ? "A" : ((i % 3 == 1) ? "" : "<unknown>");
      p.n = i;
      p.b = (i % 10 == 9) ? 4'bx : 4'(i);
      req = objs[(i / 2) % 4];
      q.h = objs[(i + 1) % 4];
      match_sum += s.match_pair(p, req, (i % 5 == 0) ? "A" : "B");
      cmp_sum += s.cmp4(p, req);
      x_sum += s.with_x(p);
      write_sum += s.local_write(p, req);
      if (p.n != i) begin
        $display("TAG_FAIL caller struct changed at %0d", i);
        fails++;
      end
      lt.k = i % 2;
      late_sum += s.late_null(lt);
      nt.in1 = p;
      nt.o2 = (i % 2 == 0) ? p.h : null;
      nest_sum += s.nest(nt, req);
      two_sum += s.two(p, q) + 2 * s.two(p, p);
      deref_sum += s.deref(p);
      assign_sum += s.assign_h(p, req);
      if (p.h != ((i % 4 == 3) ? null : objs[i % 4])) begin
        $display("TAG_FAIL handle write leaked at %0d", i);
        fails++;
      end
      pass_sum += s.pass_h(p);
      ts.see(p, req);
      // A struct whose handle was never assigned: null.
      zero_sum += s.cmp4(z, req);
    end
    check("match", match_sum, 37);
    check("cmp", cmp_sum, 1925);
    check("x", x_sum, 3958);
    check("write", write_sum, 2719900);
    check("late", late_sum, 100);
    check("nest", nest_sum, 325);
    check("two", two_sum, 400);
    check("deref", deref_sum, 100);
    check("assign", assign_sum, 200);
    check("pass", pass_sum, 100);
    check("hits", ts.hits, 25);
    check("zero", zero_sum, 2400);
    if (fails == 0) $display("TAG_PASS");
  end
endmodule
