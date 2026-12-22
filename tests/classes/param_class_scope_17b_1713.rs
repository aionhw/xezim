//! Item 17 (§8.25) of #1713: a bare unqualified scope reference to a
//! parameterized class's member (`C::p`). §8.25.1 forbids this outside
//! the class's own declaration even when every parameter has a default
//! (its example makes `C::p` illegal and `C#()::p` legal), and an
//! earlier version of this test asserted that rejection, following the
//! reference simulator. It is now accepted as a compatibility
//! divergence — widely used library code writes `uvm_config_db::exists`
//! — binding the default specialization, so `C::p` reads like `C#()::p`.
//! Only a parameter without a default leaves no specialization for the
//! bare name to denote, and then `#(...)` is required. A
//! body-`parameter` class (not `#(...)`-parameterized) and a
//! `#(...)`-qualified reference stay legal.

use xezim::simulate;

#[test]
fn unqualified_param_class_scope_with_default_is_legal() {
    let src = r#"
class C #(int p = 3); endclass
module top; int x = C::p; initial $display("T ok %0d", x); endmodule
"#;
    let sim = simulate(src, 100).expect("accepted as the default specialization (compatibility divergence)");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok 3"),
        "unexpected output: {:?}",
        sim.output
    );
}

#[test]
fn unqualified_param_class_scope_without_default_is_rejected() {
    let src = r#"
class C #(int p); endclass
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