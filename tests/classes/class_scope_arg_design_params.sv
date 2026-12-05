// §8.25, §6.20.2, §6.18 (aionhw/xezim#1755): a struct named through a
// specialization whose argument, class default or typedef dimension names a
// design constant. A struct is W bits of data plus a 4-bit tag.
package pk;
  localparam int P = 6;
endpackage

localparam int UP = 7;

module top #(parameter int HP = 4);
  localparam int PX = 5;
  localparam int PY = PX + 1;

  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef logic [W+PX-1:0] wide_t;
  endclass

  class dbox #(int W = PX + 2);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } dit_t;
  endclass

  class sub #(int W = 8) extends box #(W);
  endclass

  typedef box #(PX) bx_t;

  box#(PX)::item_t decl_a;
  box#(PY)::item_t decl_b;

  class user;
    function int f_local();   box#(PX)::item_t v;     return $bits(v); endfunction
    function int f_pkg();     box#(pk::P)::item_t v;  return $bits(v); endfunction
    function int f_unit();    box#(UP)::item_t v;     return $bits(v); endfunction
    function int f_header();  box#(HP)::item_t v;     return $bits(v); endfunction
    function int f_expr();    box#(PX+1)::item_t v;   return $bits(v); endfunction
    function int f_derived(); box#(PY)::item_t v;     return $bits(v); endfunction
    function int f_named();   box#(.W(PX))::item_t v; return $bits(v); endfunction
    function int f_literal(); box#(3)::item_t v;      return $bits(v); endfunction
    function int f_typedef(); bx_t::item_t v;         return $bits(v); endfunction
    function int f_subclass(); sub#(PX)::item_t v;    return $bits(v); endfunction
    function int f_dims();    box#(PX)::wide_t v;     return $bits(v); endfunction
    function int f_dflt();    dbox#()::dit_t v;       return $bits(v); endfunction
    function int f_dflt_ovr(); dbox#(PY)::dit_t v;    return $bits(v); endfunction
    function int f_operand(); return $bits(box#(PY)::item_t); endfunction
    function int f_formal(box#(PX)::item_t x); return $bits(x); endfunction
    function box#(PY)::item_t f_ret(); box#(PY)::item_t r; r = '1; return r; endfunction
    function int f_queue();   box#(PX)::item_t q[$]; box#(PX)::item_t e; q.push_back(e); return $bits(q[0]); endfunction
    function int f_value();
      box#(PX)::item_t v;
      v.data = '1;
      v.tag = 4'h5;
      return int'(v.data) * 16 + int'(v.tag);
    endfunction
  endclass

  initial begin
    user u = new;
    box#(PX)::item_t in_process;
    $display("T|local|%0d|pkg|%0d|unit|%0d|header|%0d", u.f_local(), u.f_pkg(), u.f_unit(), u.f_header());
    $display("T|expr|%0d|derived|%0d|named|%0d|literal|%0d", u.f_expr(), u.f_derived(), u.f_named(), u.f_literal());
    $display("T|typedef|%0d|subclass|%0d|dims|%0d", u.f_typedef(), u.f_subclass(), u.f_dims());
    $display("T|default|%0d|default_overridden|%0d", u.f_dflt(), u.f_dflt_ovr());
    $display("T|operand|%0d|formal|%0d|return|%0d|queue|%0d", u.f_operand(), u.f_formal(in_process), $bits(u.f_ret()), u.f_queue());
    $display("T|value|%0d", u.f_value());
    $display("T|process|%0d|module_decl|%0d|%0d", $bits(in_process), $bits(decl_a), $bits(decl_b));
    $finish;
  end
endmodule
