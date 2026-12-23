//! IEEE 1800-2017 §20.3.1–§20.3.3: `$time`, `$stime` and `$realtime` read
//! the simulation time in the time unit of the module that calls them;
//! `$time` and `$stime` round it to an integer (a half unit rounds up),
//! `$stime` keeps the low 32 bits and `$realtime` is the exact real.
//!
//! The reads compile to bytecode, so they are checked where compiled code
//! runs them: an edge-triggered `always` block and a timed `always begin
//! #(d) ... end` loop, on the default path and with `XEZIM_PROC_FSM=1`,
//! where the timed loop becomes a process state machine (§9.2.2). The
//! expected values are the interpreter's.

use std::process::Command;

fn checks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("CHECK ").map(str::to_owned))
        .collect();
    out.sort_unstable();
    out
}

fn simulate_checks(source: &str) -> Vec<String> {
    let sim = xezim::simulate(source, 10_000_000_000).expect("simulate");
    let mut out: Vec<String> = sim
        .output
        .iter()
        .filter_map(|line| {
            line.message
                .trim()
                .strip_prefix("CHECK ")
                .map(str::to_owned)
        })
        .collect();
    out.sort_unstable();
    out
}

/// Run `source` with process state machines enabled and return the CHECK
/// lines and the process-FSM report.
fn fsm_run(source: &str, tag: &str) -> (Vec<String>, String) {
    let path = std::env::temp_dir().join(format!(
        "xezim-compiled-time-reads-{}-{}.sv",
        tag,
        std::process::id()
    ));
    std::fs::write(&path, source).expect("write source");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env("XEZIM_PROC_FSM", "1")
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .arg("--no-cache")
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(path);
    let output = output.expect("run xezim");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    (checks(&stdout), stderr)
}

fn check(source: &str, tag: &str, expected: &[&str], fsms: usize) {
    let mut expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    expected.sort_unstable();
    assert_eq!(simulate_checks(source), expected, "default path");
    let (observed, report) = fsm_run(source, tag);
    assert_eq!(observed, expected, "process FSM path\n{report}");
    // Every timed loop, the time-reading ones included, is a process FSM.
    assert!(!report.contains("SystemCall_other"), "{report}");
    assert!(!report.contains("gated out"), "{report}");
    assert_eq!(
        report.matches("[PROC-FSM] registered").count(),
        fsms,
        "{report}"
    );
}

