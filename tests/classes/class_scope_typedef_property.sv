// §6.18, §8.25, §8.25.1 (aionhw/xezim#1770): a class property, a module
// variable and a typedef whose type is named through a specialization are as
// wide as that specialization's typedef. A struct is W bits of data plus a
// 4-bit tag.
package pk;
  localparam int P = 6;
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
  typedef box#(P)::item_t pk_t;
  class pkg_user;                            // a class of a package
    box#(P)::item_t prop;
    pk_t prop_t;
    function int bits_prop();   return $bits(prop);   endfunction
    function int bits_prop_t(); return $bits(prop_t); endfunction
  endclass
endpackage

module top;
  import pk::*;
  localparam int PX = 5;
  localparam int PY = PX + 1;
  typedef box#(PX)::item_t t9;
  typedef box#(PY)::item_t t10;
  typedef box#(pk::P)::item_t tp;
  typedef box#(3)::item_t tl;
  typedef t9 t9_again;

  class user;
    box#(PX)::item_t prop;
    box#(PY)::item_t prop_derived_constant;
    box#(pk::P)::item_t prop_package;
    box#(3)::item_t prop_literal;
    box#(.W(PX))::item_t prop_named;
    t9 prop_typedef;
    t9_again prop_typedef2;
    box#(PX)::item_t prop_array[2];
    box#(PX)::item_t prop_queue[$];
    function int bits_prop();             return $bits(prop);             endfunction
    function int bits_prop_derived();     return $bits(prop_derived_constant); endfunction
    function int bits_prop_package();     return $bits(prop_package);     endfunction
    function int bits_prop_literal();     return $bits(prop_literal);     endfunction
    function int bits_prop_named();       return $bits(prop_named);       endfunction
    function int bits_prop_typedef();     return $bits(prop_typedef);     endfunction
    function int bits_prop_typedef2();    return $bits(prop_typedef2);    endfunction
    function int bits_prop_array();       return $bits(prop_array[1]);    endfunction
    function int bits_prop_queue();       prop_queue.push_back('1); return $bits(prop_queue[0]); endfunction
    function int bits_local();            t9 v; return $bits(v);          endfunction
    function int bits_formal(t10 x);      return $bits(x);                endfunction
    function int bits_type_operand();     return $bits(t9);               endfunction
  endclass

  class derived extends user;
    box#(PY)::item_t extra;
    function int bits_extra(); return $bits(extra); endfunction
  endclass

  class valued #(int N = 3);                 // a class with a value parameter of its own
    box#(PX)::item_t prop;
    static box#(PX)::item_t sprop;
    function int bits_prop();  return $bits(prop);  endfunction
    function int bits_sprop(); return $bits(sprop); endfunction
  endclass

  t9 mv9;
  t10 mv10;
  tp mvp;
  tl mvl;
  t9_again mv9b;

  int fails = 0;
  task automatic check(string name, int got, int expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|%0d|%0d", name, got, expected);
      fails++;
    end
  endtask

  initial begin
    user u;
    derived d;
    pkg_user pu;
    valued#(4) v;
    t10 f10;
    u = new;
    d = new;
    pu = new;
    v = new;
    check("property",                 u.bits_prop(),          PX + 4);
    check("property, derived constant", u.bits_prop_derived(), PY + 4);
    check("property, package constant", u.bits_prop_package(), pk::P + 4);
    check("property, literal",        u.bits_prop_literal(),  3 + 4);
    check("property, named argument", u.bits_prop_named(),    PX + 4);
    check("property of a typedef",    u.bits_prop_typedef(),  PX + 4);
    check("property of a typedef of a typedef", u.bits_prop_typedef2(), PX + 4);
    check("array element",            u.bits_prop_array(),    PX + 4);
    check("queue element",            u.bits_prop_queue(),    PX + 4);
    check("local of the typedef",     u.bits_local(),         PX + 4);
    check("formal of the typedef",    u.bits_formal(f10),     PY + 4);
    check("type operand",             u.bits_type_operand(),  PX + 4);
    check("derived class, own property", d.bits_extra(),      PY + 4);
    check("derived class, inherited", d.bits_prop(),          PX + 4);
    check("hierarchical property",    $bits(u.prop),          PX + 4);
    check("module variable t9",       $bits(mv9),             PX + 4);
    check("module variable t10",      $bits(mv10),            PY + 4);
    check("module variable tp",       $bits(mvp),             pk::P + 4);
    check("module variable tl",       $bits(mvl),             3 + 4);
    check("module variable of a typedef of a typedef", $bits(mv9b), PX + 4);
    check("type operand of t9",       $bits(t9),              PX + 4);
    check("package class property",   pu.bits_prop(),         pk::P + 4);
    check("package class typedef property", pu.bits_prop_t(), pk::P + 4);
    check("class with a value parameter", v.bits_prop(),      PX + 4);
    check("static property",          v.bits_sprop(),         PX + 4);
    $display("T|SUMMARY|%0d", fails);
    $finish;
  end
endmodule
