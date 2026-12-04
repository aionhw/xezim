// A `string` member of a struct property of a parameterized class: a value-parameter class, a type-parameter
// class, a class derived from a specialization, a typedef of a specialization (IEEE 1800-2023 6.16, 21.2.1.7, 8.25).
// Prints PASS or FAIL per check.
`define SHAPE(TAG, E, WANT) \
  begin string g1; g1 = $sformatf("[%s]", E); \
    if (g1 == {"[", WANT, "]"}) $display("PASS %s", TAG); else $display("FAIL %s len=%0d", TAG, g1.len()); end
module top;
  typedef struct { string name; int a; } st_t;
  class PW #(int W = 4);
    st_t p;
    function void run();
      p.name = "abc";
      `SHAPE("pw_bare", p.name, "abc")
      `SHAPE("pw_this", this.p.name, "abc")
    endfunction
  endclass
  class PT #(type T = st_t);
    T p;
    function void run();
      p.name = "abc";
      `SHAPE("pt_bare", p.name, "abc")
      `SHAPE("pt_this", this.p.name, "abc")
    endfunction
  endclass
  class D extends PW#(8);
    function void run_d();
      `SHAPE("pw_derived_bare", p.name, "abc")
    endfunction
  endclass
  typedef PW#(8) pw8_t;
  PW#(8) hw; pw8_t ht; PT#(st_t) hp; D hd; PW hdef;
  initial begin
    hw = new; hw.run();
    `SHAPE("pw_through_handle", hw.p.name, "abc")
    ht = new; ht.p.name = "abc";
    `SHAPE("pw_through_typedef_handle", ht.p.name, "abc")
    hdef = new; hdef.p.name = "abc";
    `SHAPE("pw_default_spec_handle", hdef.p.name, "abc")
    hd = new; hd.p.name = "abc"; hd.run_d();
    `SHAPE("pw_derived_handle", hd.p.name, "abc")
    hp = new; hp.run();
    `SHAPE("pt_through_handle", hp.p.name, "abc")
    $finish;
  end
endmodule
