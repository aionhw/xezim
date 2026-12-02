//! IEEE 1800-2023 §8.18–§8.23:
//! - Item #10: Virtual method default arguments evaluated via static handle type (§8.20)
//! - Item #11: `Base::prop` shadowed reads/writes and `@(Class::static_ev)` in Proc FSM (§8.23)
//! - Item #12: `local`/`protected` methods & constructors, `Outer::Inner` visibility,
//!   `A::local_static`, nested unqualified outer non-static rejection, `const` /
//!   `static const` checks, and `local` superclass constructor inheritance rejection (§8.17–§8.19, §8.23)
//! - Item #13: Combined `:final :extends` / `:final :initial` specifiers, `:extends` on
//!   non-virtual ancestor rejection, virtual override signature checks & covariant returns,
//!   unimplemented `pure virtual` rejection, and abstract/interface `new` instantiation checks (§8.20–§8.21)

use xezim::{simulate, sv_parser};

fn must_fail(src: &str, ctx: &str) -> String {
    match simulate(src, 100_000) {
        Err(e) => e,
        Ok(_) => panic!("{ctx} must be rejected"),
    }
}

fn run_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulation failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

// =========================================================================
// Item #10: Virtual method default args use static handle type (§8.20)
// =========================================================================

#[test]
fn virtual_method_default_args_use_static_handle_type() {
    let lines = run_lines(
        r#"
class Base;
  int bias = 100;
  virtual function int compute(int x = 10);
    return x + 1;
  endfunction
  virtual function int with_bias(int x = bias);
    return x;
  endfunction
endclass

class Derived extends Base;
  int bias = 200;
  virtual function int compute(int x = 20);
    return x + 2;
  endfunction
  virtual function int with_bias(int x = bias);
    return x + 1000;
  endfunction
endclass

module top;
  initial begin
    Derived d = new();
    Base b = d;
    $display("b_def=%0d d_def=%0d b_exp=%0d b_bias=%0d d_bias=%0d",
      b.compute(), d.compute(), b.compute(5), b.with_bias(), d.with_bias());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["b_def=12 d_def=22 b_exp=7 b_bias=1100 d_bias=1200"]);
}

// =========================================================================
// Item #11: Base::prop shadowed read/write & @(Class::static_ev) in Proc FSM
// =========================================================================

#[test]
fn base_scope_shadowed_prop_and_static_event_in_proc_fsm() {
    let lines = run_lines(
        r#"
class Base;
  int prop = 7;
  function int get_base();
    return prop;
  endfunction
endclass

class Derived extends Base;
  int prop = 99;
  function void bump_both(int delta);
    Base::prop = Base::prop + delta;
    prop = prop + delta;
  endfunction
  function int read_base();
    return Base::prop;
  endfunction
endclass

class EvHost;
  static event static_ev;
endclass

module top;
  int woken = 0;
  initial begin
    Derived d = new();
    d.bump_both(3);
    $display("base_via_scope=%0d base_via_base=%0d derived=%0d",
      d.read_base(), d.get_base(), d.prop);
  end
  initial begin
    @(EvHost::static_ev);
    woken = 1;
  end
  initial begin
    #5;
    -> EvHost::static_ev;
    #5;
    $display("woken=%0d", woken);
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        vec![
            "base_via_scope=10 base_via_base=10 derived=102",
            "woken=1",
        ]
    );
}

// =========================================================================
// Item #12: Visibility (nested, methods/ctors, static), nested outer, const
// =========================================================================

#[test]
fn nested_class_accesses_enclosing_local_and_protected() {
    let lines = run_lines(
        r#"
class Outer;
  local int lval = 11;
  protected int pval = 22;
  static local int slval = 33;
  static int pub_s = 44;
  local function int get_l();
    return lval;
  endfunction
  protected function int get_p();
    return pval;
  endfunction
  class Inner;
    function int sum_outer(Outer o);
      return o.lval + o.pval + o.get_l() + o.get_p() + Outer::slval + pub_s;
    endfunction
  endclass
endclass

module top;
  initial begin
    Outer o = new();
    Outer::Inner i = new();
    $display("sum=%0d", i.sum_outer(o));
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["sum=143"]);
}

