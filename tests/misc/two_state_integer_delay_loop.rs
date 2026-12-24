//! IEEE 1800-2023 §9.4.1, §3.14.2: a delay-loop process whose delays are
//! integral (`#1` where the time unit equals the precision, `#(n)` of an
//! integer variable) runs its wait-to-wait segments on the two-state
//! executor. Before, only a delay folded to a real tick constant lowered,
//! so a plain two-phase clock process (`always begin #1 phi1 = 1; #4 ...
//! end`) resumed on the four-state VM every time.
//!
//! Each design must print exactly what it prints with the process FSM's
//! two-state form off and with the two-state executor off. The cases cover
//! constant delays, a delay read from a variable that changes, `#0`, a
//! precision finer than the unit, a delay variable that holds x (the VM
//! takes the segment) and a signed delay variable (stays on the VM).

use std::process::Command;

fn run(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsidl_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("design.sv");
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path)
        .env("XEZIM_PROFILE_TIMING", "1");
    for v in [
        "XEZIM_JIT",
        "XEZIM_AOT",
        "XEZIM_TWO_STATE",
        "XEZIM_PROC_FSM",
        "XEZIM_PROC_FSM_TS",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn checks(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

fn evals(text: &str) -> u64 {
    text.split("two_state_evals=")
        .nth(1)
        .and_then(|t| t.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Runs `src` three ways and returns the default run's output.
fn differential(src: &str) -> String {
    let ts = run(src, &[]);
    let fsm_vm = run(src, &[("XEZIM_PROC_FSM_TS", "0")]);
    let off = run(src, &[("XEZIM_TWO_STATE", "0")]);
    let c = checks(&ts);
    assert!(!c.is_empty(), "no CHECK lines:\n{ts}");
    assert_eq!(
        c,
        checks(&fsm_vm),
        "two-state FSM vs VM FSM\n{ts}\n---\n{fsm_vm}"
    );
    assert_eq!(
        c,
        checks(&off),
        "two-state vs four-state VM\n{ts}\n---\n{off}"
    );
    ts
}

/// The non-overlapping two-phase clock of the clocked-RTL benchmark, with
/// a reader on each phase. The process is the only block with waits.
const TWO_PHASE: &str = r#"`timescale 1ns/1ns
module top;
  logic phi1 = 1'b0, phi2 = 1'b0;
  int n1 = 0, n2 = 0;
  always begin
    #1 phi1 = 1'b1;
    #4 phi1 = 1'b0;
    #1 phi2 = 1'b1;
    #4 phi2 = 1'b0;
  end
  always @(posedge phi1) n1 <= n1 + 1;
  always @(negedge phi2) n2 <= n2 + n1;
  initial begin
    repeat (20) begin
      #7 $display("CHECK t=%0t phi1=%b phi2=%b n1=%0d n2=%0d", $time, phi1, phi2, n1, n2);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn two_phase_clock_process_runs_two_state() {
    let ts = differential(TWO_PHASE);
    assert!(
        evals(&ts) >= 60,
        "clock process stayed off two-state:\n{ts}"
    );
}

/// A delay read from a variable another process changes, a `#0`, and a
/// unit coarser than the precision (each integral delay is scaled to
/// ticks the same way on both paths).
const VARIABLE: &str = r#"`timescale 1ns/100ps
module top;
  int unsigned half = 3;
  logic [7:0] ticks = 0;
  bit z = 0;
  always begin
    #(half) ticks = ticks + 8'd1;
    #0 z = ~z;
    #2 ticks = ticks ^ 8'h5a;
  end
  initial begin
    #20 half = 7;
    #40 half = 1;
  end
  initial begin
    repeat (30) begin
      #3 $display("CHECK t=%0t ticks=%0d z=%b half=%0d", $realtime, ticks, z, half);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn variable_integral_delays_match() {
    let ts = differential(VARIABLE);
    assert!(evals(&ts) > 0, "delay loop stayed off two-state:\n{ts}");
}

/// A delay variable that holds x for a while (the four-state VM takes those
/// segments: `#x` waits zero ticks) and a signed one (which the lowering
/// leaves on the VM, since it may be negative).
const XNEG: &str = r#"`timescale 1ns/1ns
module top;
  logic [3:0] d;
  int sd = 2;
  int a = 0, b = 0;
  always begin
    #(d) a = a + 1;
    if (a > 40) #5;
    #1;
  end
  always begin
    #(sd) b = b + 1;
  end
  initial begin
    #3 d = 4'd2;
    #10 sd = 3;
    #10 $display("CHECK a=%0d b=%0d", a, b);
    $finish;
  end
endmodule
"#;

#[test]
fn x_and_negative_delay_registers_match() {
    differential(XNEG);
}
