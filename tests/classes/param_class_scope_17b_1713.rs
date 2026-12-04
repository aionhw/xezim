//! Item 17 (§8.25) of #1713: a bare unqualified scope reference to a
//! parameterized class's member (`C::p`) is illegal outside the class —
//! the reference simulator rejects it with `vlog-2745 "Expected #() syntax
//! as parameterized class prefix to '::'"`. A body-`parameter` class (not
//! `#(...)`-parameterized) and a `#(...)`-qualified reference stay legal.

use xezim::simulate;

#[test]
fn unqualified_param_class_scope_in_vardecl_init() {
    let src = r#"
class C #(int p = 3); endclass
module top; int x = C::p; initial $display("T ok"); endmodule
"#;
    let err = simulate(src, 10).err().expect("should be rejected at lint time");
    assert!(
        err.contains("parameterized class 'C' needs a parameter value list"),
        "unexpected error: {err}"
    );
}

#[test]
fn qualified_param_class_scope_is_legal() {
    let src = r#"
class C #(int p = 3); endclass
module top; int x = C#(1)::p + C#(2)::p; initial $display("T ok %0d", x); endmodule
"#;
    let sim = simulate(src, 100).expect("legal under §8.25.1");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok 3"),
        "unexpected output: {:?}",
        sim.output
    );
}

#[test]
fn body_parameter_class_scope_is_legal() {
    // A `parameter` declared in the class BODY (not a `#(...)` port) makes
    // the class non-parameterized for scope purposes; `C::p` is legal.
    let src = r#"
class C; parameter int p = 3; endclass
module top; int x = C::p; initial $display("T ok %0d", x); endmodule
"#;
    let sim = simulate(src, 100).expect("legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok 3"),
        "unexpected output: {:?}",
        sim.output
    );
}