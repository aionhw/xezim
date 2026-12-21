//! A bare parameterized-class scope (`db::exists(...)`) binds the default
//! specialization when every class parameter has a default, resolving
//! exactly like `db#()::exists(...)` — same static storage, same
//! parameter bindings. This is a deliberate compatibility divergence:
//! §8.25.1 forbids the bare form outside the class's own declaration even
//! when every parameter has a default (its example makes `C::p` illegal
//! and `C#()::p` legal), but widely used library code writes
//! `uvm_config_db::exists(...)` anyway. A parameter without a default
//! still requires an explicit `#(...)` list before `::`.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("expected success, got: {e}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn bare_scope_static_method_type_param_default() {
    let src = r#"
class db #(type T = int);
  static function bit exists(int v); return v > 0; endfunction
endclass
module top;
  initial $display("exists=%0d %0d", db::exists(1), db::exists(0));
endmodule
"#;
    assert!(lines(src).contains(&"exists=1 0".to_string()));
}

#[test]
fn bare_scope_member_typedef_and_parameter_read_defaults() {
    // Static member, nested typedef width, cast, and the parameter itself
    // all read through the default specialization (W = 4), and share its
    // static storage with the explicit `db#()::` spelling.
    let src = r#"
class db #(int W = 4);
  static int k = 7;
  typedef logic [W-1:0] T;
endclass
module top;
  initial begin
    db::T v = '1;
    db::k = 9;
    $display("k=%0d v=%0d bits=%0d W=%0d cast=%0d",
             db#()::k, v, $bits(v), db::W, db::T'(5));
  end
endmodule
"#;
    assert!(lines(src).contains(&"k=9 v=15 bits=4 W=4 cast=5".to_string()));
}

#[test]
fn bare_scope_foreach_static_array() {
    let src = r#"
class db #(type T = int);
  static T arr[3] = '{1, 2, 3};
endclass
module top;
  initial foreach (db::arr[i]) $display("arr=%0d", db::arr[i]);
endmodule
"#;
    assert_eq!(lines(src), vec!["arr=1", "arr=2", "arr=3"]);
}

#[test]
fn bare_scope_package_qualified_defaults() {
    let src = r#"
package p;
  class db #(type T = int);
    static function bit exists(int v); return v > 0; endfunction
  endclass
endpackage
module top;
  initial $display("exists=%0d", p::db::exists(1));
endmodule
"#;
    assert!(lines(src).contains(&"exists=1".to_string()));
}

#[test]
fn bare_scope_without_default_still_rejected() {
    // No default for T (resp. W): there is no default specialization for
    // the bare name to denote, so `#(...)` is required before `::`.
    for src in [
        "class db #(type T); static function bit exists(int v); return v>0; endfunction endclass \
         module top; initial $display(\"%0d\", db::exists(1)); endmodule",
        "class db #(int W); typedef logic [W-1:0] T; endclass \
         module top; db::T x; endmodule",
        "class db #(int W = 4, type T); static int k = 1; endclass \
         module top; initial $display(\"%0d\", db::k); endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("needs a parameter value list"),
            "unexpected error: {err}"
        );
    }
}

