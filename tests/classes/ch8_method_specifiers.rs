//! IEEE 1800-2023 §8.20 / §8.20.5 method override specifiers (`:initial`,
//! `:extends`, `:final`), audit item C2.
//!
//! The LRM's §8.20 note is the crux:
//!   - `:initial` does NOT make a method virtual, and a method marked
//!     `:initial` may override a NON-virtual ancestor method. It is only a
//!     violation to mark `:initial` on a method that overrides a VIRTUAL
//!     ancestor method (silent override-vs-rediscovery trap).
//!   - `:final` never requires `virtual` nor a base class: a root class may
//!     declare a non-virtual `:final` method.
//!   - `pure virtual function :final` is self-contradictory and illegal.
//!   - Override specifiers on an interface-class method are illegal.

use xezim::simulate;

fn pass(src: &str) {
    xezim::sv_parser::set_sv2023(true);
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("expected simulation to succeed, got: {e}"));
}

#[track_caller]
fn rejects(src: &str, needle: &str) {
    xezim::sv_parser::set_sv2023(true);
    let msg = simulate(src, 10).err().unwrap_or_else(|| {
        panic!("expected elaboration error containing '{needle}', but simulation succeeded")
    });
    assert!(
        msg.contains(needle),
        "expected error containing '{needle}', got: {msg}"
    );
}

#[test]
fn non_virtual_initial_and_root_final_are_legal() {
    // §8.20: `:initial` never requires virtual; `:final` on a root class is
    // legal and never requires virtual nor a base.
    pass(r#"
class C;
  function :initial int ini(); return 2; endfunction
  function :final int fin(); return 3; endfunction
endclass
module t;
  C c = new;
  initial begin
    c = new;
    if (c.ini() != 2 || c.fin() != 3) $fatal(1, "C2 miscall");
  end
endmodule
"#);
}

#[test]
fn initial_overriding_non_virtual_ancestor_is_legal() {
    // §8.20 note: `:initial` on a method that overrides a NON-virtual base
    // method is legal; it does not make the method virtual.
    pass(r#"
class Base;
  function int g(); return 1; endfunction
endclass
class Sub extends Base;
  function :initial int g(); return 10; endfunction
endclass
module t;
  Base b = new;
  Sub s = new;
  initial begin
    b = s;
    if (b.g() != 1 || s.g() != 10) $fatal(1, "C2 dispatch");
  end
endmodule
"#);
}

#[test]
fn initial_overriding_virtual_ancestor_is_rejected() {
    // §8.20 note: applying `:initial` to a method that overrides a VIRTUAL
    // base method is a violation.
    rejects(
        r#"
class Base;
  virtual function int g(); return 1; endfunction
endclass
class Sub extends Base;
  function :initial int g(); return 10; endfunction
endclass
module t; endmodule
"#,
        ":initial",
    );
}

#[test]
fn extends_requires_virtual_base() {
    // §8.20.5/§8.20: `:extends` must override a virtual ancestor method.
    rejects(
        r#"
class Base;
  function int g(); return 1; endfunction   // non-virtual
endclass
class Sub extends Base;
  function :extends int g(); return 10; endfunction
endclass
module t; endmodule
"#,
        "ancestor method is not virtual",
    );
}

#[test]
fn pure_virtual_function_final_is_illegal() {
    // §8.20: a `final` method cannot be pure virtual.
    rejects(
        "virtual class Abs; pure virtual function :final int bad(); endclass\nmodule t; endmodule",
        "pure virtual function :final",
    );
}

#[test]
fn override_specifiers_illegal_in_interface_class() {
    // §8.26.2: interface-class methods are pure virtual prototypes; override
    // specifiers are not applicable.
    rejects(
        "interface class I; pure virtual function :final int f(); endclass\nmodule t; endmodule",
        "override specifier",
    );
}