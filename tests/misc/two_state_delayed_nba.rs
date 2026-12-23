//! IEEE 1800-2017 §9.4.5, §10.4.2: an integer block re-armed by its own
//! delayed nonblocking assignment (`t <= #1 t + 1`) runs on the two-state
//! executor, with the delayed write scheduled by the same call the
//! four-state VM makes. Before, the compiled `NbaAssignDelayedReg` had no
//! two-state form and kept the whole block on the four-state VM.
//!
//! Each design must print exactly what it prints with the two-state
//! executor off and with the delayed NBA interpreted, and its blocks must
//! run on the two-state executor. The cases cover a zero delay, a delay
//! rounded to the module precision, a narrower signed value, x reads
//! before and after the delayed write that hand an evaluation to the
//! four-state re-run (which schedules the write once, not twice), two
//! writes due at one time (the later wins), and a forced destination.

use std::process::Command;

fn run(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsdnba_{}_{}",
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

/// Runs `src` three ways and returns the two-state run's output.
fn differential(src: &str) -> String {
    let ts = run(src, &[]);
    let off = run(src, &[("XEZIM_TWO_STATE", "0")]);
    let interp = run(src, &[("XEZIM_NBA_DELAY_BYTECODE", "0")]);
    let c = checks(&ts);
    assert!(!c.is_empty(), "no CHECK lines:\n{ts}");
    assert_eq!(c, checks(&off), "two-state vs four-state VM\n{ts}\n---\n{off}");
    assert_eq!(c, checks(&interp), "two-state vs interpreter\n{ts}\n---\n{interp}");
    ts
}

/// The integer block of the event-driven benchmarks, cut down: about thirty
/// operations per wake on four state variables, re-armed every 1 ns.
const INT_BLOCK: &str = r#"`timescale 1ns/1ns
module top;
  int t = 0;
  int a = 1, b = 2, c = 3, d = 4;
  always @(t) begin
    a = a ^ t;
    a = (a + b) ^ (d << 1);
    b = b * 40 + (a >> 4) - c;
    c = (c ^ d) + (a & 32'h3dde);
    if (d[3]) d = d + b - 151; else d = d - (b ^ 151);
    d = (c > d) ? d + c : d ^ (b + 188);
    t <= #1 t + 1;
  end
  initial begin
    t = 1;
    #2000;
    $display("CHECK t=%0d a=%0d b=%0d c=%0d d=%0d", t, a, b, c, d);
    $finish;
  end
endmodule
"#;

#[test]
fn integer_block_rearmed_by_delayed_nba_runs_two_state() {
    let ts = differential(INT_BLOCK);
    assert!(evals(&ts) >= 1000, "block stayed off two-state:\n{ts}");
}

/// Zero delay, a delay rounded to the 100ps precision, a narrower signed
/// value widened by the assignment, two writes due at one time.
const SHAPES: &str = r#"`timescale 1ns/100ps
module top;
  int  wake = 0, n = 0;
  int  k = 3;
  logic signed [7:0] s8 = -8'sd5;
  logic signed [15:0] w16 = 0;
  int  z = 0, both = 0;
  always @(wake) begin
    n = n + 1;
    $display("CHECK t=%0t wake=%0d n=%0d w16=%0d z=%0d both=%0d", $realtime, wake, n, w16, z, both);
    s8 = s8 - 8'sd3;
    w16 <= #(k) s8;
    z <= #0 n;
    both <= #2 n;
    both <= #2 n + 100;
    if (n < 12) wake <= #(k) wake + 1;
  end
  initial begin
    #1 wake = 1;
    #100 $display("CHECK end n=%0d w16=%0d z=%0d both=%0d", n, w16, z, both);
    $finish;
  end
endmodule
"#;

#[test]
fn delayed_nba_shapes_match_the_interpreter() {
    let ts = differential(SHAPES);
    assert!(evals(&ts) > 0, "block stayed off two-state:\n{ts}");
}

/// `x_in` is x for the first wakes: the two-state run bails on the read,
/// before the delayed write in one block and after it in the other, and
/// the four-state re-run schedules the write once.
const XBAIL: &str = r#"`timescale 1ns/1ns
module top;
  int t = 0, n = 0, m = 0, u = 0;
  logic [7:0] x_in;
  logic [7:0] y = 0;
  always @(t) begin
    n = n + 1;
    y = x_in + 8'd1;
    t <= #1 t + 1;
  end
  always @(u) begin
    m = m + 1;
    u <= #2 u + 1;
    y = y ^ x_in;
  end
  initial begin
    t = 1; u = 1;
    #5 x_in = 8'h10;
    #45;
    $display("CHECK t=%0d u=%0d n=%0d m=%0d y=%0d", t, u, n, m, y);
    $finish;
  end
endmodule
"#;

#[test]
fn x_read_around_a_delayed_nba_schedules_it_once() {
    let ts = differential(XBAIL);
    assert!(evals(&ts) > 0, "block stayed off two-state:\n{ts}");
}

/// §10.6.2: a forced destination keeps its forced value; the block that
/// writes it leaves the two-state executor while the force is on.
const FORCED: &str = r#"`timescale 1ns/1ns
module top;
  int t = 0, q = 0, n = 0;
  always @(t) begin
    n = n + 1;
    q <= #1 n * 3;
    if (n < 20) t <= #1 t + 1;
  end
  initial begin
    t = 1;
    #5 force q = 77;
    #5 $display("CHECK forced q=%0d n=%0d", q, n);
    release q;
    #5 $display("CHECK released q=%0d n=%0d", q, n);
    #20 $display("CHECK end q=%0d n=%0d", q, n);
    $finish;
  end
endmodule
"#;

#[test]
fn forced_delayed_nba_destination_matches() {
    let ts = differential(FORCED);
    assert!(evals(&ts) > 0, "block stayed off two-state:\n{ts}");
}
