//! §10.6.2 #1873 Item 5: a CONSTANT `force` (whose RHS has no operands, so
//! `active_force_exprs` stays empty) must still protect the target from
//! gate-lane / fused-batch commits. The fast-path gate is driven by the
//! override maps (`forced_signals`/`forced_names`), not by
//! `active_force_exprs.is_empty()`.
//!
//! References validated bytes-for-bytes against reference simulators.

use super::assignment_runner::run;

#[test]
fn constant_force_survives_gate_driver_change() {
    let src = r#"
module top;
  logic a = 1'b1, b = 1'b0;
  wire w = a & b;              // gate lane: w = 0
  initial begin
    force w = 1'b1;            // CONSTANT force: active_force_exprs stays empty
    #1;
    b = 1'b1;                  // change gate operand under the force
    #1;
    $display("R| f1=%b", w);   // still forced = 1
    release w;
    #1;
    $display("R| r=%b", w);    // gate re-drives: a&b = 1
    $finish;
  end
endmodule
"#;
    let got = run("force_gate", src).join("\n");
    assert_eq!(got, "f1=1\nr=1", "{got}");
}

#[test]
fn constant_force_wide_gate_lane() {
    // A >64-bit wire takes `build_gate_lane`/`fused_bit_commit`, the paths
    // gated by `gate_lane_slow`; a constant force must still hold through a
    // drive change (active_force_exprs stays empty).
    let src = r#"
module top;
  logic [127:0] a = 128'h0, b = 128'h0;
  wire [127:0] w = a & b;     // wide combined gate lane
  initial begin
    force w = 128'hFF00FF00FF00FF00FF00FF00FF00FF00;
    #1;
    b = 128'hFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF;
    #1;
    $display("R| f1=%h", w);
    release w;
    #1;
    $display("R| r=%h", w);   // gate re-drives a&b
    a = 128'hFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF;
    #1;
    $display("R| ra=%h", w);
    $finish;
  end
endmodule
"#;
    let got = run("force_wide", src).join("\n");
    assert_eq!(
        got,
        "f1=ff00ff00ff00ff00ff00ff00ff00ff00\nr=00000000000000000000000000000000\nra=ffffffffffffffffffffffffffffffff",
        "{got}"
    );
}