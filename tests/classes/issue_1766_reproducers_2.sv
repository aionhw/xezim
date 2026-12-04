// A `string` member of a struct reached through a class property, used as a string by operators, methods and
// $sformatf, in a method of the class and from outside (IEEE 1800-2023 6.16, 11.4.12.2, 21.2.1.7).
// Prints PASS or FAIL per check.
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);
module top;
  typedef struct { string name; string val; int a; } st_t;
  class C;
    st_t p;
    st_t q;
    string str;
    function void init();
      p.name = "abc"; p.val = "b"; p.a = 1;
      q.name = "abd"; q.val = "abc";
    endfunction
    function void run();
      string g;
      for (int i = 0; i < 2; i++) begin
        g = {"[", p.name, "]"};
        `CK("concat_len", g.len() == 5)
        `CK("concat_val", g == "[abc]")
        `CK("eq_literal", p.name == "abc")
        `CK("ne_literal", p.name != "abd")
        `CK("lt_member", p.name < q.name)
        `CK("lt_shorter_longer", p.val > p.name)          // "b" > "abc" lexicographically
        `CK("lt_member_vs_literal", p.name < "abd")
        `CK("len_method", p.name.len() == 3)
        `CK("upper_method", p.name.toupper() == "ABC")
        `CK("substr_method", p.name.substr(1, 2) == "bc")
        g = p.name;
        `CK("assign_to_string", g.len() == 3 && g == "abc")
        `CK("sformatf_concat", $sformatf("%s%s", p.name, p.val) == "abcb")
        `CK("replicate_free_concat2", {p.name, p.val} == "abcb")
        g = {p.name, p.val}; `CK("two_members_concat_len", g.len() == 4)
        `CK("index_char", p.name[1] == "b")
        `CK("compare_member_member", p.name == q.val)
      end
    endfunction
  endclass
  C h;
  initial begin
    string g;
    h = new; h.init();
    h.run();
    // from outside
    g = {"[", h.p.name, "]"};
    `CK("o_concat_len", g.len() == 5)
    `CK("o_eq_literal", h.p.name == "abc")
    `CK("o_lt_member", h.p.name < h.q.name)
    `CK("o_lt_shorter_longer", h.p.val > h.p.name)
    `CK("o_len_method", h.p.name.len() == 3)
    `CK("o_compare_member_member", h.p.name == h.q.val)
    g = h.p.name;
    `CK("o_assign_to_string", g.len() == 3 && g == "abc")
    $finish;
  end
endmodule