#[test]
fn bare_scope_shares_static_storage_with_default_specialization() {
    // The bare scope and the explicit default specialization are one
    // storage: a table written through `db#(int)::` is read through
    // `db::`, and vice versa — scalar, associative array, and queue.
    let src = r#"
class db #(type T = int);
  static int tbl[string];
  static int cnt = 7;
  static int q[$] = '{1, 2};
  static function void set(string k, int v); tbl[k] = v; endfunction
  static function bit exists(string k); return tbl.exists(k); endfunction
endclass
module top;
  initial begin
    db#(int)::set("k", 5);
    db::set("j", 6);
    db::cnt = 9;
    db::q.push_back(3);
    $display("S|%0d %0d %0d %0d %0d %0d",
             db::exists("k"), db::tbl["k"], db#(int)::exists("j"),
             db#()::cnt, db#(int)::q.size(), db::q[2]);
  end
endmodule
"#;
    assert!(lines(src).contains(&"S|1 5 1 9 3 3".to_string()));
}

#[test]
fn bare_scope_first_access_runs_default_spec_initializers() {
    // A first bare access sees the default specialization's static
    // initializers (collections included), and the call initializer runs
    // once for the shared specialization, not once per spelling.
    let src = r#"
class db #(type T = int);
  static int q[$] = '{1, 2};
  static int tbl[string] = '{"a": 3};
  static int calls;
  static int seeded = seed();
  static function int seed(); calls++; return 42; endfunction
endclass
module top;
  initial begin
    $display("I|%0d %0d %0d %0d %0d",
             db::q.size(), db::tbl["a"], db::seeded,
             db#(int)::seeded, db#(int)::calls);
  end
endmodule
"#;
    assert!(lines(src).contains(&"I|2 3 42 42 1".to_string()));
}

#[test]
fn bare_scope_inside_unrelated_parameterized_class() {
    // A bare `wc::cnt` read inside another parameterized class binds
    // wc's default specialization, not an unspecialized cell and not the
    // enclosing class's specialization.
    let src = r#"
class wc #(int W = 16);
  static int cnt;
  static function int getw(); return W; endfunction
endclass
class other #(int X = 1);
  function int peek(); return wc::cnt; endfunction
  function int peekw(); return wc::getw(); endfunction
endclass
module top;
  other#(9) o;
  initial begin
    o = new();
    wc#(16)::cnt = 55;
    $display("U|%0d %0d %0d", o.peek(), o.peekw(), wc::cnt);
  end
endmodule
"#;
    assert!(lines(src).contains(&"U|55 16 55".to_string()));
}

#[test]
fn bare_scope_static_method_sees_default_parameters() {
    // The method body binds the default type/value parameters, while an
    // explicit specialization still binds its own.
    let src = r#"
class db #(type T = bit);
  static function int twidth(); return $bits(T); endfunction
endclass
class wc #(int W = 16);
  static function int getw(); return W; endfunction
endclass
module top;
  wc#(32) h;
  initial $display("P|%0d %0d %0d %0d %0d",
                   db::twidth(), db#(int)::twidth(),
                   wc::getw(), wc#(32)::getw(), h.getw());
endmodule
"#;
    assert!(lines(src).contains(&"P|1 32 16 32 32".to_string()));
}

#[test]
fn scoped_cast_to_real_or_unpacked_struct_keeps_operand_self_determined() {
    // §6.24.1: a cast to a real or unpacked-struct typedef imposes no
    // operand context width, package-scoped or class-scoped, in
    // interpreted or compiled code: `4'd15 + 4'd1` wraps at 4 bits.
    let src = r#"
package p;
  typedef real r_t;
  typedef struct { logic [3:0] a; logic [3:0] b; } s_t;
endpackage
class c #(int W = 8);
  typedef real rr_t;
  typedef logic [W-1:0] t_t;
endclass
module top;
  logic [7:0] y;
  real r;
  always_comb begin
    y = p::s_t'(4'd15 + 4'd1);
    r = p::r_t'(4'd15 + 4'd1);
  end
  initial begin
    #1;
    $display("C|%0d %f %f %0d", y, r, c::rr_t'(4'd15 + 4'd1), c::t_t'(300));
  end
endmodule
"#;
    assert!(lines(src).contains(&"C|0 0.000000 0.000000 44".to_string()));
}

#[test]
fn scoped_cast_inside_specialization_uses_current_width() {
    // §8.25.1: inside `wc#(32)`, `wc::T` is the current specialization's
    // typedef (32 bits), not the default's (16); outside, the bare scope
    // is the default.
    let src = r#"
class wc #(int W = 16);
  typedef logic [W-1:0] T;
  static function int scast(); return $bits(wc::T'(32'h12345678)); endfunction
  static function int sval(); return wc::T'(32'h12345678); endfunction
  function int icast(); return $bits(wc::T'(32'h12345678)); endfunction
endclass
module top;
  wc#(32) a;
  initial begin
    a = new();
    $display("W|%0d %h %0d %0d %h",
             wc#(32)::scast(), wc#(32)::sval(), a.icast(),
             $bits(wc::T'(32'h12345678)), wc::T'(32'h12345678));
  end
endmodule
"#;
    assert!(lines(src).contains(&"W|32 12345678 32 16 5678".to_string()));
}

