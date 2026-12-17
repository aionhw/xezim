//! §10.6.2 (IEEE 1800-2023) `release` races against the EVENT_EDGE snapshot
//! skip. When a forced signal's value changes outside normal edge processing —
//! a `release` mid-cycle — the "Q provably unchanged" skip invariant breaks
//! for any flop whose clock/data/output depends on the released signal. The
//! targeted release-invalidation must re-arm the affected flop blocks so the
//! next `posedge` re-drives the released output instead of skipping it and
//! leaving Q stuck at the forced value.
//!
//! All expected lines are byte-for-byte validated against reference
//! simulators.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_proc_assign_release_edge_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Run `src` with top `top`, returning the simulation's `R|` lines.
fn run(tag: &str, src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "xezim failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

/// Release a forced FLOP OUTPUT whose data input stays constant: the block
/// that writes `q` must be re-armed or `q` would be left at the forced value
/// on the next edge (nothing else changed `d`, so the snapshot skip would
/// swallow the fire).
#[test]
fn release_flop_output_recovers_with_constant_data() {
    let src = r#"
module top;
  logic clk = 0;
  logic q = 0;
  logic d = 0;
  always #5 clk = ~clk;
  always @(posedge clk) q <= d;
  initial begin
    @(posedge clk);
    // Force q, run a couple of edges while d stays 0 (skip states), then
    // release mid-cycle. The next posedge must re-drive q = d = 0.
    force q = 1;
    @(posedge clk);
    @(posedge clk);
    #1 release q;
    #1 $display("R| after_release=%0d", q);
    @(posedge clk);
    #1 $display("R| next_edge=%0d", q);
    @(posedge clk);
    #1 $display("R| later_edge=%0d", q);
    $finish;
  end
endmodule
"#;
    let got = run("flop_output_constant_data", src);
    // After release q still reads the forced value until the next edge
    // re-drives it; then d=0 => q=0 on both subsequent edges.
    assert_eq!(
        got,
        vec![
            "after_release=1".to_string(),
            "next_edge=0".to_string(),
            "later_edge=0".to_string(),
        ],
        "q must recover to d=0 after release of a forced flop output"
    );
}

/// The release invalidates, the fanout-scoped path must also catch a MISB
/// (multiple-input) synthetic clock even when `d` is constant.
#[test]
fn release_ilinitialized_flop_recovers() {
    let src = r#"
module top;
  logic clk = 0;
  logic rst = 0;
  logic q = 0;
  always #5 clk = ~clk;
  always @(posedge clk or negedge rst) begin
    if (!rst) q <= 0;
    else q <= q;
  end
  initial begin
    force q = 1;
    @(posedge clk);
    #1 release q;
    @(posedge clk);
    #1 $display("R| q=%0d", q);
    $finish;
  end
endmodule
"#;
    let got = run("else_flop_constant", src);
    // q<=q with q released back to 0 (initialized 0): stays 0.
    assert_eq!(got, vec!["q=0".to_string()]);
}

/// Release of a combinational net feeding a flop's data path must re-arm the
/// downstream flop (comb-fanout closure), so the freshly released value is
/// captured on the next edge.
#[test]
fn release_comb_feeding_flop_captures_new_value() {
    let src = r#"
module top;
  logic clk = 0;
  logic src0 = 0;
  logic x = 1;
  logic q = 0;
  logic w;
  logic and_out;
  // w is a net driven to 0 by the continuous assign below.
  assign w = src0;
  assign and_out = w & x;
  always #5 clk = ~clk;
  always @(posedge clk) q <= and_out;
  initial begin
    @(posedge clk);
    force w = 1;
    @(posedge clk);
    #1 release w;      // w returns to its driver value 0
    #1 $display("R| comb_after_release=%0d", and_out);
    @(posedge clk);    // q <= and_out = 0
    #1 $display("R| q_after_release=%0d", q);
    $finish;
  end
endmodule
"#;
    let got = run("comb_feeding_flop", src);
    assert_eq!(
        got,
        vec![
            "comb_after_release=0".to_string(),
            "q_after_release=0".to_string(),
        ],
        "released comb net feeding a flop must propagate to q on the next edge"
    );
}