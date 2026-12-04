// Synthetic reproducer: `%s` of a `string` member of an unpacked struct.
// IEEE 1800-2023 6.16 (a string holds exactly its characters, length = len())
// and 21.2.1.7 (`%s` prints the string argument as characters).
// Each SHAPE prints one PASS or FAIL line: the text taken through $sformatf with %s and with %0s must be
// exactly "[<want>]". The module-level and subroutine shapes are controls; the class shapes are the bug.
`define SHAPE(TAG, E, WANT) \
  begin \
    string g1, g2; \
    g1 = $sformatf("[%s]", E); \
    g2 = $sformatf("[%0s]", E); \
    if (g1 == {"[", WANT, "]"} && g2 == {"[", WANT, "]"}) $display("PASS %s", TAG); \
    else $display("FAIL %s len=%0d/%0d want=%0d", TAG, g1.len(), g2.len(), $bits(WANT)/8 + 2); \
  end

package pk;
  typedef struct { string name; int a; } pst_t;
  pst_t pv;
endpackage

module top;
  typedef struct { string name; int a; } st_t;
  typedef struct { string name; string val; int level; } row_t;
  typedef struct { st_t in; int z; } outer_t;
  typedef struct { int a; string name; } st_rev_t;   // string member not first

  st_t s, s2, z, arr[3], da[], aa[int], sa[string];
  st_t q[$];
  row_t r;
  outer_t o;
  st_rev_t rv;
  string str;
  int idx;
  pk::pst_t pp;

  // ---------------------------------------------------------------- classes
  class C;
    st_t p;
    st_t parr[2];
    st_t pq[$];
    static st_t sp;
    function void run_in_method();
      for (int i = 0; i < 3; i++) begin
        `SHAPE("c_prop_in_method", p.name, "abc")
        `SHAPE("c_this_prop_in_method", this.p.name, "abc")
      end
    endfunction
    function void run_array_in_method();
      parr[1].name = "abc";
      for (int i = 0; i < 3; i++) begin
        `SHAPE("c_array_prop_in_method", parr[1].name, "abc")
      end
    endfunction
    function void run_local();
      st_t l;
      l.name = "abc";
      for (int i = 0; i < 3; i++) begin
        `SHAPE("c_method_local", l.name, "abc")
      end
    endfunction
    function void run_static();
      sp.name = "abc";
      for (int i = 0; i < 3; i++) begin
        `SHAPE("c_static_prop", sp.name, "abc")
      end
    endfunction
    function void run_queue();
      st_t e;
      e.name = "abc";
      pq.push_back(e);
      for (int i = 0; i < 3; i++) begin
        `SHAPE("c_queue_prop", pq[0].name, "abc")
      end
    endfunction
  endclass

  class D extends C;
    function void run_derived();
      for (int i = 0; i < 3; i++) begin
        `SHAPE("c_derived_sees_base_prop", p.name, "abc")
      end
    endfunction
  endclass

  class PC #(type T = st_t);
    T p;
    function void run();
      p.name = "abc";
      `SHAPE("c_param_type_prop", p.name, "abc")
    endfunction
  endclass

  C h;
  D hd;
  PC#(st_t) hp;

  // ------------------------------------------------------ subroutines
  function automatic void f_local();
    st_t l;
    l.name = "abc";
    `SHAPE("fn_local", l.name, "abc")
  endfunction
  function automatic void f_formal(st_t x);
    `SHAPE("fn_formal", x.name, "abc")
  endfunction
  function automatic st_t f_ret();
    st_t l;
    l.name = "abc";
    return l;
  endfunction
  task automatic t_local();
    st_t l;
    l.name = "abc";
    `SHAPE("task_local", l.name, "abc")
  endtask

  initial begin
    // ---------------------------------------------------- module level
    s.name = "abc"; s.a = 1;
    `SHAPE("m_var", s.name, "abc")
    s2 = s;
    `SHAPE("m_var_copy", s2.name, "abc")
    arr[1].name = "abc";
    `SHAPE("m_fixed_array_elem", arr[1].name, "abc")
    idx = 1;
    `SHAPE("m_fixed_array_var_idx", arr[idx].name, "abc")
    da = new[2]; da[1].name = "abc";
    `SHAPE("m_dyn_array_elem", da[1].name, "abc")
    q.push_back('{name: "abc", a: 7});
    `SHAPE("m_queue_elem", q[0].name, "abc")
    aa[5].name = "abc";
    `SHAPE("m_assoc_elem", aa[5].name, "abc")
    sa["k"].name = "abc";
    `SHAPE("m_assoc_string_key_elem", sa["k"].name, "abc")
    o.in.name = "abc";
    `SHAPE("m_nested_struct", o.in.name, "abc")
    r.name = "abc"; r.val = "def"; r.level = 3;
    `SHAPE("m_two_string_members_name", r.name, "abc")
    `SHAPE("m_two_string_members_val", r.val, "def")
    rv.name = "abc"; rv.a = 2;
    `SHAPE("m_string_member_not_first", rv.name, "abc")
    s = '{name: "abc", a: 9};
    `SHAPE("m_assignment_pattern", s.name, "abc")
    str = "abc"; s.name = str;
    `SHAPE("m_from_string_var", s.name, "abc")
    s.name = {"ab", "c"};
    `SHAPE("m_from_concat", s.name, "abc")
    s.name = "";
    `SHAPE("m_empty", s.name, "")
    `SHAPE("m_never_written", z.name, "")
    s.name = "abc  ";
    `SHAPE("m_trailing_blanks_kept", s.name, "abc  ")
    s.name = "  abc";
    `SHAPE("m_leading_blanks_kept", s.name, "  abc")
    s.name = "abcdefghijklmnopqrst";
    `SHAPE("m_20_chars", s.name, "abcdefghijklmnopqrst")
    s.name = "a";
    `SHAPE("m_1_char", s.name, "a")
    pk::pv.name = "abc";
    `SHAPE("m_package_var", pk::pv.name, "abc")
    pp.name = "abc";
    `SHAPE("m_package_type", pp.name, "abc")

    // ------------------------------------------------------ subroutines
    f_local();
    s.name = "abc"; f_formal(s);
    t_local();
    begin st_t l; l = f_ret(); `SHAPE("m_function_return", l.name, "abc") end
    begin st_t l; l.name = "abc"; `SHAPE("m_block_local", l.name, "abc") end

    // ----------------------------------------------------------- classes
    h = new; h.p.name = "abc";
    `SHAPE("c_prop_from_outside", h.p.name, "abc")
    h.run_in_method();
    h.run_array_in_method();
    h.run_local();
    h.run_static();
    h.run_queue();
    `SHAPE("c_static_prop_via_class", C::sp.name, "abc")
    hd = new; hd.p.name = "abc"; hd.run_derived();
    hp = new; hp.run();

    // ------------------------------------------- other consumers of the text
    s.name = "abc";
    begin string g; $sformat(g, "%s", s.name);
      if (g == "abc") $display("PASS sformat_task"); else $display("FAIL sformat_task len=%0d", g.len()); end
    begin string g; $swrite(g, "[", s.name, "]");
      if (g == "[abc]") $display("PASS swrite_bare_args"); else $display("FAIL swrite_bare_args len=%0d", g.len()); end
    begin string g; g = {"[", s.name, "]"};
      if (g == "[abc]") $display("PASS concat_member"); else $display("FAIL concat_member len=%0d", g.len()); end
    str = s.name;
    `SHAPE("control_string_copied_out", str, "abc")
    $finish;
  end
endmodule
