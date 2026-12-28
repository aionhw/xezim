// IEEE 1800-2023 §6.16, §7.2, §13.5.1, §13.5.2: a `string` member of an
// unpacked-struct formal is dynamic. A store to it keeps the stored text's
// length, whatever length the member had when the formal was bound. See
// struct_formal_string_member_store.rs for the expected values.
module top;
  typedef string str_t;
  typedef struct { int kind; byte b; } other_t;   // `kind` declared int here
  typedef struct { string kind; int n; } s1_t;
  typedef struct { int n; real r; string kind; byte b; } mid_t;
  typedef struct { int a; string kind; } last_t;
  typedef struct { last_t in1; string tag; } nest_t;
  typedef struct { str_t names[2]; int k; } arr_t;

  class c;
    function string f_long(s1_t x);  x.kind = "ZZZZ"; return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
    function string f_short(s1_t x); x.kind = "Q";    return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
    function string f_empty(s1_t x); x.kind = "";     return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
    function string f_append(s1_t x); x.kind = {x.kind, "xyz"}; return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
    function string f_twice(s1_t x); x.kind = "ABCDEFGH"; x.kind = "XY"; return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
    function string f_mid(mid_t x);  x.kind = "MIDDLE"; return $sformatf("%0d:%s:%0d", x.kind.len(), x.kind, x.b); endfunction
    function string f_last(last_t x); x.kind = "LASTONE"; return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
    function string f_nest(nest_t o);
      o.in1.kind = "NESTED"; o.tag = "TAGTAG";
      return $sformatf("%0d:%s:%0d:%s", o.in1.kind.len(), o.in1.kind, o.tag.len(), o.tag);
    endfunction
    function string f_arr(arr_t x); x.names[1] = "ARRAYMEM"; return $sformatf("%0d:%s", x.names[1].len(), x.names[1]); endfunction
    function int    f_int(other_t y); y.kind = 70000; return y.kind; endfunction
    function void   f_out(output s1_t x); x.kind = "OUTPUT"; x.n = 5; endfunction
    function void   f_inout(inout s1_t x); x.kind = {x.kind, "+INOUT"}; endfunction
    function void   f_ref(ref s1_t x); x.kind = {x.kind, "+REF"}; endfunction
    task t_in(s1_t x, output string r); x.kind = "TASKIN"; r = $sformatf("%0d:%s", x.kind.len(), x.kind); endtask
  endclass

  function automatic string m_f(s1_t x); x.kind = "MODFUNC"; return $sformatf("%0d:%s", x.kind.len(), x.kind); endfunction
  function automatic void m_inout(inout s1_t x); x.kind = {x.kind, "+MI"}; endfunction
  task automatic m_t(s1_t x, output string r); x.kind = "MODTASK"; r = $sformatf("%0d:%s", x.kind.len(), x.kind); endtask

  c o;
  s1_t v;
  mid_t w;
  last_t u;
  nest_t nn;
  arr_t a;
  other_t ot;
  string r;
  int fails;

  task automatic check(string what, string got, string exp);
    if (got != exp) begin
      $display("TAG_FAIL %s: got '%s' expected '%s'", what, got, exp);
      fails++;
    end
  endtask

  initial begin
    o = new;
    // Inside a class method, for several calls, so the method also runs
    // after any warm-up.
    for (int i = 0; i < 3; i++) begin
      v.kind = "AB"; v.n = 3;
      check("longer", o.f_long(v), "4:ZZZZ");
      check("shorter", o.f_short(v), "1:Q");
      check("empty", o.f_empty(v), "0:");
      check("append", o.f_append(v), "5:ABxyz");
      check("twice", o.f_twice(v), "2:XY");
      v.kind = "I";
      check("from one char", o.f_long(v), "4:ZZZZ");
      check("caller kept", $sformatf("%0d:%s", v.kind.len(), v.kind), "1:I");
      w.n = 1; w.r = 2.0; w.kind = "m"; w.b = 7;
      check("middle member", o.f_mid(w), "6:MIDDLE:7");
      u.a = 1; u.kind = "L";
      check("last member", o.f_last(u), "7:LASTONE");
      nn.in1.a = 2; nn.in1.kind = "n"; nn.tag = "t";
      check("nested member", o.f_nest(nn), "6:NESTED:6:TAGTAG");
      a.names[0] = "p"; a.names[1] = "q";
      check("array member", o.f_arr(a), "8:ARRAYMEM");
      ot.kind = 1;
      check("int member of the same name", $sformatf("%0d", o.f_int(ot)), "70000");
      v.kind = "I"; o.t_in(v, r);
      check("task input", r, "6:TASKIN");
      v.kind = "I"; o.f_out(v);
      check("output", $sformatf("%0d:%s:%0d", v.kind.len(), v.kind, v.n), "6:OUTPUT:5");
      v.kind = "I"; o.f_inout(v);
      check("inout", $sformatf("%0d:%s", v.kind.len(), v.kind), "7:I+INOUT");
      v.kind = "I"; o.f_ref(v);
      check("ref", $sformatf("%0d:%s", v.kind.len(), v.kind), "5:I+REF");
      // Module-scope subroutines bind their struct formals the same way.
      v.kind = "I";
      check("module function", m_f(v), "7:MODFUNC");
      v.kind = "I"; m_inout(v);
      check("module inout", $sformatf("%0d:%s", v.kind.len(), v.kind), "4:I+MI");
      v.kind = "I"; m_t(v, r);
      check("module task", r, "7:MODTASK");
    end
    if (fails == 0) $display("TAG_PASS");
  end
endmodule
