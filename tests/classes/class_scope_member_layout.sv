// §6.18, §7.2.1, §7.4.1, §8.25, §18.4: the members of a packed struct named
// through a class specialization (`box#(PX)::item_t`) are laid out as that
// specialization's struct: W bits of data above a 4-bit tag. Member writes
// and reads through a property, a typedef, a module variable, an instance
// variable, a packed-array element, a local, a formal and a randomized
// property land in the specialization's bits.
package pk;
  localparam int P = 6;
  class pbox #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
endpackage

class box #(int W = 8);
  typedef enum logic [1:0] {KA, KB, KC} k_t;
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  typedef item_t [1:0] pair_t;
  typedef struct packed { item_t a; logic [W-1:0] b; } outer_t;
  typedef struct packed { k_t k; logic [W-1:0] d; } ke_t;
  typedef union packed { logic [W-1:0] x; logic [W-1:0] y; } u_t;
endclass

module sub #(parameter int Q = 6) ();
  box#(Q)::item_t m;
endmodule

module top;
  localparam int PX = 5;
  typedef box#(PX)::item_t t9;
  int failures = 0;

  class user;
    box#(PX)::item_t prop;
    t9 prop_t;
    box#(5)::pair_t pp = '0;
    box#(PX)::outer_t po;
    pk::pbox#(pk::P)::item_t ppk;
    function logic [8:0] write_prop();
      prop.data = 5'h1f; prop.tag = 4'h3; return prop;
    endfunction
    function logic [8:0] write_prop_t();
      prop_t.data = 5'h1f; prop_t.tag = 4'h3; return prop_t;
    endfunction
    function logic [17:0] write_pp();
      pp[1].data = '1; pp[0].tag = 4'h3; return pp;
    endfunction
    function logic [4:0] read_prop_data(); return prop.data; endfunction
    function logic [9:0] write_po();
      po = '0; po.a.data = 5'h1f; po.b = 5'h01; return po[9:0];
    endfunction
    function logic [9:0] write_ppk();
      ppk = '0; ppk.data = 6'h21; ppk.tag = 4'h4; return ppk;
    endfunction
    function logic [8:0] local_var();
      box#(PX)::item_t v;
      v = '0; v.data = 5'h15; v.tag = 4'h7; return v;
    endfunction
    function logic [4:0] formal(box#(PX)::item_t x); return x.data; endfunction
    function box#(PX)::item_t make();
      box#(PX)::item_t v;
      v = '0; v.data = 5'h19; v.tag = 4'h8; return v;
    endfunction
  endclass

  class rand_user;
    rand box#(PX)::item_t rp;
    rand bit [3:0] other;
    constraint c { rp.data == 5'h1b; rp.tag == 4'h6; }
  endclass

  box#(PX)::item_t mv;
  t9 mv_t;
  box#(5)::pair_t mp = '0;
  box#(PX)::outer_t o;
  box#(PX)::ke_t ke;
  box#(PX)::u_t un;
  box#(.W(PX + 1))::item_t nm;
  pk::pbox#(pk::P)::item_t pm;
  sub #(6) s6();

  task automatic check(string name, logic [31:0] got, logic [31:0] expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%h|expected=%h", name, got, expected);
      failures++;
    end
  endtask

  initial begin
    user u = new;
    rand_user r = new;
    box#(5)::pair_t p = '0;
    check("property", u.write_prop(), 9'h1f3);
    check("property of a typedef", u.write_prop_t(), 9'h1f3);
    check("property member read", u.read_prop_data(), 5'h1f);
    u.prop.data = 5'h0a; u.prop.tag = 4'h5;
    check("property written from outside", u.prop, 9'h0a5);
    check("property member read from outside", u.prop.data, 5'h0a);
    check("packed array property", u.write_pp(), 253955);
    check("nested struct property", u.write_po(), 10'h201);
    check("package class property", u.write_ppk(), 10'h214);
    check("method local", u.local_var(), 9'h157);
    check("formal", u.formal(9'h0f3), 5'h0f);
    check("return value", u.make(), 9'h198);
    mv.data = 5'h1f; mv.tag = 4'h3;
    check("module variable", mv, 9'h1f3);
    check("module variable member read", mv.data, 5'h1f);
    mv_t.data = 5'h1f; mv_t.tag = 4'h3;
    check("module variable of a typedef", mv_t, 9'h1f3);
    mp[1].data = '1; mp[0].tag = 4'h3;
    check("packed array module variable", mp, 253955);
    p[1].data = '1; p[0].tag = 4'h3;
    check("packed array process local", p, 253955);
    o = '0; o.a.data = 5'h1f; o.a.tag = 4'h2; o.b = 5'h3;
    check("nested struct", o, 14'h3e43);
    ke = '0; ke.k = box#(PX)::KB; ke.d = 5'h11;
    check("enum member", ke, 7'h31);
    un = '0; un.x = 5'h0f;
    check("packed union", un.y, 5'h0f);
    nm = '0; nm.data = 6'h3f; nm.tag = 4'h1;
    check("named argument", nm, 10'h3f1);
    pm = '0; pm.data = 6'h2a; pm.tag = 4'h5;
    check("package class", pm, 10'h2a5);
    s6.m.data = '1; s6.m.tag = 2;
    check("instance variable", s6.m, 10'h3f2);
    check("instance variable member read", s6.m.data, 6'h3f);
    void'(r.randomize());
    check("randomized property", r.rp, 9'h1b6);
    $display("T|SUMMARY|%0d", failures);
    $finish;
  end
endmodule
