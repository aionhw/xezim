//! §29.7 sequential UDP `initial` state preservation at t=0 (clause 29 audit
//! PR 4). The LRM initial statement sets the output port when simulation
//! begins; a `let any_change = first || ...` eager first-evaluation previously
//! forced a no-match→x result when every input still sat at x, clobbering the
//! `initial q=...` value (e.g. a DFF with `initial q=1` and `clk=x, d=x` became
//! q=x). The first evaluation now runs a sequential UDP only when some input
//! holds a real (0/1) value or a real x→0/x→1 edge fires, so the initial state
//! survives. Validated byte-for-byte against the reference simulator on both
//! the LUT and row-fallback paths.

use xezim::simulate;

/// LUT path: a sequential DFF with `initial q=1'b1` retains 1 while both
/// inputs stay x, then correctly samples a real rising edge.
#[test]
fn initial_state_survives_t0_while_inputs_are_x_lut() {
    let src = r#"
primitive dff (q, clk, d);
  output q; reg q;
  input clk, d;
  initial q = 1'b1;
  table
    r 0 : ? : 0;
    r 1 : ? : 1;
    f ? : ? : -;
  endtable
endprimitive
module top;
  reg clk, d;
  wire q;
  dff u (q, clk, d);
  initial begin
    #1 $display("I|t1 q=%b", q);  // clk=x, d=x -> initial 1 survives
    #4 $display("I|t5 q=%b", q);  // still x inputs -> retains 1
    d = 0; #1 clk = 0; #1 $display("I|clk0 q=%b", q); // real value, no row match -> x
    d = 1; clk = 1; #1 $display("I|rise q=%b", q);    // x->1 edge with d=1 -> 1
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("initial survival must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("I|"))
        .collect();
    assert_eq!(
        got,
        ["I|t1 q=1", "I|t5 q=1", "I|clk0 q=x", "I|rise q=1"]
    );
}

/// A real input value at t=0 still routes normally: the DFF with `initial q=1`
/// and clk driven to 0 at t=0 has no matching row, so the output becomes x
/// (matching the reference), and a later rising edge samples correctly.
#[test]
fn real_input_at_t0_clobbers_initial_matching_reference() {
    let src = r#"
primitive dff (q, clk, d);
  output q; reg q;
  input clk, d;
  initial q = 1'b1;
  table
    r 0 : ? : 0;
    r 1 : ? : 1;
    f ? : ? : -;
  endtable
endprimitive
module top;
  reg clk, d;
  wire q;
  dff u (q, clk, d);
  initial begin
    clk = 0; d = 1;
    #1 $display("C|t1 q=%b", q);  // clk=0 real, no row -> x
    clk = 1; #1 $display("C|rise q=%b", q); // rise with d=1 -> 1
    clk = 0; #1 $display("C|fall q=%b", q); // fall, d=1 -> hold -> 1
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("real-input t=0 eval must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("C|"))
        .collect();
    assert_eq!(got, ["C|t1 q=x", "C|rise q=1", "C|fall q=1"]);
}

/// Row-fallback path (6 inputs => no LUT): `initial q=1` survives t=0 while
/// every input stays x, and a later clk rise with the decoders still x gives x.
#[test]
fn initial_state_survives_t0_on_row_fallback_path() {
    let src = r#"
primitive dff6 (q, clk, i1, i2, i3, i4, i5);
  output q; reg q;
  input clk, i1, i2, i3, i4, i5;
  initial q = 1'b1;
  table
    r 0 0 0 0 0 : ? : 0;
    r 1 0 0 0 0 : ? : 1;
    f ? ? ? ? ? : ? : -;
  endtable
endprimitive
module top;
  reg clk, i1, i2, i3, i4, i5;
  wire q;
  dff6 u (q, clk, i1, i2, i3, i4, i5);
  initial begin
    #3 $display("R|t3 q=%b", q);
    #3 $display("R|t6 q=%b", q);
    clk = 1; #1 $display("R|rise q=%b", q); // rise w/ decoders x -> x
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("fallback initial survival must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("R|"))
        .collect();
    assert_eq!(got, ["R|t3 q=1", "R|t6 q=1", "R|rise q=x"]);
}

/// A combinational UDP still establishes its t=0 output through the eager first
/// evaluation (the fix is scoped to sequential UDPs only).
#[test]
fn combinational_udp_still_establishes_t0_output() {
    let src = r#"
primitive and2 (q, a, b);
  output q;
  input a, b;
  table
    0 ? : 0 ;
    ? 0 : 0 ;
    1 1 : 1 ;
  endtable
endprimitive
module top;
  reg a, b;
  wire q;
  and2 u (q, a, b);
  initial begin
    a = 0; b = 1; #1 $display("G|01 q=%b", q);  // 0 ? -> 0
    b = 0; #1 $display("G|00 q=%b", q);  // ? 0 -> 0
    a = 1; b = 1; #1 $display("G|11 q=%b", q);  // 1 1 -> 1
    a = 1; b = 0; #1 $display("G|10 q=%b", q);  // ? 0 -> 0
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("combinational UDP t=0 must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("G|"))
        .collect();
    assert_eq!(got, ["G|01 q=0", "G|00 q=0", "G|11 q=1", "G|10 q=0"]);
}
/// §29.7 Example 2 shape: the `? *` row holds the initial state when the
/// data terminal takes its first real value at t=0 (x-to-0 is a transition),
/// with and without an instance delay (the delay does not delay the initial
/// value, and must not later drive the no-match x either).
#[test]
fn initial_state_holds_through_data_transition_at_t0() {
    let src = r#"
primitive dff1 (q, clk, d);
  input clk, d;
  output q; reg q;
  initial q = 1'b1;
  table
    r 0 : ? : 0;
    r 1 : ? : 1;
    f ? : ? : -;
    ? * : ? : -;
  endtable
endprimitive
module top;
  logic clk = 0, d = 0;
  wire q0, q4, qb;
  dff1 g0 (q0, clk, d);
  dff1 #(4) g4 (q4, clk, d);
  not #5 g5 (qb, q4);
  initial begin
    #1 $display("H|t1 q0=%b q4=%b", q0, q4);
    #9 $display("H|t10 q0=%b q4=%b qb=%b", q0, q4, qb);
    clk = 1;
    #10 $display("H|rise q0=%b q4=%b", q0, q4);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("initial hold must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("H|"))
        .collect();
    assert_eq!(
        got,
        ["H|t1 q0=1 q4=1", "H|t10 q0=1 q4=1 qb=0", "H|rise q0=0 q4=0"]
    );
}
