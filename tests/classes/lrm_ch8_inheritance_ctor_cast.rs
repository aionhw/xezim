//! IEEE 1800-2023 §8.13, §8.15, §8.16, §8.17:
//! - Cyclic class inheritance rejection (§8.13)
//! - Non-class typedef / interface-class `extends` and `:final interface class` rejection (§8.13, §8.26)
//! - `$cast(dst, src)` with null-valued variable of incompatible type vs literal `null` (§8.16)
//! - Mixed `function new(..., default, ...)` constructor forwarding and chaining legality (§8.17)
//! - `super` and `super.new()` legality (§8.15)

use xezim::{simulate, sv_parser};

fn must_fail(src: &str, ctx: &str) -> String {
    match simulate(src, 100_000) {
        Err(e) => e,
        Ok(_) => panic!("{ctx} must be rejected"),
    }
}

#[test]
fn cyclic_inheritance_rejected_cleanly() {
    let err_self = must_fail(
        r#"
class A extends A;
endclass
module top;
  A a;
endmodule
"#,
        "self-cycle inheritance",
    );
    assert!(
        err_self.to_lowercase().contains("circular"),
        "expected circular inheritance error, got `{err_self}`"
    );

    let err_two = must_fail(
        r#"
typedef class B;
class A extends B;
endclass
class B extends A;
endclass
module top;
  A a;
endmodule
"#,
        "two-class inheritance cycle",
    );
    assert!(
        err_two.to_lowercase().contains("circular"),
        "expected circular inheritance error, got `{err_two}`"
    );
}

#[test]
fn cast_null_variable_checks_declared_compatibility() {
    let src = r#"
class Base;
  int id = 1;
endclass
class Derived1 extends Base;
  int x = 11;
endclass
class Derived2 extends Base;
  int y = 22;
endclass
class Unrelated;
  int z = 99;
endclass
class ParamCls #(int N = 1);
  int v = N;
endclass
class CastHelper;
  function int run_fn_casts();
    Derived1 d1 = new();
    Derived2 d2 = new();
    Unrelated u = null;
    Base b = null;
    Derived1 d_null = null;
    Base b_out;
    int r_u, r_null, r_down, r_up, keep_ok;
    r_u = $cast(d2, u);
    keep_ok = (d2 != null && d2.y == 22);
    r_down = $cast(d1, b);
    r_up = $cast(b_out, d_null);
    r_null = $cast(d2, null);
    return (r_u == 0 && keep_ok && r_down == 1 && d1 == null && r_up == 1 && b_out == null && r_null == 1 && d2 == null) ? 1 : 0;
  endfunction
endclass
module top;
  initial begin
    Derived1 d1 = new();
    Derived2 d2 = new();
    Unrelated u = null;
    Base b = null;
    ParamCls#(1) p1 = null;
    ParamCls#(2) p2 = new();
    CastHelper ch = new();
    int r_mod_u, r_mod_null, r_mod_b, r_param, compiled_ok;
    r_mod_u = $cast(d2, u);
    if (r_mod_u != 0 || d2 == null || d2.y != 22) $fatal(1, "mod fn cast of null Unrelated failed");
    r_mod_b = $cast(d1, b);
    if (r_mod_b != 1 || d1 != null) $fatal(1, "mod fn cast of null Base failed");
    r_mod_null = $cast(d2, null);
    if (r_mod_null != 1 || d2 != null) $fatal(1, "mod fn cast of literal null failed");
    r_param = $cast(p2, p1);
    if (r_param != 0 || p2 == null || p2.v != 2) $fatal(1, "param null cast should fail");
    compiled_ok = ch.run_fn_casts();
    if (compiled_ok != 1) $fatal(1, "helper casts failed");
    // Task form with null Unrelated must fail at runtime and keep p2/d2_task intact.
    begin
      Derived2 d2_task = new();
      $cast(d2_task, u);
      if (d2_task == null || d2_task.y != 22) $fatal(1, "task cast clobbered d2_task");
    end
    $display("CAST_NULL_PASS");
  end
endmodule
"#;
    let sim = simulate(src, 100_000).expect("simulate failed");
    assert!(
        sim.output.iter().any(|o| o.message == "CAST_NULL_PASS"),
        "output={:?}",
        sim.output
    );
    // Task-form `$cast(d2_task, u)` emits a runtime compatibility error.
    assert!(
        sim.output
            .iter()
            .any(|o| o.message.contains("$cast: source object is not")),
        "expected task-form $cast error in output={:?}",
        sim.output
    );
}

