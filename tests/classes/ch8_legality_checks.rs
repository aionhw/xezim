//! IEEE 1800-2023 §8.3, §8.4 Table 8-1, §8.5, §8.6, §8.10:
//! - Conflicting/duplicate class member qualifiers and invalid method specifiers
//! - Parameter override `#(...)` on non-parameterized classes (incl. class-body
//!   `parameter` localparam synonyms)
//! - Disallowed Table 8-1 operators on class handles (and incompatible-class `==`)
//! - Assigning to a class parameter through a handle, and accessing a type
//!   parameter or typedef through an object handle
//! - Class methods declared with `static` lifetime

use xezim::simulate;

fn must_fail(src: &str, ctx: &str) -> String {
    match simulate(src, 100_000) {
        Err(e) => e,
        Ok(_) => panic!("{ctx} must be rejected"),
    }
}

#[test]
fn qualifier_exclusivity_and_duplicates_rejected() {
    xezim::sv_parser::set_sv2023(true);
    for (decl, needle) in [
        ("local protected int x;", "both 'local' and 'protected'"),
        ("rand randc int y;", "both 'rand' and 'randc'"),
        ("local local int z;", "duplicate 'local'"),
        ("static virtual function void sv(); endfunction", "both 'static' and 'virtual'"),
        ("rand function void rf(); endfunction", "cannot have 'rand' or 'randc'"),
        ("virtual virtual function void vv(); endfunction", "duplicate 'virtual'"),
        // §8.20 / §8.20.5: a root class may declare a NON-virtual
        // `:initial` or `:final` method (they never require 'virtual').
        // Only `:extends` requires a base or 'virtual' to override.
        ("function :extends void fe(); endfunction", "method specifier on non-virtual"),
    ] {
        let src = format!(
            "class C;\n  {decl}\nendclass\nmodule t; C c; endmodule\n"
        );
        let err = must_fail(&src, decl);
        assert!(
            err.contains(needle) || err.contains("no ancestor declares it"),
            "{decl}: got `{err}`"
        );
    }
}

#[test]
fn non_parameterized_class_override_rejected() {
    let err = must_fail(
        r#"
class C;
  parameter int P = 4;
endclass
module t;
  C #(8) c;
endmodule
"#,
        "C#(8) with only body parameter",
    );
    assert!(err.contains("no parameter port list"), "got `{err}`");
}

#[test]
fn handle_disallowed_operators_rejected() {
    for expr in ["a1 + a2", "a1 & a2", "a1 < a2", "-a1", "~a1"] {
        let src = format!(
            "class A; endclass\nmodule t;\n  A a1, a2;\n  int r;\n  initial r = ({expr});\nendmodule\n"
        );
        let err = must_fail(&src, expr);
        assert!(err.contains("class handle"), "{expr}: got `{err}`");
    }

    let err_eq = must_fail(
        r#"
class A; endclass
class B; endclass
module t;
  A a1;
  B b1;
  int r;
  initial r = (a1 == b1);
endmodule
"#,
        "a1 == b1 between unrelated classes",
    );
    assert!(err_eq.contains("incompatible classes"), "got `{err_eq}`");
}

#[test]
fn handle_param_write_and_type_access_rejected() {
    let err_w = must_fail(
        r#"
class V #(int width = 3);
endclass
module t;
  V #(3) v;
  initial begin
    v = new;
    v.width = 99;
  end
endmodule
"#,
        "v.width = 99",
    );
    assert!(
        err_w.contains("cannot assign to class parameter 'width'"),
        "got `{err_w}`"
    );

    let err_t = must_fail(
        r#"
class V #(type T = int);
endclass
module t;
  V #(int) v;
  int x;
  initial x = v.T'(3.45);
endmodule
"#,
        "v.T'(3.45)",
    );
    assert!(
        err_t.contains("cannot access type parameter or typedef 'T'"),
        "got `{err_t}`"
    );

    let err_t_paren = must_fail(
        r#"
class V #(type T = int);
endclass
module t;
  V #(int) v;
  int x;
  initial x = (v.T)'(3.45);
endmodule
"#,
        "(v.T)'(3.45)",
    );
    assert!(
        err_t_paren.contains("cannot access type parameter or typedef 'T'"),
        "got `{err_t_paren}`"
    );

    let err_td = must_fail(
        r#"
class V;
  typedef int my_t;
endclass
module t;
  V v;
  int x;
  initial x = v.my_t'(3.45);
endmodule
"#,
        "v.my_t'(3.45)",
    );
    assert!(
        err_td.contains("cannot access type parameter or typedef 'my_t'"),
        "got `{err_td}`"
    );

    let err_td_paren = must_fail(
        r#"
class V;
  typedef int my_t;
endclass
module t;
  V v;
  int x;
  initial x = (v.my_t)'(3.45);
endmodule
"#,
        "(v.my_t)'(3.45)",
    );
    assert!(
        err_td_paren.contains("cannot access type parameter or typedef 'my_t'"),
        "got `{err_td_paren}`"
    );
}

#[test]
fn legal_class_qualifiers_operators_and_scoped_casts_accepted() {
    xezim::sv_parser::set_sv2023(true);
    let sim = simulate(
        r#"
interface class I;
  pure virtual function int id();
endclass
interface bus_if;
  logic sig;
endinterface
class Base implements I;
  virtual bus_if vi;
  virtual function int id(); return 1; endfunction
endclass
class Derived extends Base;
  function :extends int id(); return 2; endfunction
  function automatic int add1(int x); return x + 1; endfunction
endclass
class V #(type T = int, int W = 4);
  typedef int td_t;
endclass
module t;
  bus_if bif();
  Base b;
  Derived d;
  I iface_h;
  int ok;
  initial begin
    d = new;
    d.vi = bif;
    b = d;
    iface_h = d;
    ok = (b == d) && (iface_h == d) && (b != null) && !(!b) && (b && d);
    $display("ok=%0d cast=%0d td=%0d id=%0d",
             ok, V#(int, 4)::T'(3.45), V#(int, 4)::td_t'(4.2), b.id());
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["ok=1 cast=3 td=4 id=2"]);
}