#[test]
fn local_protected_methods_ctors_and_static_enforced() {
    // local/protected methods from outside
    must_fail(
        r#"
class A;
  local function int lf(); return 1; endfunction
endclass
module top;
  initial begin A a = new(); $display("%0d", a.lf()); end
endmodule
"#,
        "external call to local method",
    );
    must_fail(
        r#"
class A;
  protected function int pf(); return 1; endfunction
endclass
module top;
  initial begin A a = new(); $display("%0d", a.pf()); end
endmodule
"#,
        "external call to protected method",
    );
    // protected method allowed in subclass
    let lines = run_lines(
        r#"
class Base;
  protected function new(int v);
    x = v;
  endfunction
  protected int x;
  protected function int get_x();
    return x;
  endfunction
endclass
class Sub extends Base;
  function new();
    super.new(55);
  endfunction
  function int read();
    return get_x();
  endfunction
endclass
module top;
  initial begin
    Sub s = new();
    $display("x=%0d", s.read());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["x=55"]);

    // local constructor from outside via new() and Cls::new()
    must_fail(
        r#"
class SecretCtor;
  local function new(); endfunction
endclass
module top;
  initial begin SecretCtor s = new(); end
endmodule
"#,
        "external bare new() on local constructor",
    );
    must_fail(
        r#"
class Base; endclass
class SecretCtor extends Base;
  local function new(); endfunction
endclass
module top;
  initial begin Base b = SecretCtor::new(); end
endmodule
"#,
        "external Cls::new() on local constructor",
    );

    // extending a class with a local constructor (§8.17 Note 1)
    must_fail(
        r#"
class LockedBase;
  local function new(); endfunction
endclass
class Sub extends LockedBase;
endclass
module top;
  Sub s;
endmodule
"#,
        "extending class with local constructor",
    );

    // A::local_static from outside
    must_fail(
        r#"
class Holder;
  local static int secret = 7;
endclass
module top;
  initial $display("%0d", Holder::secret);
endmodule
"#,
        "external access to local static property",
    );
}

#[test]
fn nested_class_unqualified_outer_nonstatic_rejected() {
    must_fail(
        r#"
class Outer;
  int nonstat = 5;
  class Inner;
    function int f();
      return nonstat;
    endfunction
  endclass
endclass
module top;
  Outer::Inner i;
endmodule
"#,
        "unqualified enclosing non-static property in nested class",
    );
    must_fail(
        r#"
class Outer;
  function int inst_fn(); return 1; endfunction
  class Inner;
    function int f();
      return inst_fn();
    endfunction
  endclass
endclass
module top;
  Outer::Inner i;
endmodule
"#,
        "unqualified enclosing non-static method in nested class",
    );
    // static and parameter members of Outer ARE allowed unqualified
    let lines = run_lines(
        r#"
class Outer #(int P = 9);
  static int s_val = 4;
  class Inner;
    function int f();
      return s_val + P;
    endfunction
  endclass
endclass
module top;
  initial begin
    Outer#(9)::Inner i = new();
    $display("ok=%0d", i.f());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["ok=13"]);
}

#[test]
fn const_properties_enforced() {
    // Valid: instance const initialized in declaring constructor
    let lines = run_lines(
        r#"
class Cfg;
  const int id;
  static const int GLOBAL_K = 42;
  function new(int i);
    id = i;
  endfunction
endclass
module top;
  initial begin
    Cfg c = new(77);
    $display("id=%0d k=%0d", c.id, Cfg::GLOBAL_K);
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["id=77 k=42"]);

    // Global const cannot be written even inside constructor
    must_fail(
        r#"
class C;
  const int g = 10;
  function new();
    g = 20;
  endfunction
endclass
module top; C c; endmodule
"#,
        "write to global const property in ctor",
    );
    // Instance const cannot be written outside constructor
    must_fail(
        r#"
class C;
  const int x;
  function new(); x = 1; endfunction
  function void mutate(); x = 2; endfunction
endclass
module top; C c; endmodule
"#,
        "write to instance const property in method",
    );
    // Instance const cannot be written in subclass constructor
    must_fail(
        r#"
class B;
  const int x;
  function new(); x = 1; endfunction
endclass
class D extends B;
  function new();
    super.new();
    this.x = 2;
  endfunction
endclass
module top; D d; endmodule
"#,
        "write to base instance const in subclass ctor",
    );
    // Instance const cannot be written externally
    must_fail(
        r#"
class C;
  const int x;
  function new(); x = 1; endfunction
endclass
module top;
  initial begin C c = new(); c.x = 3; end
endmodule
"#,
        "external write to instance const property",
    );
    // Uninitialized static const rejected
    must_fail(
        r#"
class C;
  static const int s;
endclass
module top; C c; endmodule
"#,
        "uninitialized static const property",
    );
}

// =========================================================================
// Item #13: Combined specifiers, override signatures, abstract/pure virtual
// =========================================================================

