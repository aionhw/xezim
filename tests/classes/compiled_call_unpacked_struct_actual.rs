//! §13.5.1, §7.2: an unpacked struct is passed by value as a whole. A
//! compiled call passes each actual as one register, which no unpacked struct
//! fits, so the callee read its members as zeros and empty arrays (#3133).
//! Covers members of each kind, a call result and a local as the actual, and
//! free functions, methods and static methods, with a struct typedef of the
//! class, of its base and of the module. Each check has the value
//! that §13.5.1 gives.

use xezim::simulate;

const SRC: &str = r#"
module top;
  typedef struct { int n; int m; } flat_t;
  typedef flat_t alias_t;
  typedef struct packed { int n; int m; } packed_t;
  typedef struct { int n; int d[]; } dyn_t;
  typedef struct { int n; int q[$]; } queue_t;
  typedef struct { int n; string s; } str_t;
  typedef struct { int n; int f[4]; } fixed_t;

  function automatic flat_t mk(int n);
    flat_t t; t.n = n; t.m = n + 1; return t;
  endfunction
  function automatic packed_t mk_packed(int n);
    packed_t t; t.n = n; t.m = n + 1; return t;
  endfunction
  function automatic dyn_t mk_dyn(int n);
    dyn_t t; t.n = n; t.d = new[n]; return t;
  endfunction
  function automatic queue_t mk_queue(int n);
    queue_t t; int e[$];
    for (int i = 0; i < n; i++) e.push_back(i);
    t.n = n; t.q = e; return t;
  endfunction
  function automatic str_t mk_str(int n);
    str_t t; t.n = n; t.s = "abcd"; return t;
  endfunction
  function automatic fixed_t mk_fixed(int n);
    fixed_t t; t.n = n; t.f[3] = n; return t;
  endfunction

  function automatic int get(flat_t a); return a.n * 100 + a.m; endfunction
  function automatic int get_alias(int k, alias_t a); return k + a.m; endfunction
  function automatic int get_packed(packed_t a); return a.n * 100 + a.m; endfunction
  function automatic int get_dyn(dyn_t a); return a.n * 100 + a.d.size(); endfunction
  function automatic int get_queue(queue_t a); return a.n * 100 + a.q.size(); endfunction
  function automatic int get_str(str_t a); return a.n * 100 + a.s.len(); endfunction
  function automatic int get_fixed(fixed_t a); return a.n * 100 + a.f[3]; endfunction

  function automatic int nested(int n); return get(mk(n)); endfunction
  function automatic int from_local(int n);
    flat_t t; t = mk(n); return get(t);
  endfunction
  function automatic int alias_f(int n); return get_alias(1, mk(n)); endfunction
  function automatic int packed_f(int n); return get_packed(mk_packed(n)); endfunction
  function automatic int dyn_f(int n); return get_dyn(mk_dyn(n)); endfunction
  function automatic int queue_f(int n); return get_queue(mk_queue(n)); endfunction
  function automatic int str_f(int n); return get_str(mk_str(n)); endfunction
  function automatic int fixed_f(int n); return get_fixed(mk_fixed(n)); endfunction

  class base_t;
    typedef struct { int a; int b; } own_t;
    function own_t mk_own(int n); own_t t; t.a = n; t.b = n + 1; return t; endfunction
    function int get_own(own_t x); return x.a * 100 + x.b; endfunction
    function int own(int n); return get_own(mk_own(n)); endfunction
    function int get_m(flat_t a); return a.n * 100 + a.m; endfunction
    static function int get_s(flat_t a); return a.n * 100 + a.m; endfunction
  endclass
  class der_t extends base_t;
    function int get_inherited(own_t x); return x.a * 100 + x.b; endfunction
    function int inherited(int n); return get_inherited(mk_own(n)); endfunction
    function int method(int n); return get_m(mk(n)); endfunction
    function int through_this(int n); return this.get_m(mk(n)); endfunction
    function int through_super(int n); return super.get_m(mk(n)); endfunction
    function int static_m(int n); return base_t::get_s(mk(n)); endfunction
    function int free_f(int n); return get(mk(n)); endfunction
  endclass

  der_t d = new;
  int bad = 0;
  function automatic void check(string what, int call, int got, int want);
    if (got != want) begin
      bad++;
      $display("T|%s call %0d: %0d, not %0d", what, call, got, want);
    end
  endfunction

  initial begin
    for (int i = 1; i <= 40; i++) begin
      check("nested", i, nested(4), 405);
      check("local", i, from_local(4), 405);
      check("alias", i, alias_f(4), 6);
      check("packed", i, packed_f(4), 405);
      check("dynamic array", i, dyn_f(4), 404);
      check("queue", i, queue_f(4), 404);
      check("string", i, str_f(4), 404);
      check("fixed array", i, fixed_f(4), 404);
      check("own typedef", i, d.own(4), 405);
      check("inherited typedef", i, d.inherited(4), 405);
      check("method", i, d.method(4), 405);
      check("this", i, d.through_this(4), 405);
      check("super", i, d.through_super(4), 405);
      check("static", i, d.static_m(4), 405);
      check("free from method", i, d.free_f(4), 405);
    end
    $display("T|bad=%0d", bad);
    $finish;
  end
endmodule
"#;

#[test]
fn compiled_call_binds_unpacked_struct_actuals_whole() {
    let _ = super::compiled_method_test_env::policies(&[("1", "0"), ("1", "32"), ("0", "0")]);
    let sim = simulate(SRC, 1_000).expect("simulate failed");
    let out: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|m| m.starts_with("T|"))
        .collect();
    assert_eq!(out, ["T|bad=0"]);
}