#[test]
fn mixed_default_constructor_forwarding_sv2023() {
    let src = r#"
class A;
  int av;
  function new(int a, int k = 5);
    av = a * 10 + k;
  endfunction
endclass
class B extends A;
  int bv;
  function new(int size, default);
    bv = size;
  endfunction
endclass
class C extends B;
  bit en;
  function new(default, bit enable);
    super.new(default);
    en = enable;
  endfunction
endclass
module top;
  initial begin
    B b = new(7, 3);
    C c = new(8, 4, 2, 1'b1);
    $display("MIXED_PASS b=%0d/%0d c=%0d/%0d/%0d", b.av, b.bv, c.av, c.bv, c.en);
  end
endmodule
"#;
    sv_parser::set_sv2023(true);
    let sim = simulate(src, 100_000).expect("simulate failed");
    assert!(
        sim.output
            .iter()
            .any(|o| o.message == "MIXED_PASS b=35/7 c=42/8/1"),
        "output={:?}",
        sim.output
    );
}

#[test]
fn extends_and_interface_legality_rejected() {
    sv_parser::set_sv2023(true);
    let err_td = must_fail(
        r#"
typedef int my_int_t;
class Bad extends my_int_t;
endclass
module top; Bad b; endmodule
"#,
        "extends non-class typedef",
    );
    assert!(
        err_td.contains("non-class typedef"),
        "got `{err_td}`"
    );

    let err_ic = must_fail(
        r#"
interface class IC;
  pure virtual function void f();
endclass
class Bad extends IC;
  virtual function void f(); endfunction
endclass
module top; Bad b; endmodule
"#,
        "non-interface class extends interface class",
    );
    assert!(
        err_ic.contains("interface class"),
        "got `{err_ic}`"
    );

    let err_final_ic = must_fail(
        r#"
interface class :final IC;
  pure virtual function void f();
endclass
module top; endmodule
"#,
        "interface class :final",
    );
    assert!(
        err_final_ic.contains(":final") || err_final_ic.contains("final"),
        "got `{err_final_ic}`"
    );
}

#[test]
fn super_legality_checks_rejected() {
    let err_root_prop = must_fail(
        r#"
class Root;
  int x;
  function int f(); return super.x; endfunction
endclass
module top; Root r; endmodule
"#,
        "super.x in root class",
    );
    assert!(err_root_prop.contains("super"), "got `{err_root_prop}`");

    let err_root_new = must_fail(
        r#"
class Root;
  function new(); super.new(); endfunction
endclass
module top; Root r; endmodule
"#,
        "super.new() in root class",
    );
    assert!(err_root_new.contains("super"), "got `{err_root_new}`");

    let err_mod = must_fail(
        r#"
module top;
  int y;
  initial y = super.x;
endmodule
"#,
        "super.x at module scope",
    );
    assert!(err_mod.contains("super"), "got `{err_mod}`");

    let err_method_super_new = must_fail(
        r#"
class Base;
endclass
class Sub extends Base;
  function void foo();
    super.new();
  endfunction
endclass
module top; Sub s; endmodule
"#,
        "super.new() inside non-constructor method",
    );
    assert!(
        err_method_super_new.contains("constructor"),
        "got `{err_method_super_new}`"
    );

    let err_nested_super_new = must_fail(
        r#"
class Base;
  function new(int a = 0); endfunction
endclass
class Sub extends Base;
  function new(bit c);
    if (c) super.new(1);
  endfunction
endclass
module top; Sub s; endmodule
"#,
        "super.new() inside if branch",
    );
    assert!(
        err_nested_super_new.contains("first statement"),
        "got `{err_nested_super_new}`"
    );
}

#[test]
fn ctor_forwarding_error_rules_rejected() {
    sv_parser::set_sv2023(true);
    let err_both = must_fail(
        r#"
class Base;
  function new(int x = 1); endfunction
endclass
class Sub extends Base(5);
  function new();
    super.new();
  endfunction
endclass
module top; Sub s; endmodule
"#,
        "extends Base(5) combined with super.new()",
    );
    assert!(
        err_both.contains("both 'extends' and 'super.new()'"),
        "got `{err_both}`"
    );

    let cases = [
        (
            "root new(default)",
            r#"
class Root;
  function new(default); endfunction
endclass
module top; Root r; endmodule
"#,
            "without a base class",
        ),
        (
            "formal name collision",
            r#"
class Base;
  function new(int size); endfunction
endclass
class Sub extends Base;
  function new(int size, default); endfunction
endclass
module top; Sub s; endmodule
"#,
            "collides",
        ),
        (
            "superclass default references local member",
            r#"
class Base;
  local static int secret = 9;
  function new(int x = secret); endfunction
endclass
class Sub extends Base;
  function new(default); endfunction
endclass
module top; Sub s; endmodule
"#,
            "'local' member",
        ),
        (
            "super.new(default) without default in new",
            r#"
class Base;
  function new(int x); endfunction
endclass
class Sub extends Base;
  function new(int x);
    super.new(default);
  endfunction
endclass
module top; Sub s; endmodule
"#,
            "does not specify 'default'",
        ),
        (
            "extends Base(default) with explicit non-default new",
            r#"
class Base;
  function new(int x); endfunction
endclass
class Sub extends Base(default);
  function new(int x);
  endfunction
endclass
module top; Sub s; endmodule
"#,
            "omits 'default'",
        ),
    ];

    for (label, src, needle) in cases {
        let err = must_fail(src, label);
        assert!(err.contains(needle), "{label}: got `{err}`");
    }
}
