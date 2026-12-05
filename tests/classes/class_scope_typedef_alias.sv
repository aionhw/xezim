// §6.18, §8.25, §8.25.1 (aionhw/xezim#1768): a class typedef declared as
// another typedef of the class, named through a specialization, is as wide as
// that typedef under the specialization's arguments. A struct is W bits of
// data plus a 4-bit tag.
module top;
  localparam int PX = 5;
  localparam int PY = 6;

  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef item_t alias_t;
    typedef alias_t alias2_t;
    typedef item_t [1:0] pair_t;
    typedef alias_t [2:0] triple_t;
    typedef item_t alias_u [2];
    typedef logic [W-1:0] vec_t;
    typedef vec_t vec_alias_t;
    typedef vec_t [W-1:0] vec_sq_t;
    typedef enum logic [W-1:0] { A, B } en_t;
    typedef en_t en_alias_t;
  endclass

  class derived #(int V = 6) extends box#(V);
    typedef item_t d_alias_t;
  endclass

  class user;
    function int f_struct();   box#(PY)::alias_t v;     return $bits(v); endfunction
    function int f_alias2();   box#(PX)::alias2_t v;    return $bits(v); endfunction
    function int f_pair();     box#(PX)::pair_t v;      return $bits(v); endfunction
    function int f_triple();   box#(PY)::triple_t v;    return $bits(v); endfunction
    function int f_unpacked(); box#(PX)::alias_u v;     return $bits(v); endfunction
    function int f_vec();      box#(PX)::vec_alias_t v; return $bits(v); endfunction
    function int f_vec_sq();   box#(PX)::vec_sq_t v;    return $bits(v); endfunction
    function int f_enum();     box#(PX)::en_alias_t v;  return $bits(v); endfunction
    function int f_derived();  derived#(PY)::d_alias_t v; return $bits(v); endfunction
    function int f_operand();  return $bits(box#(PY)::alias_t); endfunction
    function int f_literal();  box#(7)::alias_t v;      return $bits(v); endfunction
    function int f_default();  box#()::alias_t v;       return $bits(v); endfunction
    function int f_formal(box#(PY)::alias_t x); return $bits(x); endfunction
    function int f_value();
      box#(PX)::alias_t v;
      v.data = '1;
      v.tag = 4'h5;
      return int'(v.data) * 16 + int'(v.tag);
    endfunction
  endclass

  box#(PY)::alias_t  m_alias;
  box#(PX)::alias2_t m_alias2;
  box#(PX)::pair_t   m_pair;

  initial begin
    user u;
    box#(PY)::alias_t p_alias;
    u = new;
    $display("T|struct|%0d|alias2|%0d|pair|%0d|triple|%0d|unpacked|%0d", u.f_struct(), u.f_alias2(), u.f_pair(), u.f_triple(), u.f_unpacked());
    $display("T|vec|%0d|vec_sq|%0d|enum|%0d|derived|%0d", u.f_vec(), u.f_vec_sq(), u.f_enum(), u.f_derived());
    $display("T|operand|%0d|literal|%0d|default|%0d|formal|%0d", u.f_operand(), u.f_literal(), u.f_default(), u.f_formal(p_alias));
    $display("T|value|%0d", u.f_value());
    $display("T|module|%0d|%0d|%0d|process|%0d", $bits(m_alias), $bits(m_alias2), $bits(m_pair), $bits(p_alias));
    $finish;
  end
endmodule
