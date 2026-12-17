//! §10.6.2 #1873 Item 5: a CONSTANT `force` (whose RHS has no operands, so
//! `active_force_exprs` stays empty) must still protect the target from
//! gate-lane / fused-batch commits. The fast-path gate is driven by the
//! override maps (`forced_signals`/`forced_names`), not by
//! `active_force_exprs.is_empty()`.
//!
//! References validated bytes-for-bytes against reference simulators.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_pa_force_const_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> String {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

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
    let got = run("force_gate", src);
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
    let got = run("force_wide", src);
    assert_eq!(
        got,
        "f1=ff00ff00ff00ff00ff00ff00ff00ff00\nr=00000000000000000000000000000000\nra=ffffffffffffffffffffffffffffffff",
        "{got}"
    );
}