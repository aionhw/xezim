//! Parameterized class specialization caching & runtime parser elimination:
//! 1. `fold_const_spec_text` evaluates constant specialization expressions
//!    without invoking the runtime SV Lexer/Parser.
//! 2. `canonicalize_spec_sig` hits `spec_sig_cache` inside class methods
//!    (keyed by active lexical specialization context), so repeated calls
//!    across loop iterations scale with unique specs/contexts, not iterations.
//! 3. Method compilation shares `class_handle_member_types_cache` by `Rc`
//!    without deep-cloning the design-wide nested map.

fn spec_design(iters: usize) -> String {
    format!(
        r#"
package cfg_pkg;
  parameter int K = 5;
endpackage

class item #(int H = 1, int D = 2);
  static int cnt = 0;
  static function int get();
    cnt++;
    return H * 1000 + D;
  endfunction
endclass

class outer #(int H = 999);
  static function int take(int v);
    return H * 10 + v;
  endfunction
endclass

class base_c #(type T = int, int W = 5);
  T obj;
  typedef item #(W, W + 1) b_item_t;
  function new(T o);
    obj = o;
  endfunction
  virtual function int compute();
    return W * 100 + item #(W, 7)::get() + b_item_t::get();
  endfunction
endclass

class plain_a extends base_c #(int, 11);
  function new(int o);
    super.new(o);
  endfunction
endclass

class plain_b extends base_c #(int, 22);
  function new(int o);
    super.new(o);
  endfunction
endclass

class seq #(int H = 10, int D = 20, type T = int) extends base_c #(T, H);
  typedef item #(H, D) my_it_t;
  T prop_t;
  function new(T v);
    super.new(v);
    prop_t = v;
  endfunction
  function int step();
    int r1, r2, r3, r4;
    r1 = item #(H, D)::get();
    r2 = my_it_t::get();
    r3 = outer #(7)::take(item #(H, D)::get());
    r4 = item #(-2 ** 2, 'h1f + 8'sd2)::get()
       + item #(cfg_pkg::K * 2 + 1, (~&4'b1111) + 9)::get();
    return r1 + r2 + r3 + r4 + compute();
  endfunction
  static function int static_check();
    return item #(H, D)::get();
  endfunction
endclass

class payload;
  int v;
  function new(int x);
    v = x;
  endfunction
endclass

module top;
  seq #(4, 8, payload) s1;
  seq #(10, 20, payload) s2;
  plain_a pa;
  plain_b pb;
  int t1 = 0, t2 = 0, ta = 0, tb = 0, st = 0;
  initial begin
    payload p1 = new(13);
    payload p2 = new(4);
    s1 = new(p1);
    s2 = new(p2);
    pa = new(3);
    pb = new(4);
    for (int i = 0; i < {iters}; i++) begin
      t1 += s1.step();
      t2 += s2.step();
      ta += pa.compute();
      tb += pb.compute();
    end
    st = seq #(4, 8, payload)::static_check() + seq #(10, 20, payload)::static_check();
    $display("SPEC_CACHE t1=%0d t2=%0d ta=%0d tb=%0d st=%0d p1=%0d p2=%0d",
             t1, t2, ta, tb, st, s1.prop_t.v, s2.prop_t.v);
    $display("SPEC_CNT i4_8=%0d i10_20=%0d i11_12=%0d i22_23=%0d neg=%0d pkg=%0d",
             item #(4, 8)::cnt, item #(10, 20)::cnt,
             item #(11, 12)::cnt, item #(22, 23)::cnt,
             item #(4, 33)::cnt, item #(11, 9)::cnt);
  end
endmodule
"#
    )
}

#[test]
fn parameterized_class_spec_caching_scales_with_specs_not_calls() {
    let sim_small = xezim::simulate(&spec_design(5), 10).expect("simulate small spec loop");
    let sim_large = xezim::simulate(&spec_design(100), 10).expect("simulate large spec loop");

    let out_small: Vec<&str> = sim_small.output.iter().map(|o| o.message.as_str()).collect();
    let out_large: Vec<&str> = sim_large.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        out_small.contains(&"SPEC_CACHE t1=177740 t2=330950 ta=115595 tb=231150 st=14028 p1=13 p2=4"),
        "small output mismatch: {out_small:?}"
    );
    assert!(
        out_small.contains(&"SPEC_CNT i4_8=16 i10_20=16 i11_12=5 i22_23=5 neg=10 pkg=10"),
        "small counts mismatch: {out_small:?}"
    );
    assert!(
        out_large.contains(&"SPEC_CACHE t1=3554800 t2=6619000 ta=2311900 tb=4623000 st=14028 p1=13 p2=4"),
        "large output mismatch: {out_large:?}"
    );
    assert!(
        out_large.contains(&"SPEC_CNT i4_8=301 i10_20=301 i11_12=100 i22_23=100 neg=200 pkg=200"),
        "large counts mismatch: {out_large:?}"
    );

    let (lex_small, sig_small, clone_small) = sim_small.spec_opt_work_counters();
    let (lex_large, sig_large, clone_large) = sim_large.spec_opt_work_counters();
    assert_eq!(lex_small, 0, "runtime Lexer/Parser must not be invoked");
    assert_eq!(lex_large, 0, "runtime Lexer/Parser must not be invoked");
    assert_eq!(clone_small, 0, "design-wide handle_member_types must not be cloned");
    assert_eq!(clone_large, 0, "design-wide handle_member_types must not be cloned");
    assert!(sig_small > 0, "sanity: spec canonicalization ran");
    // At the default tier (32 calls), compiled methods may visit extra
    // lexical specialization contexts once. Check that the cache stops
    // growing within each tier, keeping the exact output checks above.
    for (iters, expected) in [(3, sig_small), (50, sig_large)] {
        let sim = xezim::simulate(&spec_design(iters), 10).expect("simulate spec cache probe");
        assert_eq!(
            sim.spec_opt_work_counters(),
            (0, expected, 0),
            "specialization work must stay constant within a tier ({iters} iterations)"
        );
    }
}
