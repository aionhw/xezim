// Whole-struct copies of unpacked-struct class properties and of the elements
// of arrays of structs, in loops of class methods (IEEE 1800-2023 7.2.2,
// 7.10.2, 8.5, 10.4.1, 11.4.11). Each method returns the sum of a member read
// after the copy in three iterations; `top` checks the sum.
// Prints PASS or FAIL per check; the expected values are what both
// reference simulators print (and what the interpreter prints).
package shape_pkg;
  typedef struct { int lo; int hi; } pk_item_t;
endpackage

typedef struct { int lo; int hi; } pair_t;
typedef struct { int lo; int hi; int rest[2]; } wide_t;
typedef struct packed { bit [7:0] lo; bit [7:0] hi; } bits_t;
typedef pair_t pair_alias_t;

class bag_c;
  pair_t cur, ref_p, alt;
  pair_alias_t al, al_ref;
  shape_pkg::pk_item_t pp, pp_ref;
  wide_t wcur, wref;
  bits_t bc, bc_ref;
  pair_t fx[4];
  pair_t qu[$];
  pair_t dy[];
  pair_t assoc[string];
  static pair_t sg, sg_ref;
  bag_c peer;
  int hits;

  function new();
    cur.lo = 1;
    ref_p.lo = 10;  ref_p.hi = 20;
    alt.lo = 2;     alt.hi = 3;
    al.lo = 1;      al_ref.lo = 10;  al_ref.hi = 20;
    pp.lo = 1;      pp_ref.lo = 10;  pp_ref.hi = 20;
    wcur.lo = 1;    wref.lo = 9;     wref.rest[1] = 5;
    bc_ref = 16'h0014;
    sg.lo = 1;      sg_ref.lo = 10;
    for (int i = 0; i < 4; i++) fx[i].lo = 100 * (i + 1);
    qu.push_back('{lo: 11, hi: 0});
    qu.push_back('{lo: 22, hi: 0});
    qu.push_back('{lo: 33, hi: 0});
    dy = new[3];  dy[1].lo = 77;
    assoc["k"].lo = 55;
  endfunction

  function pair_t mk(int v);
    pair_t r;
    r.lo = v;  r.hi = v + 1;
    return r;
  endfunction
  function int lo_of(pair_t p);  return p.lo;  endfunction
  function pair_t get_cur();     return cur;   endfunction

  // property to property, in the several ways to name them
  function int prop_copy();    hits = 0; for (int i = 0; i < 3; i++) begin cur = ref_p;      hits += cur.lo;      end return hits; endfunction
  function int this_copy();    hits = 0; for (int i = 0; i < 3; i++) begin this.cur = ref_p; hits += this.cur.lo; end return hits; endfunction
  function int peer_copy();    hits = 0; for (int i = 0; i < 3; i++) begin peer.cur = ref_p; hits += peer.cur.lo; end return hits; endfunction
  function int alias_copy();   hits = 0; for (int i = 0; i < 3; i++) begin al = al_ref;      hits += al.lo;      end return hits; endfunction
  function int package_copy(); hits = 0; for (int i = 0; i < 3; i++) begin pp = pp_ref;      hits += pp.lo;      end return hits; endfunction
  function int wide_copy();    hits = 0; for (int i = 0; i < 3; i++) begin wcur = wref;      hits += wcur.lo + wcur.rest[1]; end return hits; endfunction
  function int static_copy();  hits = 0; for (int i = 0; i < 3; i++) begin sg = sg_ref;      hits += sg.lo;      end return hits; endfunction
  function int pattern_copy(); hits = 0; for (int i = 0; i < 3; i++) begin cur = '{lo: 10, hi: 20}; hits += cur.lo; end return hits; endfunction
  function int packed_copy();  hits = 0; for (int i = 0; i < 3; i++) begin bc = bc_ref;      hits += bc.hi;      end return hits; endfunction
  // the copy goes through a call, a formal, a return value, a comparison
  function int call_result();  hits = 0; for (int i = 0; i < 3; i++) begin cur = mk(i);      hits += cur.hi;     end return hits; endfunction
  function int formal_read();  hits = 0; for (int i = 0; i < 3; i++) begin cur = ref_p;      hits += lo_of(cur); end return hits; endfunction
  function int return_read();  hits = 0; for (int i = 0; i < 3; i++) begin cur = ref_p;      hits += get_cur().lo; end return hits; endfunction
  function int compare_read(); hits = 0; for (int i = 0; i < 3; i++) begin cur = ref_p;      hits += (cur == ref_p) ? 1 : 0; end return hits; endfunction
  function int cond_copy();    hits = 0; for (int i = 0; i < 3; i++) begin cur = i[0] ? ref_p : alt; hits += cur.lo; end return hits; endfunction
  function int local_copy();   pair_t t; hits = 0; for (int i = 0; i < 3; i++) begin t = ref_p; cur = t; hits += cur.lo; end return hits; endfunction
  // elements of arrays of structs
  function int fixed_to_prop();  hits = 0; for (int i = 0; i < 3; i++) begin cur = fx[i];        hits += cur.lo;   end return hits; endfunction
  function int prop_to_fixed();  hits = 0; for (int i = 0; i < 3; i++) begin fx[i] = ref_p;      hits += fx[i].lo; end return hits; endfunction
  function int fixed_to_fixed(); hits = 0; for (int i = 0; i < 3; i++) begin fx[i] = fx[i + 1];  hits += fx[i].lo; end return hits; endfunction
  function int queue_to_prop();  hits = 0; for (int i = 0; i < 3; i++) begin cur = qu[i];        hits += cur.lo;   end return hits; endfunction
  function int prop_to_queue();  hits = 0; for (int i = 0; i < 3; i++) begin qu[0] = ref_p;      hits += qu[0].lo; end return hits; endfunction
  function int queue_to_queue(); hits = 0; for (int i = 0; i < 3; i++) begin qu[i] = qu[2];      hits += qu[i].lo; end return hits; endfunction
  function int push_back_prop(); hits = 0; qu.delete(); for (int i = 0; i < 3; i++) qu.push_back(ref_p); for (int i = 0; i < 3; i++) hits += qu[i].lo; return hits; endfunction
  function int pop_front_prop(); hits = 0; qu.delete(); for (int i = 0; i < 3; i++) qu.push_back(ref_p); for (int i = 0; i < 3; i++) begin cur = qu.pop_front(); hits += cur.lo; end return hits; endfunction
  function int dynamic_to_prop(); hits = 0; for (int i = 0; i < 3; i++) begin cur = dy[1];       hits += cur.lo;   end return hits; endfunction
  function int assoc_to_prop();  hits = 0; for (int i = 0; i < 3; i++) begin cur = assoc["k"];   hits += cur.lo;   end return hits; endfunction
  function int queue_foreach();  hits = 0; for (int i = 0; i < 2; i++) begin qu[i] = ref_p; foreach (qu[j]) hits += qu[j].lo; end return hits; endfunction
  // control: members written one at a time
  function int member_store();  hits = 0; for (int i = 0; i < 3; i++) begin fx[i].lo = i + 1; hits += fx[i].lo; end return hits; endfunction
endclass

class derived_c extends bag_c;
  function int inherited_copy();
    hits = 0;
    for (int i = 0; i < 3; i++) begin cur = ref_p; hits += cur.lo; end
    return hits;
  endfunction
endclass

class local_type_c;
  typedef struct { int lo; int hi; } cell_t;
  cell_t x, y;
  int hits;
  function new(); x.lo = 1; y.lo = 10; endfunction
  function int copy();
    hits = 0;
    for (int i = 0; i < 3; i++) begin x = y; hits += x.lo; end
    return hits;
  endfunction
endclass

class slot_c #(type T = pair_t);   // T is bound to a struct
  T v, w;
  int hits;
  function int copy_pair();
    hits = 0;
    for (int i = 0; i < 3; i++) begin v = w; hits += v.lo; end
    return hits;
  endfunction
endclass

class slot_int_c #(type T = int);   // T is bound to int
  T v, w;
  int hits;
  function int copy_int();
    hits = 0;
    for (int i = 0; i < 3; i++) begin v = w; hits += v; end
    return hits;
  endfunction
endclass

// #1772's loop shape: elements of a struct array and queue property copied
// by push_back and by a conditional in a loop of a compiled method.
class widget_c;
  pair_t arr[4];
  pair_t q[$];
  int hits;
  function new();
    for (int i = 0; i < 4; i++) arr[i].lo = 100 * (i + 1);
    for (int i = 0; i < 2; i++) q.push_back(arr[i]);
  endfunction
  function int run(int n);
    hits = 0;
    for (int i = 0; i < n; i++) begin
      arr[i % 4] = (i[0]) ? q[0] : q[1];
      hits += arr[i % 4].lo;
    end
    return hits;
  endfunction
endclass

module top;
  widget_c wg;
  bag_c b;
  derived_c d;
  local_type_c lt;
  slot_c #(pair_t) sp;
  slot_int_c #(int) si;
  int errors = 0;

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else begin $display("FAIL %s got=%0d want=%0d", name, got, want); errors++; end
  endtask

  initial begin
    b = new(); check("property copy",             b.prop_copy(),    30);
    b = new(); check("this.property copy",        b.this_copy(),    30);
    b = new(); b.peer = new(); check("peer property copy", b.peer_copy(), 30);
    b = new(); check("typedef alias copy",        b.alias_copy(),   30);
    b = new(); check("package typedef copy",      b.package_copy(), 30);
    b = new(); check("struct with an array member", b.wide_copy(),  42);
    b = new(); check("static property copy",      b.static_copy(),  30);
    b = new(); check("assignment pattern",        b.pattern_copy(), 30);
    b = new(); check("packed struct (control)",   b.packed_copy(),  60);
    b = new(); check("function result",           b.call_result(),  6);
    b = new(); check("struct formal",             b.formal_read(),  30);
    b = new(); check("struct return value",       b.return_read(),  30);
    b = new(); check("equality after copy",       b.compare_read(), 3);
    b = new(); check("conditional copy",          b.cond_copy(),    14);
    b = new(); check("through a local",           b.local_copy(),   30);
    b = new(); check("fixed element to property", b.fixed_to_prop(), 600);
    b = new(); check("property to fixed element", b.prop_to_fixed(), 30);
    b = new(); check("fixed element to element",  b.fixed_to_fixed(), 900);
    b = new(); check("queue element to property", b.queue_to_prop(), 66);
    b = new(); check("property to queue element", b.prop_to_queue(), 30);
    b = new(); check("queue element to element",  b.queue_to_queue(), 99);
    b = new(); check("push_back of a property",   b.push_back_prop(), 30);
    b = new(); check("pop_front into a property", b.pop_front_prop(), 30);
    b = new(); check("dynamic element to property", b.dynamic_to_prop(), 231);
    b = new(); check("associative element to property", b.assoc_to_prop(), 165);
    b = new(); check("foreach after element copies", b.queue_foreach(), 118);
    b = new(); check("member store (control)",    b.member_store(), 6);
    d = new(); check("inherited property",        d.inherited_copy(), 30);
    lt = new(); check("class-local typedef",      lt.copy(),        30);
    sp = new(); sp.w.lo = 10; check("type parameter bound to a struct", sp.copy_pair(), 30);
    si = new(); si.w = 7;     check("type parameter bound to int (control)", si.copy_int(), 21);
    wg = new(); check("conditional between pushed elements", wg.run(10), 1500);
    if (errors == 0) $display("PASS all checks");
    else $display("FAIL %0d checks", errors);
    $finish;
  end
endmodule
