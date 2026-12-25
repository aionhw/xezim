//! IEEE 1800-2023 §3.14.2, §3.14.3, §20.3.1: edge blocks in instances of
//! modules with different timescales, each re-armed by a compiled delayed
//! write (`t <= #d t + 1`, a real delay rounded to its module's precision)
//! and reading `$realtime`, wake in the same time steps. A delay and a time
//! read take the scope of the block that runs them, whichever scope ran
//! last: the timescale lookup remembers only the last scope it answered,
//! and these blocks are dispatched with the timescale scope alone (no
//! activation-scope or name-hint set-up), so a stale answer or a missing
//! scope would move a wake or misprint a stamp. The `%m` and cross-instance
//! reads of the printing blocks check the name-resolution state those
//! blocks leave behind.
//!
//! The output is the one the design printed before either change, and the
//! same with the delayed write interpreted and with the two-state executor
//! off.

use std::process::Command;

const DESIGN: &str = r#"`timescale 1ns/100ps
module fine;
  int t = 0;
  real stamp = 0.0;
  always @(t) begin
    if (t < 6) t <= #1.55 t + 1;
    stamp = $realtime;
  end
  always @(stamp) $display("CHECK %m t=%0d stamp=%0.3f", t, stamp);
  initial #1 t = 1;
endmodule

`timescale 1us/1ns
module coarse;
  int t = 0;
  real stamp = 0.0;
  always @(t) begin
    if (t < 4) t <= #0.0015 t + 1;
    stamp = $realtime;
  end
  always @(stamp) $display("CHECK %m t=%0d stamp=%0.6f", t, stamp);
  initial #0.001 t = 1;
endmodule

`timescale 1ns/1ns
module top;
  int t = 0;
  real stamp = 0.0;
  fine f1();
  coarse c1();
  fine f2();
  always @(t) begin
    if (t < 8) t <= #2.5 t + 1;
    stamp = $realtime;
  end
  always @(stamp) $display("CHECK %m t=%0d stamp=%0.3f f1.t=%0d c1.t=%0d", t, stamp, f1.t, c1.t);
  initial begin
    #1 t = 1;
    #40 $display("CHECK done top=%0d f1=%0d f2=%0d c1=%0d", t, f1.t, f2.t, c1.t);
    $finish;
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    "CHECK top.f1 t=1 stamp=1.000",
    "CHECK top.c1 t=1 stamp=0.001000",
    "CHECK top.f2 t=1 stamp=1.000",
    "CHECK top t=1 stamp=1.000 f1.t=1 c1.t=1",
    "CHECK top.f1 t=2 stamp=2.600",
    "CHECK top.f2 t=2 stamp=2.600",
    "CHECK top.c1 t=2 stamp=0.003000",
    "CHECK top t=2 stamp=4.000 f1.t=2 c1.t=2",
    "CHECK top.f1 t=3 stamp=4.200",
    "CHECK top.f2 t=3 stamp=4.200",
    "CHECK top.c1 t=3 stamp=0.005000",
    "CHECK top.f1 t=4 stamp=5.800",
    "CHECK top.f2 t=4 stamp=5.800",
    "CHECK top t=3 stamp=7.000 f1.t=4 c1.t=4",
    "CHECK top.c1 t=4 stamp=0.007000",
    "CHECK top.f1 t=5 stamp=7.400",
    "CHECK top.f2 t=5 stamp=7.400",
    "CHECK top.f1 t=6 stamp=9.000",
    "CHECK top.f2 t=6 stamp=9.000",
    "CHECK top t=4 stamp=10.000 f1.t=6 c1.t=4",
    "CHECK top t=5 stamp=13.000 f1.t=6 c1.t=4",
    "CHECK top t=6 stamp=16.000 f1.t=6 c1.t=4",
    "CHECK top t=7 stamp=19.000 f1.t=6 c1.t=4",
    "CHECK top t=8 stamp=22.000 f1.t=6 c1.t=4",
    "CHECK done top=8 f1=6 f2=6 c1=4",
];

fn run(env: &[(&str, &str)]) -> Vec<String> {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_scoped_ts_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path);
    for v in [
        "XEZIM_JIT",
        "XEZIM_AOT",
        "XEZIM_TWO_STATE",
        "XEZIM_NBA_DELAY_BYTECODE",
        "XEZIM_PROC_FSM",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "simulation failed:\n{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text.lines()
        .filter(|l| l.starts_with("CHECK "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn scoped_timescales_of_compiled_delays_and_time_reads() {
    assert_eq!(run(&[]), EXPECTED);
}

#[test]
fn scoped_timescales_match_the_interpreted_delayed_write() {
    assert_eq!(run(&[("XEZIM_NBA_DELAY_BYTECODE", "0")]), EXPECTED);
}

#[test]
fn scoped_timescales_match_the_four_state_vm() {
    assert_eq!(run(&[("XEZIM_TWO_STATE", "0")]), EXPECTED);
}