#[test]
fn combined_sv2023_method_specifiers_enforced() {
    sv_parser::set_sv2023(true);
    let lines = run_lines(
        r#"
class Base;
  virtual function :initial int f(int a);
    return a + 1;
  endfunction
  virtual function int g(int a);
    return a * 2;
  endfunction
endclass
class Mid extends Base;
  virtual function :final :extends int f(int a);
    return a + 10;
  endfunction
  virtual function :extends :final int g(int a);
    return a * 3;
  endfunction
endclass
class FinalInit;
  virtual function :final :initial int h();
    return 99;
  endfunction
endclass
module top;
  initial begin
    Mid m = new();
    Base b = m;
    FinalInit fi = new();
    $display("f=%0d g=%0d h=%0d", b.f(5), b.g(4), fi.h());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["f=15 g=12 h=99"]);

    // Overriding `:final :extends` rejected
    must_fail(
        r#"
class Base;
  virtual function int f(); return 1; endfunction
endclass
class Mid extends Base;
  virtual function :final :extends int f(); return 2; endfunction
endclass
class Bad extends Mid;
  virtual function int f(); return 3; endfunction
endclass
module top; Bad b; endmodule
"#,
        "overriding :final :extends method",
    );

    // `:extends` when ancestor method is NOT virtual rejected (§8.20 Ex 3)
    must_fail(
        r#"
class Base;
  function int f(); return 1; endfunction
endclass
class Sub extends Base;
  function :extends int f(); return 2; endfunction
endclass
module top; Sub s; endmodule
"#,
        ":extends overriding non-virtual ancestor method",
    );

    // Conflicting `:initial :extends` rejected at parse time
    must_fail(
        r#"
class Base;
  virtual function int f(); return 1; endfunction
endclass
class Sub extends Base;
  function :initial :extends int f(); return 2; endfunction
endclass
module top; Sub s; endmodule
"#,
        "conflicting :initial :extends specifier",
    );
}

#[test]
fn virtual_override_signatures_and_covariant_returns() {
    // Covariant class return accepted
    let lines = run_lines(
        r#"
class Base;
  virtual function Base clone();
    Base b = new();
    return b;
  endfunction
  virtual function int tag();
    return 1;
  endfunction
endclass
class Sub extends Base;
  virtual function Sub clone();
    Sub s = new();
    return s;
  endfunction
  virtual function int tag();
    return 2;
  endfunction
endclass
module top;
  initial begin
    Sub s = new();
    Base b = s.clone();
    $display("tag=%0d", b.tag());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["tag=2"]);

    // Wrong arg count
    must_fail(
        r#"
class B;
  virtual function int f(int x); return x; endfunction
endclass
class D extends B;
  virtual function int f(int x, int y); return x + y; endfunction
endclass
module top; D d; endmodule
"#,
        "virtual override arg count mismatch",
    );
    // Wrong formal name
    must_fail(
        r#"
class B;
  virtual function int f(int x); return x; endfunction
endclass
class D extends B;
  virtual function int f(int wrong_name); return wrong_name; endfunction
endclass
module top; D d; endmodule
"#,
        "virtual override formal argument name mismatch",
    );
    // Wrong argument type
    must_fail(
        r#"
class B;
  virtual function void f(int x); endfunction
endclass
class D extends B;
  virtual function void f(string x); endfunction
endclass
module top; D d; endmodule
"#,
        "virtual override argument type mismatch",
    );
    // Wrong return type
    must_fail(
        r#"
class B;
  virtual function int f(); return 0; endfunction
endclass
class D extends B;
  virtual function string f(); return "bad"; endfunction
endclass
module top; D d; endmodule
"#,
        "virtual override return type mismatch",
    );
}

#[test]
fn abstract_and_pure_virtual_enforced() {
    // Concrete subclass leaving pure virtual unimplemented rejected
    must_fail(
        r#"
virtual class Abs;
  pure virtual function int work();
endclass
class ConcreteBad extends Abs;
endclass
module top; ConcreteBad c; endmodule
"#,
        "concrete subclass missing pure virtual implementation",
    );
    // Abstract subclass NOT implementing pure virtual IS allowed if concrete grandchild implements it
    let lines = run_lines(
        r#"
virtual class Abs1;
  pure virtual function int work();
endclass
virtual class Abs2 extends Abs1;
endclass
class Good extends Abs2;
  virtual function int work(); return 88; endfunction
endclass
module top;
  initial begin
    Good g = new();
    Abs1 a = g;
    $display("work=%0d", a.work());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["work=88"]);

    // Automatic var initialized with new on abstract class rejected
    must_fail(
        r#"
virtual class Abs;
  function new(); endfunction
endclass
module top;
  initial begin
    automatic Abs a = new();
  end
endmodule
"#,
        "automatic abstract class VarDecl new()",
    );
    // Typed constructor Abs::new() rejected inside class method too
    must_fail(
        r#"
virtual class Abs;
endclass
class Concrete extends Abs;
endclass
class Maker;
  function Abs make();
    Abs a = Abs::new();
    return a;
  endfunction
endclass
module top; Maker m; endmodule
"#,
        "typed Abs::new() in class method",
    );
}
