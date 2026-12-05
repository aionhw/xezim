// IEEE 1800-2023 §7.2.1, §7.4, §8.25, §8.25.1: collections of a packed struct
// typedef whose members are sized by a class value parameter, held in a
// property or in a method local named through the class's own specialization,
// and a struct typedef member named that way. Each element read is laid out
// with the object's own specialization. Expected values are the reference
// simulator's.
module top;
  class box #(int W = 8, int T = 4);
    typedef struct packed { logic [W-1:0] data; logic [T-1:0] tag; } item_t;
    typedef struct packed { box#(W, T)::item_t inner; logic z; } outer_t;
    typedef struct packed { box#(.W(W), .T(T))::item_t inner; logic z; } named_t;
    item_t pq[$];
    item_t pa[2];
    item_t pd[];
    item_t paa[int];
    item_t psa[string];
    item_t p2[2][2];
    item_t pv;
    box#(W, T)::item_t sq[$];
    function void fill();
      item_t v; v = '0; v.data = '1; v.tag = 3;
      pq.push_back(v); pa[1] = v; pd = new[2]; pd[1] = v; paa[7] = v; psa["k"] = v;
      p2[1][0] = v; pv = v; sq.push_back(v);
    endfunction
    function void member_writes();
      pq[0].data = 5; pa[1].data = 6; pd[1].data = 7; paa[7].data = 8; p2[1][0].data = 9;
      pv.data = 10; sq[0].data = 11; pq[0].tag = 2;
    endfunction
    function int sum();
      int s = 0;
      foreach (pq[i]) s += pq[i].data;
      foreach (pd[i]) if (i == 1) s += pd[i].data;
      return s;
    endfunction
    function int elem_bits(); return $bits(pq[0]) + $bits(pa[1]) + $bits(sq[0]); endfunction
    function int whole_fill();
      pa[0] = '1;
      return int'(pa[0].tag) + int'(pa[0].data);
    endfunction
    function int local_queue();
      box#(W, T)::item_t q[$]; box#(W, T)::item_t v;
      v = '0; v.data = '1; q.push_back(v);
      return int'(q[0].data);
    endfunction
    function int local_array();
      box#(W, T)::item_t a[2]; box#(W, T)::item_t v;
      v = '0; v.data = '1; a[1] = v;
      return int'(a[1].data);
    endfunction
    function int local_dynamic();
      box#(W, T)::item_t d[]; box#(W, T)::item_t v;
      v = '0; v.data = '1; d = new[2]; d[1] = v;
      return int'(d[1].data);
    endfunction
    function int local_assoc();
      box#(W, T)::item_t aa[int]; box#(W, T)::item_t v;
      v = '0; v.data = '1; v.tag = 1; aa[3] = v;
      return int'(aa[3].data) + int'(aa[3].tag);
    endfunction
    function int local_member_write();
      box#(.W(W), .T(T))::item_t q[$]; box#(W, T)::item_t v;
      v = '0; q.push_back(v); q[0].data = 11; q[0].tag = 1;
      return int'(q[0].data) * 16 + int'(q[0].tag);
    endfunction
    function int local_pop();
      item_t v, w; item_t q[$];
      v = '0; v.data = '1; q.push_back(v); w = q.pop_front();
      return int'(w.data);
    endfunction
    function int member_of_struct();
      outer_t o; o = '0; o.inner.data = '1;
      return int'(o.inner.data);
    endfunction
    function int member_of_struct_named();
      named_t n; n = '0; n.inner.data = '1;
      return int'(n.inner.data) + $bits(n);
    endfunction
    function int queue_of_outer();
      outer_t o; outer_t q[$];
      o = '0; o.inner.data = '1; o.z = 1; q.push_back(o);
      return int'(q[0].inner.data) + int'(q[0].z);
    endfunction
  endclass
  class sub #(int W = 8) extends box #(W, 4);
    function int inherited(); return int'(pq[0].data); endfunction
  endclass

  box#(12, 3)::item_t mv;
  int fails = 0;
  task automatic check(string name, int got, int expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%0d|expected=%0d", name, got, expected);
      fails++;
    end
  endtask

  initial begin
    box #(12, 3) b = new;
    box #(5, 2) c = new;
    sub #(10) s = new;
    b.fill(); c.fill(); s.fill();
    check("queue property", int'(b.pq[0].data), 4095);
    check("array property", int'(b.pa[1].data), 4095);
    check("dynamic array property", int'(b.pd[1].data), 4095);
    check("associative property", int'(b.paa[7].data), 4095);
    check("string-keyed associative property", int'(b.psa["k"].data), 4095);
    check("two-dimensional array property", int'(b.p2[1][0].data), 4095);
    check("struct property", int'(b.pv.data), 4095);
    check("queue property named through the class", int'(b.sq[0].data), 4095);
    check("queue property tag", int'(b.pq[0].tag), 3);
    check("other specialization queue", int'(c.pq[0].data), 31);
    check("other specialization array", int'(c.pa[1].data), 31);
    check("other specialization scoped queue", int'(c.sq[0].data), 31);
    check("inherited queue", s.inherited(), 1023);
    check("element bits", b.elem_bits(), 45);
    check("element bits, other specialization", c.elem_bits(), 21);
    check("whole element fill", b.whole_fill(), 4095 + 7);
    b.member_writes();
    check("queue member write", int'(b.pq[0].data) * 16 + int'(b.pq[0].tag), 82);
    check("array member write", int'(b.pa[1].data), 6);
    check("dynamic member write", int'(b.pd[1].data), 7);
    check("associative member write", int'(b.paa[7].data), 8);
    check("two-dimensional member write", int'(b.p2[1][0].data), 9);
    check("struct member write", int'(b.pv.data), 10);
    check("scoped queue member write", int'(b.sq[0].data), 11);
    check("foreach member reads", b.sum(), 12);
    mv = '0; mv.data = '1; b.pq.push_back(mv);
    check("push from module scope", int'(b.pq[1].data), 4095);
    b.pa[0].data = 12'habc;
    check("member write from module scope", int'(b.pa[0].data), 12'habc);
    check("local queue", b.local_queue(), 4095);
    check("local array", b.local_array(), 4095);
    check("local dynamic array", b.local_dynamic(), 4095);
    check("local associative array", b.local_assoc(), 4096);
    check("local queue member write", b.local_member_write(), 177);
    check("local queue, other specialization", c.local_queue(), 31);
    check("local array, other specialization", c.local_array(), 31);
    check("pop_front then member", b.local_pop(), 4095);
    check("member of a struct typedef", b.member_of_struct(), 4095);
    check("member of a struct typedef, other specialization", c.member_of_struct(), 31);
    check("member of a struct typedef, named arguments", b.member_of_struct_named(), 4095 + 16);
    check("queue of a struct typedef with such a member", b.queue_of_outer(), 4096);
    $display("T|SUMMARY|%0d", fails);
    $finish;
  end
endmodule
