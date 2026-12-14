//! §10.6.1 / §10.6.2 (IEEE 1800-2023): procedural continuous `assign` and
//! `force` are TWO INDEPENDENT override layers. `force` sits ABOVE the
//! procedural `assign`:
//!   * `release` re-establishes a surviving procedural `assign`;
//!   * a procedural `assign` never overwrites an active `force`;
//!   * `deassign` never releases an active `force`.
//!
//! All expected lines are byte-for-byte validated against reference
//! simulators.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_proc_assign_force_{}_{}", tag, std::process::id()));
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
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

#[test]
fn force_release_reestablishes_assign() {
    let src = r#"
module top;
  logic [7:0] q;
  logic [7:0] a, b;
  initial begin
    a = 8'h01; b = 8'h00;
    // Force overrides the assign; release restores it (LRM §10.6).
    assign q = a;
    force q = b;
    a = 8'h02;   // assign would want q=2, but force holds 0
    b = 8'h07;   // force now 7
    release q;   // assign q=a resumes; a=2 -> q=2
    #1 $display("R| it1=%0h", q);

    // A procedural assign never overwrites an active force.
    force q = 8'h00;
    assign q = 8'h01;
    #1 $display("R| it2=%0h", q);

    // Deassign leaves the active force intact; a later assign still loses
    // to the force, and release then re-establishes that assign.
    force q = 8'h0A;
    deassign q;
    assign q = 8'h05;
    #1 $display("R| it3=%0h", q);
    release q;
    #1 $display("R| it4=%0h", q);
    $finish;
  end
endmodule
"#;
    let got = run("force_release_assign", src);
    assert_eq!(
        got,
        vec!["it1=2", "it2=0", "it3=a", "it4=5"],
        "force and procedural assign must act as two independent override layers"
    );
}

#[test]
fn expression_assign_resumes_after_force_release() {
    // An expression-backed procedural assign keeps re-evaluating while its
    // operands change, even under a force; once the force releases, the
    // fresh value drives.
    let src = r#"
module top;
  logic [7:0] q;
  logic [7:0] s;
  initial begin
    s = 8'h00;
    assign q = ~s;
    force q = 8'hAA;
    s = 8'h01;   // assign would want q=FE, but force holds AA
    #1 $display("R| under=%0h", q);
    release q;   // assign q=~s resumes; s=1 -> q=FE
    #1 $display("R| after=%0h", q);
    s = 8'h03;   // assign tracks: q=FC
    #1 $display("R| tracked=%0h", q);
    $finish;
  end
endmodule
"#;
    let got = run("expr_resume_after_release", src);
    assert_eq!(
        got,
        vec!["under=aa", "after=fe", "tracked=fc"],
        "an expression-RHS procedural assign must resume and keep tracking after release"
    );
}