//! IEEE 1800-2023 Chapter 8 — Item C9 compile-time semantic rejections
//! (negative tests for C9a–C9e).

use xezim::simulate;

fn must_fail(src: &str, ctx: &str) -> String {
    match simulate(src, 100_000) {
        Err(e) => e,
        Ok(_) => panic!("{ctx} must be rejected"),
    }
}

#[test]
fn c9a_handle_and_chandle_typing_rejected() {
    // §8.28, §8.4: cast class handle to integral or chandle.
    let err = must_fail(
        "class C; endclass\nmodule t; C c; int i; initial i = int'(c); endmodule\n",
        "int'(c)",
    );
    assert!(err.contains("cannot cast a class handle"), "got `{err}`");

    let err = must_fail(
        "class C; endclass\nmodule t; C c; chandle ch; initial ch = chandle'(c); endmodule\n",
        "chandle'(c)",
    );
    assert!(err.contains("cannot cast a class handle"), "got `{err}`");

    // §8.4: compare class handle with integer literal.
    let err = must_fail(
        "class C; endclass\nmodule t; C c; int r; initial r = (c == 0); endmodule\n",
        "c == 0",
    );
    assert!(err.contains("integral value"), "got `{err}`");

    // §8.4: ++/-- and dereference on chandle.
    let err = must_fail(
        "module t; chandle ch; initial ch++; endmodule\n",
        "ch++",
    );
    assert!(err.contains("chandle"), "got `{err}`");

    let err = must_fail(
        "module t; chandle ch; int x; initial x = ch[0]; endmodule\n",
        "ch[0]",
    );
    assert!(err.contains("chandle"), "got `{err}`");

    // §8.4: assign &var (integral) to class/chandle handle.
    let err = must_fail(
        "class C; endclass\nmodule t; int v; C c; initial c = &v; endmodule\n",
        "c = &v",
    );
    assert!(err.contains("cannot assign"), "got `{err}`");

    let err = must_fail(
        "module t; int v; chandle ch; initial ch = &v; endmodule\n",
        "ch = &v",
    );
    assert!(err.contains("cannot assign"), "got `{err}`");

    // §8.26: unrelated class with matching methods assigned to interface handle without implements.
    let err = must_fail(
        r#"
interface class I;
  pure virtual function void foo();
endclass
class Unrelated;
  virtual function void foo(); endfunction
endclass
module t;
  I i;
  Unrelated u;
  initial begin u = new; i = u; end
endmodule
"#,
        "unrelated class to interface handle",
    );
    assert!(err.contains("is not I"), "got `{err}`");

    // §8.30.4: weak_reference::clear(arg) and clear() used as value.
    let err = must_fail(
        "class C; endclass\nmodule t; std::weak_reference#(C) wr; initial wr.clear(1); endmodule\n",
        "wr.clear(1)",
    );
    assert!(err.contains("clear"), "got `{err}`");

    let err = must_fail(
        "class C; endclass\nmodule t; std::weak_reference#(C) wr; int x; initial x = wr.clear(); endmodule\n",
        "x = wr.clear()",
    );
    assert!(err.contains("void"), "got `{err}`");
}

#[test]
fn c9b_constructor_and_method_restrictions_rejected() {
    // §8.6: method with static lifetime on a class member.
    let err = must_fail(
        "class C; function static int f(); return 1; endfunction endclass\nmodule t; C c; endmodule\n",
        "function static int f()",
    );
    assert!(err.contains("static' lifetime"), "got `{err}`");

    // §8.7: static function new / virtual function new.
    let err = must_fail(
        "class C; static function new(); endfunction endclass\nmodule t; C c; endmodule\n",
        "static function new",
    );
    assert!(err.contains("cannot be 'static'"), "got `{err}`");

    let err = must_fail(
        "class C; virtual function new(); endfunction endclass\nmodule t; C c; endmodule\n",
        "virtual function new",
    );
    assert!(err.contains("cannot be 'virtual'"), "got `{err}`");

    // §8.7: timing controls inside function new.
    let err = must_fail(
        "class C; function new(); #5; endfunction endclass\nmodule t; C c; endmodule\n",
        "#5 in new",
    );
    assert!(err.contains("timing controls"), "got `{err}`");

    // §8.17: extends Base(default) combined with super.new(default).
    xezim::sv_parser::set_sv2023(true);
    let err = must_fail(
        r#"
class Base;
  function new(int a); endfunction
endclass
class Sub extends Base(default);
  function new(default);
    super.new(default);
  endfunction
endclass
module t; Sub s; endmodule
"#,
        "extends Base(default) + super.new(default)",
    );
    assert!(err.contains("extends Base(default)"), "got `{err}`");

    // §8.15: super.super.m.
    let err = must_fail(
        r#"
class A; int x; endclass
class B extends A; endclass
class C extends B;
  function int f(); return super.super.x; endfunction
endclass
module t; C c; endmodule
"#,
        "super.super.x",
    );
    assert!(err.contains("super.super"), "got `{err}`");
}

