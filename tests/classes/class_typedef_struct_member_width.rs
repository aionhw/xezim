//! IEEE 1800-2023 §6.18, §7.2.1, §8.25 (#1753): packed struct and union
//! typedefs of a class whose members name other typedefs of the class (or of
//! an ancestor via `extends`, including aliases, packed arrays, vector
//! typedefs, anonymous nested structs, signed members and class-body constants)
//! take the width and member layout of the executing object's specialization.

#[test]
fn class_typedef_struct_members_follow_the_specialization() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let src = r#"
module top;
  class box #(int W = 8);
    localparam int N = W * 2;
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef item_t alias_t;
    typedef struct packed { item_t inner; logic [N-1:0] wide; } outer_t;
    typedef struct packed { alias_t inner; logic [1:0] k; } viaalias_t;
    typedef struct packed { outer_t o; item_t i; } deep_t;
    typedef struct packed { item_t [1:0] pair; logic z; } arr_t;
    typedef union packed { item_t a; logic [W+3:0] b; } un_t;
    typedef struct packed { un_t u; logic y; } suwrap_t;
    outer_t prop;
    function int bits_outer(); outer_t v; return $bits(v); endfunction
    function int bits_viaalias(); viaalias_t v; return $bits(v); endfunction
    function int bits_deep(); deep_t v; return $bits(v); endfunction
    function int bits_arr(); arr_t v; return $bits(v); endfunction
    function int bits_un(); suwrap_t v; return $bits(v); endfunction
    function int bits_prop(); return $bits(prop); endfunction
    function int inner_data(); outer_t v; v.inner.data = '1; v.inner.tag = 0; v.wide = 0; return int'(v.inner.data); endfunction
    function int inner_tag(); outer_t v; v = '0; v.inner.tag = 4'hA; return int'(v.inner.tag); endfunction
    function int wide_val(); outer_t v; v = '0; v.wide = '1; return int'(v.wide); endfunction
    function int deep_data(); deep_t v; v = '0; v.o.inner.data = '1; return int'(v.o.inner.data); endfunction
    function int deep_i(); deep_t v; v = '0; v.i.data = '1; return int'(v.i.data); endfunction
    function int alias_data(); viaalias_t v; v = '0; v.inner.data = '1; return int'(v.inner.data); endfunction
    function int whole(); outer_t v; v = '1; return int'(v.inner.data) + int'(v.wide); endfunction
    static function int static_bits(); outer_t v; return $bits(v); endfunction
    function outer_t make(); outer_t v; v = '0; v.inner.data = '1; return v; endfunction
    function int ret_data(); outer_t r; r = make(); return int'(r.inner.data); endfunction
    function int formal_data(outer_t x); return int'(x.inner.data); endfunction
    function int call_formal(); outer_t v; v = '0; v.inner.data = '1; return formal_data(v); endfunction
  endclass
  class sub #(int W = 8) extends box #(W);
    typedef struct packed { item_t inner; logic [2:0] s; } own_t;
    function int sub_bits(); own_t v; return $bits(v); endfunction
    function int sub_data(); own_t v; v = '0; v.inner.data = '1; return int'(v.inner.data); endfunction
    function int sub_outer_bits(); outer_t v; return $bits(v); endfunction
  endclass

  class ca #(int W = 4);
    typedef struct packed { logic [W-1:0] d; logic [1:0] t; } item_t;
    typedef struct packed { item_t i; logic [2:0] x; } outer_t;
    function int bits_outer(); outer_t v; return $bits(v); endfunction
    function int read_d(); outer_t v; v = '0; v.i.d = '1; return int'(v.i.d); endfunction
  endclass
  class cb #(int W = 9);
    typedef struct packed { logic [3:0] t; logic [W-1:0] d; } item_t;
    typedef struct packed { logic [1:0] y; item_t i; } outer_t;
    function int bits_outer(); outer_t v; return $bits(v); endfunction
    function int read_d(); outer_t v; v = '0; v.i.d = '1; return int'(v.i.d); endfunction
    function int read_t(); outer_t v; v = '0; v.i.t = 4'hA; return int'(v.i.t); endfunction
  endclass
  class cv #(int W = 6);
    typedef logic [W-1:0] word_t;
    typedef struct packed { word_t a; word_t [1:0] b; logic c; } vs_t;
    typedef struct packed { logic signed [W-1:0] s; logic z; } sg_t;
    typedef struct packed { sg_t m; logic q; } sgo_t;
    function int bits_vs(); vs_t v; return $bits(v); endfunction
    function int a_val(); vs_t v; v = '0; v.a = '1; return int'(v.a); endfunction
    function int signed_val(); sgo_t v; v = '0; v.m.s = '1; return int'(v.m.s); endfunction
  endclass
  class cn #(int W = 5);
    typedef struct packed { logic [W-1:0] d; } leaf_t;
    typedef struct packed { struct packed { leaf_t l; logic e; } mid; logic f; } top_t;
    function int bits_top(); top_t v; return $bits(v); endfunction
    function int leaf_val(); top_t v; v = '0; v.mid.l.d = '1; return int'(v.mid.l.d); endfunction
  endclass
  class cc;
    localparam int N = 7;
    typedef struct packed { logic [N-1:0] d; } leaf_t;
    typedef struct packed { leaf_t l; logic [1:0] k; } box_t;
    function int bits_box(); box_t v; return $bits(v); endfunction
  endclass
  class cd extends cc;
    typedef struct packed { box_t b; logic z; } own_t;
    function int bits_own(); own_t v; return $bits(v); endfunction
    function int own_val(); own_t v; v = '0; v.b.l.d = '1; return int'(v.b.l.d); endfunction
  endclass
  class pb #(int W = 8);
    typedef struct packed { logic [W-1:0] d; } leaf_t;
  endclass
  class pd #(int V = 3) extends pb #(V * 2);
    typedef struct packed { leaf_t l; logic [1:0] k; } own_t;
    function int bits_own(); own_t v; return $bits(v); endfunction
    function int own_val(); own_t v; v = '0; v.l.d = '1; return int'(v.l.d); endfunction
  endclass

  int fails = 0;
  task automatic check(string what, int got, int expected);
    if (got === expected) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s got=%0d expected=%0d", what, got, expected);
    end
  endtask

  initial begin
    box #(12) b = new; box #(5) c = new; sub #(6) s = new;
    ca #(10) xa = new; cb #(3) xb = new; cv #(5) xc = new; cn #(7) xn = new;
    cc xk = new; cd xd = new; pd #(4) xp = new;
    check("W12 outer bits", b.bits_outer(), 40);
    check("W5 outer bits", c.bits_outer(), 9+10);
    check("W12 viaalias bits", b.bits_viaalias(), 16+2);
    check("W12 deep bits", b.bits_deep(), 40+16);
    check("W12 arr bits", b.bits_arr(), 32+1);
    check("W12 union struct bits", b.bits_un(), 16+1);
    check("W12 prop bits", b.bits_prop(), 40);
    check("W12 inner data", b.inner_data(), 4095);
    check("W5 inner data", c.inner_data(), 31);
    check("W12 inner tag", b.inner_tag(), 10);
    check("W12 wide", b.wide_val(), 16777215);
    check("W12 deep data", b.deep_data(), 4095);
    check("W12 deep i", b.deep_i(), 4095);
    check("W12 alias data", b.alias_data(), 4095);
    check("W12 whole", b.whole(), 4095+16777215);
    check("static bits through box#(12)", box#(12)::static_bits(), 40);
    check("W12 return data", b.ret_data(), 4095);
    check("W12 formal data", b.call_formal(), 4095);
    check("sub W6 own bits", s.sub_bits(), 10+3);
    check("sub W6 own data", s.sub_data(), 63);
    check("sub W6 outer bits", s.sub_outer_bits(), 10+12);
    check("same names class a bits", xa.bits_outer(), (10+2)+3);
    check("same names class a data", xa.read_d(), 1023);
    check("same names class b bits", xb.bits_outer(), 2+(4+3));
    check("same names class b data", xb.read_d(), 7);
    check("same names class b tag", xb.read_t(), 10);
    check("vector typedef member bits", xc.bits_vs(), 5+10+1);
    check("vector typedef member", xc.a_val(), 31);
    check("signed vector member in nested struct", xc.signed_val(), -1);
    check("anonymous struct member bits", xn.bits_top(), 7+1+1);
    check("anonymous struct member data", xn.leaf_val(), 127);
    check("class constant, no parameter", xk.bits_box(), 9);
    check("derived class names base typedefs", xd.bits_own(), 7+2+1);
    check("derived class data", xd.own_val(), 127);
    check("derived with own parameter name", xp.bits_own(), 8+2);
    check("derived with own parameter name data", xp.own_val(), 255);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    let passes = lines.iter().filter(|l| l.starts_with("PASS")).count();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert_eq!(passes, 36, "expected 36 PASS lines, got {passes}: {lines:?}");
}