/// 1ns/1ps: non-integral `$realtime`, and `$time`/`$stime` rounding below,
/// at and above a half unit.
#[test]
fn time_reads_round_to_the_nanosecond() {
    check(
        r#"
`timescale 1ns/1ps
module tb;
  reg clk = 0;
  real d = 1.25;
  time et[0:3], lt[0:3], tsum = 0;
  int unsigned est[0:3], lst[0:3];
  real ert[0:3], lrt[0:3], rsum = 0.0;
  int ne = 0, nl = 0;
  bit hit = 0;
  always #1.5 clk = ~clk;
  always @(posedge clk)
    if (ne < 4) begin
      et[ne] = $time;
      est[ne] = $stime;
      ert[ne] = $realtime;
      tsum = tsum + $time;
      rsum = rsum + $realtime * 2.0;
      if ($realtime == 4.5) hit = 1;
      ne = ne + 1;
    end
  always begin
    #(d);
    if (nl < 4) begin
      lt[nl] = $time;
      lst[nl] = $stime;
      lrt[nl] = $realtime;
      nl = nl + 1;
    end
  end
  initial begin
    #12;
    $display("CHECK edge time=%0d,%0d,%0d,%0d stime=%0d,%0d,%0d,%0d realtime=%0.3f,%0.3f,%0.3f,%0.3f",
             et[0], et[1], et[2], et[3], est[0], est[1], est[2], est[3], ert[0], ert[1], ert[2], ert[3]);
    $display("CHECK edge sum time=%0d realtime=%0.3f hit=%0d", tsum, rsum, hit);
    $display("CHECK loop time=%0d,%0d,%0d,%0d stime=%0d,%0d,%0d,%0d realtime=%0.3f,%0.3f,%0.3f,%0.3f",
             lt[0], lt[1], lt[2], lt[3], lst[0], lst[1], lst[2], lst[3], lrt[0], lrt[1], lrt[2], lrt[3]);
    $finish;
  end
endmodule
"#,
        "ns",
        &[
            "edge time=2,5,8,11 stime=2,5,8,11 realtime=1.500,4.500,7.500,10.500",
            "edge sum time=26 realtime=48.000 hit=1",
            "loop time=1,3,4,5 stime=1,3,4,5 realtime=1.250,2.500,3.750,5.000",
        ],
        2,
    );
}

/// 1fs/1fs: the unit is the tick; `$stime` keeps the low 32 bits of a time
/// past 2**32 units (§20.3.2).
#[test]
fn time_reads_in_femtoseconds_and_stime_truncation() {
    check(
        r#"
`timescale 1fs/1fs
module tb;
  reg clk = 0;
  real d = 3000000000.0;
  time et[0:1], lt[0:1];
  int unsigned est[0:1], lst[0:1];
  real ert[0:1], lrt[0:1];
  int ne = 0, nl = 0;
  always #1777980 clk = ~clk;
  always @(posedge clk)
    if (ne < 2) begin
      et[ne] = $time;
      est[ne] = $stime;
      ert[ne] = $realtime;
      ne = ne + 1;
    end
  always begin
    #(d);
    if (nl < 2) begin
      lt[nl] = $time;
      lst[nl] = $stime;
      lrt[nl] = $realtime;
      nl = nl + 1;
    end
  end
  initial begin
    #6500000000;
    $display("CHECK edge time=%0d,%0d stime=%0d,%0d realtime=%0.1f,%0.1f",
             et[0], et[1], est[0], est[1], ert[0], ert[1]);
    $display("CHECK loop time=%0d,%0d stime=%0d,%0d realtime=%0.1f,%0.1f",
             lt[0], lt[1], lst[0], lst[1], lrt[0], lrt[1]);
    $finish;
  end
endmodule
"#,
        "fs",
        &[
            "edge time=1777980,5333940 stime=1777980,5333940 realtime=1777980.0,5333940.0",
            "loop time=3000000000,6000000000 stime=3000000000,1705032704 realtime=3000000000.0,6000000000.0",
        ],
        2,
    );
}

/// §3.14.2.2: an instance reads the time in its own module's unit (10ns
/// here) while the top reads nanoseconds, in edge blocks and timed loops
/// alike.
#[test]
fn time_reads_use_the_instance_time_unit() {
    check(
        r#"
module child;
  timeunit 10ns;
  timeprecision 1ps;
  reg clk = 0;
  real d = 0.25;
  time et[0:1], lt[0:3];
  real ert[0:1], lrt[0:3];
  int ne = 0, nl = 0;
  always #0.35 clk = ~clk;
  always @(posedge clk)
    if (ne < 2) begin
      et[ne] = $time;
      ert[ne] = $realtime;
      ne = ne + 1;
    end
  always begin
    #(d);
    if (nl < 4) begin
      lt[nl] = $time;
      lrt[nl] = $realtime;
      nl = nl + 1;
    end
  end
  initial begin
    #2;
    $display("CHECK %m edge time=%0d,%0d realtime=%0.3f,%0.3f", et[0], et[1], ert[0], ert[1]);
    $display("CHECK %m loop time=%0d,%0d,%0d,%0d realtime=%0.3f,%0.3f,%0.3f,%0.3f",
             lt[0], lt[1], lt[2], lt[3], lrt[0], lrt[1], lrt[2], lrt[3]);
  end
endmodule

module tb;
  timeunit 1ns;
  timeprecision 1ps;
  real d = 1.25;
  time lt[0:3];
  real lrt[0:3];
  int nl = 0;
  child u_child();
  always begin
    #(d);
    if (nl < 4) begin
      lt[nl] = $time;
      lrt[nl] = $realtime;
      nl = nl + 1;
    end
  end
  initial begin
    #25;
    $display("CHECK %m loop time=%0d,%0d,%0d,%0d realtime=%0.3f,%0.3f,%0.3f,%0.3f",
             lt[0], lt[1], lt[2], lt[3], lrt[0], lrt[1], lrt[2], lrt[3]);
    $finish;
  end
endmodule
"#,
        "scope",
        &[
            "tb.u_child edge time=0,1 realtime=0.350,1.050",
            "tb.u_child loop time=0,1,1,1 realtime=0.250,0.500,0.750,1.000",
            "tb loop time=1,3,4,5 realtime=1.250,2.500,3.750,5.000",
        ],
        4,
    );
}