#[test]
fn c9c_interface_and_virtual_override_rules_rejected() {
    // §8.26.2: implements non-interface class.
    let err = must_fail(
        "class A; endclass\nclass B implements A; endclass\nmodule t; B b; endmodule\n",
        "implements non-interface",
    );
    assert!(err.contains("non-interface class"), "got `{err}`");

    // §8.26.2: implementing interface method without virtual.
    let err = must_fail(
        r#"
interface class I;
  pure virtual function void f();
endclass
class C implements I;
  function void f(); endfunction
endclass
module t; C c; endmodule
"#,
        "implements without virtual",
    );
    assert!(err.contains("without 'virtual'"), "got `{err}`");

    // §8.26.7: virtual class leaves interface method undeclared.
    let err = must_fail(
        r#"
interface class I;
  pure virtual function void f();
endclass
virtual class V implements I;
endclass
module t; V v; endmodule
"#,
        "virtual class leaves interface method undeclared",
    );
    assert!(err.contains("undeclared"), "got `{err}`");

    // §8.26.8: non-constant default argument on interface method.
    let err = must_fail(
        r#"
module t;
  int dyn = 1;
  interface class I;
    pure virtual function void f(int x = dyn);
  endclass
endmodule
"#,
        "non-constant default on interface method",
    );
    assert!(err.contains("constant expression"), "got `{err}`");

    // §8.26.9: rand_mode / constraint_mode through interface handle.
    let err = must_fail(
        r#"
interface class I;
  pure virtual function void f();
endclass
module t;
  I i;
  initial i.rand_mode(0);
endmodule
"#,
        "i.rand_mode(0)",
    );
    assert!(err.contains("interface class handle"), "got `{err}`");

    // §8.20: virtual override adds or drops default expression.
    let err = must_fail(
        r#"
class Base;
  virtual function int f(int x); return x; endfunction
endclass
class Der extends Base;
  virtual function int f(int x = 1); return x; endfunction
endclass
module t; Der d; endmodule
"#,
        "override adds default",
    );
    assert!(err.contains("default value"), "got `{err}`");
}

#[test]
fn c9d_scope_params_and_handles_rejected() {
    // §8.23: obj::m where obj is a class variable.
    let err = must_fail(
        "class C; static int x = 1; endclass\nmodule t; C obj; int y; initial y = obj::x; endmodule\n",
        "obj::x",
    );
    assert!(err.contains("scope resolution on variable"), "got `{err}`");

    // §8.23: non_class_td::m.
    let err = must_fail(
        "typedef int my_t;\nmodule t; int y; initial y = my_t::x; endmodule\n",
        "my_t::x",
    );
    assert!(err.contains("non-class typedef"), "got `{err}`");

    // §8.25.1: C::P outside parameterized class C without specialization (required param).
    let err = must_fail(
        "class C #(int P); endclass\nmodule t; int y; initial y = C::P; endmodule\n",
        "C::P unadorned",
    );
    assert!(err.contains("without specialization"), "got `{err}`");

    // §8.5, §8.15: super.P in packed dimension.
    let err = must_fail(
        r#"
class Base; localparam int P = 8; endclass
class Der extends Base;
  logic [super.P-1:0] v;
endclass
module t; Der d; endmodule
"#,
        "super.P in packed dim",
    );
    assert!(err.contains("packed dimension"), "got `{err}`");
}

