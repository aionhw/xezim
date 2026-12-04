// Neighbouring shapes of a `string` member of a struct class property (IEEE 1800-2023 6.16, 21.2.1.7):
// returned, passed by value and by const ref, an associative key, `inside`, string methods, a class
// `string` property with the same leaf name, `int` and `logic [31:0]` members printed with %s (packed
// vectors print every byte), and $fdisplay/$fwrite to a file. Prints PASS or FAIL per check.
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);
module top;
  typedef struct { string name; int a; logic [31:0] w; } st_t;
  class Child;
    string name;                  // a class string property with the struct member's name
    st_t p;
  endclass
  class C;
    string name;                  // same leaf name as the struct member
    st_t p, p2;
    st_t parr[2];
    static st_t sp;
    Child ch;
    function string get(); return p.name; endfunction
    function int cnt(string s); return s.len(); endfunction
    function int cnt_ref(const ref string s); return s.len(); endfunction
    function void run();
      string g;
      int n;
      int aa[string];
      int fd;
      string line;
      p.name = "abc"; p.a = 65; p.w = 32'h4142_4344; p2.name = "abd";
      name = "own";
      `CK("m_get_returns_text", get() == "abc" && get().len() == 3)
      `CK("m_pass_by_value", cnt(p.name) == 3)
      `CK("m_pass_const_ref", cnt_ref(p.name) == 3)
      g = p.name; `CK("m_assign_out", g == "abc")
      aa[p.name] = 7; `CK("m_assoc_key", aa.exists("abc") && aa["abc"] == 7)
      `CK("m_ternary", (p.name == "abc" ? 1 : 2) == 1)
      `CK("m_inside", p.name inside {"abc", "d"})
      `CK("m_compare_method", p.name.compare("abc") == 0 && p.name.icompare("ABC") == 0)
      `CK("m_substr", p.name.substr(0, 1) == "ab")
      `CK("m_tolower", p.name.tolower() == "abc")
      `CK("m_atoi", p.name.atoi() == 0)
      `CK("m_own_prop_still_string", name == "own" && $sformatf("[%s]", name) == "[own]")
      `CK("m_leaf_name_collision", $sformatf("[%s]", p.name) == "[abc]")
      `CK("m_int_member_is_number", $sformatf("[%0d]", p.a) == "[65]")
      `CK("m_int_member_pct_s", $sformatf("[%s]", p.a) == "[   A]")
      `CK("m_logic_member_pct_s", $sformatf("[%s]", p.w) == "[ABCD]")
      `CK("m_int_compare", p.a > 5 && p.a == 65)
      p.name = {p.name, "d"};
      `CK("m_append_to_self", p.name == "abcd" && p.name.len() == 4)
      p.name = p2.name;
      `CK("m_copy_member", p.name == "abd")
      p.name = "abc";
      `CK("m_two_members_lt", p.name < p2.name)
      parr[1].name = "abc";
      `CK("m_array_elem", $sformatf("[%s]", parr[1].name) == "[abc]")
      sp.name = "abc";
      `CK("m_static_via_inst", $sformatf("[%s]", this.sp.name) == "[abc]")
      fd = $fopen("string_member_pad_neighbours.txt", "w");
      $fdisplay(fd, "[%s]", p.name);
      $fwrite(fd, "[%s]\n", p.name);
      $fclose(fd);
      fd = $fopen("string_member_pad_neighbours.txt", "r");
      void'($fgets(line, fd));
      `CK("m_fdisplay", line == "[abc]\n")
      void'($fgets(line, fd));
      `CK("m_fwrite", line == "[abc]\n")
      $fclose(fd);
    endfunction
  endclass
  C h; Child c2;
  initial begin
    h = new; h.ch = new; h.run();
    h.p.name = "abc"; h.ch.p.name = "xyz"; h.ch.name = "kid";
    `CK("o_through_handle", $sformatf("[%s]", h.p.name) == "[abc]")
    `CK("o_child_struct", $sformatf("[%s]", h.ch.p.name) == "[xyz]")
    `CK("o_child_string_prop", $sformatf("[%s]", h.ch.name) == "[kid]")
    `CK("o_get", h.get() == "abc")
    `CK("o_int_member_pct_s", $sformatf("[%s]", h.p.a) == "[   A]")
    $finish;
  end
endmodule