#[test]
fn bare_scope_static_initializers_read_own_bare_scope() {
    // A static initializer reading a sibling static through the bare
    // scope (`db::b`) sees the default specialization's value, in
    // declaration order or not, and runs once for the shared storage:
    // the in-progress guard is set before the initializers run.
    let src = r#"
class db #(int W = 4);
  static int a = db::b + 1;
  static int b = 3;
  static int c = db::a + db::b;
  static int q[$] = '{db::b, 9};
endclass
module top;
  initial $display("I2|%0d %0d %0d %0d %0d",
                   db::a, db::b, db::c, db::q[0], db#(4)::a);
endmodule
"#;
    assert!(lines(src).contains(&"I2|4 3 7 3 4".to_string()));
}

#[test]
fn bare_scope_subclass_default_from_package_parameter_shares_ancestor() {
    // `D::cnt` where `D #(int W = pkg::DW) extends C#(W)` binds the
    // ancestor specialization the default maps to (`C#(8)`), not a
    // signature carrying the parameter's name (`C#(W)`). A `$bits(...)`
    // default folds the same way.
    let src = r#"
package pkg;
  parameter int DW = 8;
  typedef logic [7:0] byte_t;
endpackage
class C #(int W = 4);
  static int cnt;
  static function int getw(); return W; endfunction
endclass
class D #(int W = pkg::DW) extends C#(W);
endclass
class E #(int W = $bits(pkg::byte_t)) extends C#(W);
endclass
module top;
  initial begin
    D::cnt = 55;
    $display("N|%0d %0d %0d %0d %0d",
             D::cnt, C#(8)::cnt, C#(4)::cnt, D::getw(), E::getw());
    E::cnt = 66;
    $display("N1|%0d %0d", D::cnt, C#(8)::cnt);
    $display("N2|%0d %0d", E::cnt, C#(8)::cnt);
  end
endmodule
"#;
    let out = lines(src);
    assert!(out.contains(&"N|55 55 0 8 8".to_string()), "got: {out:?}");
    assert!(out.contains(&"N1|66 66".to_string()), "got: {out:?}");
    assert!(out.contains(&"N2|66 66".to_string()), "got: {out:?}");
}

#[test]
fn bare_scope_call_arguments_evaluate_in_caller_scope() {
    // §13.5: an actual argument is evaluated in the caller's scope,
    // even though the callee specialization is bound while it is
    // evaluated. `T` in the argument is `seq`'s type parameter, not
    // `db`'s same-named default (`int` truncated the argument); the
    // value parameter `W` likewise. The explicit specialization
    // spelling behaves the same.
    let src = r#"
class db #(type T = int, int W = 4);
  static function longint f(longint v); return v; endfunction
  static function int g(int v); return v; endfunction
endclass
class seq #(type T = bit, int W = 8);
  function longint plain(); return T'(64'h1_0000_0001); endfunction
  function longint bare(); return db::f(T'(64'h1_0000_0001)); endfunction
  function longint expl(); return db#(int)::f(T'(64'h1_0000_0001)); endfunction
  function int barebits(); return db::g($bits(T'(0))); endfunction
  function longint barew(); return db::f(W'(64'h1_0000_0001)); endfunction
endclass
module top;
  seq#(logic [63:0], 64) s;
  initial begin
    s = new();
    $display("A|%0d %0d %0d %0d %0d",
             s.plain(), s.bare(), s.expl(), s.barebits(), s.barew());
  end
endmodule
"#;
    assert!(lines(src).contains(
        &"A|4294967297 4294967297 4294967297 64 4294967297".to_string()
    ));
}

#[test]
fn scoped_cast_in_subclass_specialization_uses_ancestor_width() {
    // §8.25.1: `C::T` inside a subclass specialization is the ancestor
    // specialization the extends clause binds (`D#(8) extends
    // C#(X*4)` gives `C#(32)`), not `C`'s default (16) — in an
    // instance method, a static method, and after the method warms up
    // into compiled code. Outside, the bare scope stays the default,
    // including as a call argument evaluated in module scope (§13.5).
    let src = r#"
class C #(int W = 16);
  typedef logic [W-1:0] T;
  static function int f(int v); return v; endfunction
  function int icast(); return $bits(C::T'(32'h12345678)); endfunction
endclass
class D #(int X = 8) extends C#(X*4);
  function int dcast(int v); return $bits(C::T'(v)); endfunction
  function longint dval(); return C::T'(64'h1_0000_0001); endfunction
  static function int sdcast(); return $bits(C::T'(0)); endfunction
endclass
module top;
  D#(8) d;
  int i; int first; int last;
  initial begin
    d = new();
    for (i = 0; i < 200; i++) begin
      if (i == 0) first = d.dcast(0);
      last = d.dcast(0);
    end
    $display("W2|%0d %0d %0d %0d %0d %0d %0d",
             d.icast(), first, last, d.dval(), D#(8)::sdcast(),
             $bits(C::T'(0)), C#(32)::f($bits(C::T'(0))));
  end
endmodule
"#;
    assert!(lines(src).contains(&"W2|32 32 32 1 32 16 16".to_string()));
}
