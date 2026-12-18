//! IEEE 1800-2023 §4.7, §9.2: the order of the processes that start at time 0
//! is unspecified. By default each top-level module starts as one block, in
//! elaboration order, and arms its own event-headed `always` processes before
//! its other processes. `--time0-arm-all-roots-first`
//! (`XEZIM_TIME0_ARM_ALL_ROOTS_FIRST=1`) arms those of every top before the
//! other processes of any top, so an `always @(e)` in one top sees an
//! `initial` block in an earlier top write `e` at time 0.

use std::process::Command;

/// `ta`'s `initial` writes `ta.go` at time 0. `tb`'s `always` can suspend,
/// so it runs as a process and sees the write only if it has armed first.
const TWO_TOPS_SV: &str = r#"
`timescale 1ns/1ns
module ta;
  logic go;
  initial go = 1'b1;
endmodule
module tb;
  int seen = 0;
  always @(ta.go) begin seen++; #1; end
  initial begin
    #2 $display("seen=%0d", seen);
    $finish;
  end
endmodule
"#;

fn run(name: &str, flags: &[&str], env: &[(&str, &str)]) -> String {
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("time0_arm_all_roots_first");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, TWO_TOPS_SV).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", path.to_str().unwrap()])
        .args(flags)
        .env_remove("XEZIM_TIME0_ARM_ALL_ROOTS_FIRST")
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

/// Default: `ta`'s `initial` runs before `tb`'s `always` has armed, so `tb`
/// misses the time-0 change of `ta.go`.
#[test]
fn later_top_misses_earlier_tops_time0_write_by_default() {
    let text = run("default", &[], &[]);
    assert!(text.contains("seen=0"), "{text}");
}

/// The flag arms `tb`'s `always @(ta.go)` before `ta`'s `initial` writes it.
#[test]
fn flag_arms_every_tops_event_heads_first() {
    let text = run("flag", &["--time0-arm-all-roots-first"], &[]);
    assert!(text.contains("seen=1"), "{text}");
}

/// `XEZIM_TIME0_ARM_ALL_ROOTS_FIRST=1` does the same.
#[test]
fn env_var_arms_every_tops_event_heads_first() {
    let text = run("env", &[], &[("XEZIM_TIME0_ARM_ALL_ROOTS_FIRST", "1")]);
    assert!(text.contains("seen=1"), "{text}");
}
