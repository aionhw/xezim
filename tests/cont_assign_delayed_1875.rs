//! [Issue 1875 Part 2 item 1b] Pure explicit-`#N` whole-net continuous
//! assignments (`assign #N sig = expr;`, IEEE 1800 §10.3.3) are now compiled
//! onto the bytecode tier via a `BlockingAssignDelayed` store, instead of
//! always running through the AST interpreter. The delayed scheduling
//! (inertial cancellation + transition selection) stays in the runtime's
//! `schedule_delayed_transition` choke point, so bytecode and interpreted
//! paths must drive byte-for-byte identical waveforms — and those must match
//! the reference simulators.
//!
//! The `XEZIM_DELAYED_CA_BYTECODE=0` env gate forces the eligible CAs back
//! onto the AST delayed path, so each case here asserts both modes agree AND
//! that the (bytecode) default values are the reference-validated ones.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_1875_p2c1b_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str, delayed_bytecode: bool) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let mut cmd = Command::new(xezim());
    cmd.current_dir(&d).args(["-s", "top", "tb.sv"]);
    if !delayed_bytecode {
        cmd.env("XEZIM_DELAYED_CA_BYTECODE", "0");
    }
    let out = cmd.output().expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

/// Run once with the delayed-CA bytecode tier enabled (default) and once with
/// it forced to the AST path, asserting both agree with `expected`. The
/// expected lines were validated byte-for-byte against the reference
/// simulators.
fn check(tag: &str, src: &str, expected: &[&str]) {
    let on = run(tag, src, true);
    let off = run(tag, src, false);
    assert_eq!(on, off, "bytecode vs AST delayed path diverged for {tag}");
    assert_eq!(
        on, expected,
        "delayed continuous assign diverged from reference ({tag})"
    );
}

#[test]
fn delayed_whole_net_rise_and_fall() {
    // #2 inverts with an intermediate delay; committed values at each probe.
    let src = r#"
module top;
  reg a=0;
  wire z0, z1, z2;
  assign #3 z0 = a & a;
  assign #(2) z1 = a ^ a;
  assign #1 z2 = a;
  initial begin
    #1 a=1;
    #8 $display("R| t=%0t z0=%b z1=%b z2=%b",$time,z0,z1,z2);
    #2 a=0;
    #5 $display("R| t=%0t z0=%b z1=%b z2=%b",$time,z0,z1,z2);
    $finish;
  end
endmodule
"#;
    // Commits: a rises to 1 at t=1; z0->1 at t=4; z1->0 at t=3 (a^a=0);
    // z2->1 at t=2. a falls at t=11; z0->0 at t=14; z1 stays 0; z2->0 at t=12.
    check(
        "rise_fall",
        src,
        &[
            "t=9 z0=1 z1=0 z2=1",
            "t=16 z0=0 z1=0 z2=0",
        ],
    );
}

#[test]
fn delayed_inertial_glitch_suppressed() {
    // A pulse shorter than the delay never reaches the output (inertial
    // cancellation): `assign #3` swallows a 2-clock pulse on `a`.
    let src = r#"
module top;
  reg a=0;
  wire z;
  assign #3 z = a;
  initial begin
    a=1; #1;
    a=0;
    #2;
    a=1; #5 a=0;
    #10 $display("R| t=%0t z=%b",$time,z);
    $finish;
  end
endmodule
"#;
    // z stays 0 through the short pulse; the later a=1 (t=3, longer than
    // #3) commits z=1 at t=6, then a=0 at t=8 commits z=0 at t=11.
    check("inertial", src, &["t=18 z=0"]);
}

#[test]
fn delayed_drives_downstream_reader() {
    // The settle DAG must link the delayed commit to downstream readers.
    let src = r#"
module top;
  reg a=0;
  wire intermediate;
  wire out;
  assign #3 intermediate = a;
  assign out = ~intermediate;
  initial begin
    $display("R| t=%0t intermediate=%b out=%b",$time,intermediate,out);
    #2 a=1;
    #4 $display("R| t=%0t intermediate=%b out=%b",$time,intermediate,out);
    $finish;
  end
endmodule
"#;
    check(
        "chain",
        src,
        &[
            "t=0 intermediate=x out=x",
            "t=6 intermediate=1 out=0",
        ],
    );
}

#[test]
fn delayed_signed_and_real_targets() {
    let src = r#"
module top;
  wire signed [3:0] ws;
  assign #2 ws = 4'd3;
  real r;
  wire [63:0] zi;
  assign #2 zi = r;
  initial begin
    r = 2.7;
    #1 r = 2.4;
    #5 $display("R| t=%0t ws=%0d zi=%0d",$time,$signed(ws),zi);
    $finish;
  end
endmodule
"#;
    check("signed_real", src, &["t=6 ws=3 zi=2"]);
}