#[test]
fn c9e_extern_method_rules_rejected() {
    // §8.24: out-of-block method body written before class declaration.
    let err = must_fail(
        r#"
module t;
  function void C::f(); endfunction
  class C;
    extern function void f();
  endclass
endmodule
"#,
        "out-of-block body before class",
    );
    assert!(err.contains("before class"), "got `{err}`");

    // §8.24: repeated default-arg value differs from prototype.
    let err = must_fail(
        r#"
class C;
  extern function int f(int x = 1);
endclass
function int C::f(int x = 2);
  return x;
endfunction
module t; C c; endmodule
"#,
        "repeated default differs",
    );
    assert!(err.contains("differs from its prototype"), "got `{err}`");

    // §8.24: class-local return type missing C:: prefix.
    let err = must_fail(
        r#"
module t;
  class C;
    typedef int my_t;
    extern function my_t f();
  endclass
  function my_t C::f();
    return 1;
  endfunction
endmodule
"#,
        "missing C:: prefix on return type",
    );
    assert!(err.contains("must be prefixed"), "got `{err}`");

    // §8.24: return type identifier resolves to different declaration than prototype.
    let err = must_fail(
        r#"
module t;
  typedef bit [7:0] my_t;
  class C;
    typedef int my_t;
    extern function C::my_t f();
  endclass
  function my_t C::f();
    return 1;
  endfunction
endmodule
"#,
        "return type resolves differently",
    );
    assert!(err.contains("does not match its prototype"), "got `{err}`");
}

#[test]
fn c9f_override_specifier_outside_class_rejected() {
    // §8.20.5: `:final` / `:extends` / `:initial` only modify a class method.
    // The strict parser rejects these outright, and the runtime lint rejects
    // them on the non-strict path; either rejection satisfies the test.
    must_fail(
        "function :final int free_fn(); return 1; endfunction\nmodule t; initial $display(\"ok\"); endmodule\n",
        "function :final outside class",
    );
    must_fail(
        "task :extends free_t(); endtask\nmodule t; initial $display(\"ok\"); endmodule\n",
        "task :extends outside class",
    );
    must_fail(
        "function :initial int free_ix(); return 1; endfunction\nmodule t; initial $display(\"ok\"); endmodule\n",
        "function :initial outside class",
    );
}

#[test]
fn c9g_handle_parameter_packed_dimension_rejected() {
    // §8.5 / §8.15: a value parameter read through a class handle may not
    // size a packed dimension.
    must_fail(
        r#"
module t;
  class DimBase #(int W = 4); endclass
  DimBase#(4) h;
  logic [h.W-1:0] bad;
  initial $display("ok");
endmodule
"#,
        "h.W packed dimension",
    );
}

#[test]
fn c9i_scope_prefix_in_var_decl_rejected() {
    // §8.23: an interface-class-typedef `::` scope prefix is not allowed in a
    // variable declaration (only in typedef / type() / type-param assignment).
    must_fail(
        r#"
interface intf; logic [3:0] d; endinterface
module t;
  typedef intf a_t;
  a_t::d x;
  initial $display("ok");
endmodule
"#,
        "iface typedef:: x",
    );
}

#[test]
fn c9j_extern_method_class_local_range_accepted() {
    // #3200: an out-of-block extern method's argument/return range may name a
    // class-local parameter / localparam / typedef in scope (§8.24).
    let src = r#"
module t;
  class c;
    localparam W = 32;
    extern function int f(input logic [W-1:0] a);
  endclass
  function int c::f(input logic [W-1:0] a); return $bits(a); endfunction
  c o = new;
  initial $display("bits %0d", o.f(0));
endmodule
"#;
    match xezim::simulate(src, 100_000) {
        Ok(_) => {}
        Err(e) => panic!("#3200 must be accepted, got `{e}`"),
    }
}

#[test]
fn c9k_unit_scope_body_before_class_rejected() {
    // §8.24: an out-of-block method body at compilation-unit ($unit) scope
    // written before its class declaration is illegal (MWE 2b, case 1).
    let err = must_fail(
        r#"
typedef class early_c;
function int early_c::get(); return 1; endfunction
class early_c; extern function int get(); endclass
module t; early_c e; initial e = new; endmodule
"#,
        "unit-scope body before class",
    );
    assert!(err.contains("before class 'early_c' is declared"), "got `{err}`");
}
