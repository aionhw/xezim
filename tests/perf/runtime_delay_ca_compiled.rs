//! §10.3.3: a continuous assignment with one run-time delay, such as
//! `#(d)` with a `real d`, to a whole net or a constant select of a vector
//! (a literal index read at its own width and sign, §11.5.1),
//! and a whole-net assignment with an explicit `#N`, run as compiled
//! bytecode (`BlockingAssignDelayedReg`, `BlockingAssignDelayedSliceReg`,
//! `BlockingAssignDelayed`) instead of the AST interpreter, which resolved
//! the delay variable by name and re-derived its module's precision on every
//! evaluation. The profile's
//! `settle_ca` count is the number of interpreted continuous-assignment
//! evaluations: none here by default. `XEZIM_DELAYED_CA_BYTECODE=0` keeps
//! the interpreter, which must print the same lines.
use std::process::Command;

const DESIGN: &str = include_str!("../lrm/sv/10.3.3_runtime_delay.sv");

const CONSTANT_DELAYS: &str = r#"
`timescale 1ns / 1ps
module cdl;
  logic a = 0;
  wire y, z;
  assign #2 y = a;
  assign #(1.5) z = ~a;
  initial begin
    #5 a = 1;
    #1 a = 0;
    #1 $display("T|c|a|y=%b z=%b", y, z);
    #3 a = 1;
    #1.6 $display("T|c|b|y=%b z=%b", y, z);
    #0.5 $display("T|c|c|y=%b z=%b", y, z);
    $finish;
  end
endmodule
"#;

fn run(src: &str, top: &str, interpreted: bool) -> (Vec<String>, u64) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_runtime_delay_ca_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", top, "--no-cache"])
        .arg(dir.join("design.sv"))
        .env("XEZIM_PROFILE_TIMING", "1");
    if interpreted {
        cmd.env("XEZIM_DELAYED_CA_BYTECODE", "0");
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines = text
        .lines()
        .filter_map(|l| l.find("T|").map(|i| l[i..].to_string()))
        .collect();
    // `[PROF] settle_dc=...ms(N) settle_ca=...ms(N) settle_ab=...ms(N)`
    let interpreted_evals = text
        .lines()
        .filter(|l| l.starts_with("[PROF]"))
        .flat_map(str::split_whitespace)
        .find_map(|w| {
            let count = w.strip_prefix("settle_ca=")?.split_once('(')?.1;
            count.strip_suffix(')')?.parse().ok()
        })
        .unwrap_or_else(|| panic!("missing settle_ca:\n{text}"));
    (lines, interpreted_evals)
}

fn check(src: &str, top: &str, expected: &[&str]) {
    let (compiled, compiled_evals) = run(src, top, false);
    let (interpreted, interpreted_evals) = run(src, top, true);
    assert_eq!(compiled, expected, "compiled delayed assignments");
    assert_eq!(interpreted, expected, "interpreted delayed assignments");
    assert!(
        interpreted_evals > 0,
        "XEZIM_DELAYED_CA_BYTECODE=0 should keep the interpreter"
    );
    assert_eq!(
        compiled_evals, 0,
        "{compiled_evals} delayed continuous-assignment evaluations were interpreted"
    );
}

#[test]
fn runtime_delay_assignments_run_compiled() {
    check(
        DESIGN,
        "rtd",
        &[
            "T|prec|a|yc=1 yf=0",
            "T|prec|b|yc=1 yf=1",
            "T|inertial|a|yp=0 yh=0",
            "T|inertial|b|yp=0 yh=1",
            "T|inertial|c|yp=1 yh=1",
            "T|newdelay|a|yq=0",
            "T|newdelay|b|yq=1",
            "T|newdelay|c|yq=1",
            "T|newdelay|d|yq=0",
            "T|xdelay|yr=1",
            "T|vector|a|yv=01",
            "T|vector|b|yv=06",
            "T|real|a|yrr=1",
            "T|real|b|yrr=4",
            "T|slice|a|sv=1zzz01z0 rv=0_10",
            "T|slice|b|sv=0zzz01z1 rv=1_10",
            "T|slice|c|sv=0zzz10z1 rv=1_01",
            "T|slice|d|sv=0zzz10z1 rv=1_01",
            "T|slice|e|sv=1zzz10z0 rv=0_01",
            "T|lit|a|nb=zzzzzzzz0zzz ni=zzzzzzzzz01z nd=zzzzzz10zzzz nr=zzzzzz010zzz",
            "T|lit|b|nb=zzzzzzzz0zzz ni=zzzzzzzzz01z nd=zzzzzz10zzzz nr=zzzzzz010zzz",
            "T|lit|c|nb=zzzzzzzz1zzz ni=zzzzzzzzz10z nd=zzzzzz01zzzz nr=zzzzzz101zzz",
        ],
    );
}

#[test]
fn constant_delay_assignments_run_compiled() {
    check(
        CONSTANT_DELAYS,
        "cdl",
        &["T|c|a|y=0 z=1", "T|c|b|y=0 z=0", "T|c|c|y=1 z=0"],
    );
}
