//! Item 17a/17a2 (§8.25) of #1713: instantiating a parameterized class that
//! has a header parameter with NO default without supplying an override is
//! illegal. The reference simulator rejects both `D obj;` and `D#() obj;`
//! at elaboration with vsim-7039 "The parameter 'p' has not been given a
//! value." A bare self-reference inside the generic class body, and a class
//! whose parameters all have defaults, remain legal.

use xezim::simulate;

#[test]
fn parameterized_class_with_required_param_needs_override() {
    let src = r#"
class D #(int p); endclass
module top;
  D obj;
  initial $display("T ok");
endmodule
"#;
    let err = simulate(src, 10).err().expect("should be rejected at lint time");
    assert!(
        err.contains("required parameter 'p'"),
        "unexpected error: {err}"
    );
}

#[test]
fn empty_spec_parameterized_class_with_required_param_needs_override() {
    // §8.25 p. 206: `D#()` still does not supply the required `p`.
    let src = r#"
class D #(int p); endclass
module top;
  D#() obj;
  initial $display("T ok");
endmodule
"#;
    let err = simulate(src, 10).err().expect("should be rejected at lint time");
    assert!(
        err.contains("required parameter 'p'"),
        "unexpected error: {err}"
    );
}

#[test]
fn self_reference_in_generic_class_is_legal() {
    let src = r#"
class D #(int p); D selfref; endclass
module top; D#(1) d; initial $display("T ok"); endmodule
"#;
    let sim = simulate(src, 100).expect("self-reference is legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok"),
        "unexpected output: {:?}",
        sim.output
    );
}

#[test]
fn fully_defaulted_class_bare_use_is_legal() {
    let src = r#"
class C #(int p = 3); endclass
module top;
  C obj;
  initial begin obj = new(); $display("T ok"); end
endmodule
"#;
    let sim = simulate(src, 100).expect("defaults supply the parameter");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok"),
        "unexpected output: {:?}",
        sim.output
    );
}