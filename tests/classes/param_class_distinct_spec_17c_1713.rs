//! Item 17c (§8.25) of #1713: distinct specializations of a parameterized
//! class are distinct handle types for assignment. `C#(1) a; C#(2) b = new;
//! a = b;` is an illegal assignment (the reference simulator rejects it with
//! "Illegal assignment to class ...::C #(1) from class ...::C #(2)"). A bare
//! `C` handle is the *default* specialization, so `C` also differs from any
//! non-default `C#(x)`, while `C#(1)` ↔ `C` (default 1) stays legal.

use xezim::simulate;

fn reject(name: &str, src: &str) {
    let err = simulate(src, 10).err().unwrap_or_else(|| {
        panic!("{name}: expected lint-time rejection, but simulate succeeded")
    });
    assert!(
        err.contains("distinct specializations of a parameterized class need $cast"),
        "{name}\nunexpected error: {err}"
    );
}

fn passes(name: &str, src: &str) {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(
        sim.output.iter().any(|o| o.message == "T ok"),
        "{name}: expected T ok, got {:?}",
        sim.output
    );
}

#[test]
fn distinct_int_specializations_rejected() {
    reject(
        "C#(1) from C#(2)",
        r#"
class C #(int W = 1); endclass
module top;
  C#(1) a; C#(2) b = new;
  initial begin a = b; $display("T ok"); end
endmodule
"#,
    );
}

#[test]
fn same_specialization_is_legal() {
    passes(
        "C#(1) from C#(1)",
        r#"
class C #(int W = 1); endclass
module top; C#(1) a = new; C#(1) b = new; initial begin a = b; $display("T ok"); end
endmodule
"#,
    );
}

#[test]
fn bare_class_is_the_default_specialization() {
    // §8.25: a bare `C` is `C#(1)` (the default), so it differs from a
    // `C#(2)` handle in BOTH directions.
    reject(
        "C from C#(2) (default 1)",
        r#"
class C #(int W = 1); endclass
module top; C a = new; C#(2) b; initial begin b = a; $display("T ok"); end
endmodule
"#,
    );
    reject(
        "C#(2) from C (default 1)",
        r#"
class C #(int W = 1); endclass
module top; C a = new; C#(2) b = new; initial begin a = b; $display("T ok"); end
endmodule
"#,
    );
}

#[test]
fn bare_class_and_its_default_specialization_are_legal() {
    passes(
        "C ↔ C#(1) (default 1)",
        r#"
class C #(int W = 1); endclass
module top; C a = new; C#(1) b = new; initial begin a = b; b = a; $display("T ok"); end
endmodule
"#,
    );
}

#[test]
fn distinct_type_specializations_rejected() {
    reject(
        "C#(int) from C#(bit)",
        r#"
class C #(type T = int); endclass
module top; C#(int) a; C#(bit) b = new; initial begin a = b; $display("T ok"); end
endmodule
"#,
    );
}