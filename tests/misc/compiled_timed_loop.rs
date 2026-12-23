//! IEEE 1800-2017 §9.2.2, §9.4.1: a free-running `always begin #(d); ...
//! end` loop with a real-valued delay is a process state machine by default
//! (the process compiles to bytecode with its wait). Its body here reads
//! the time (§20.3.3) and calls real math functions (§20.8.2); both now
//! compile, so the loop runs with no expression fallback.
//!
//! The compiled run must print exactly what the interpreter prints (every
//! line, in order, including a second process woken in the same time step)
//! and the expected lines, which are the unmodified build's.

use std::process::Command;

/// Run `src` (top `top`) and return its stdout and stderr.
fn run(src: &str, tag: &str, env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_{}_{}_{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"]).arg(&path);
    for v in ["XEZIM_NBA_DELAY_BYTECODE", "XEZIM_REAL_MATH_BYTECODE", "XEZIM_PROC_FSM"] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "simulation failed:\n{stdout}\n{stderr}");
    (stdout, stderr)
}

/// The `CHECK` lines, in the order they were printed.
fn checks(stdout: &str) -> Vec<&str> {
    stdout.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

/// The same design with both compiled forms turned off: the statements go
/// to the AST interpreter, as before they compiled.
const INTERPRETED: &[(&str, &str)] = &[
    ("XEZIM_NBA_DELAY_BYTECODE", "0"),
    ("XEZIM_REAL_MATH_BYTECODE", "0"),
    ("XEZIM_FALLBACK_SITES", "1"),
];

const SRC: &str = r#"`timescale 1ns/1ps
module top;
  real d = 0.75;
  real x = 1.0, y = 0.0, t_last = 0.0, e = 0.0;
  int  n = 0;
  // A free-running loop with a real delay, time reads and real math.
  always begin
    #(d);
    e = $exp(-0.5 * ($realtime - t_last));
    x = x * e + $sqrt(2.0) * 0.125;
    y = $pow(x, 1.5) + $ln(1.0 + x) - $atan2(x, 2.0) + $floor(x * 10.0) / 10.0;
    t_last = $realtime;
    n = n + 1;
    $display("CHECK loop t=%0t n=%0d x=%0.15g y=%0.15g", $realtime, n, x, y);
    if (n == 3) d = d * 1.5;
  end
  // A second process reading the same time step: order against the loop.
  always @(n) $display("CHECK watch t=%0t n=%0d x=%0.15g", $realtime, n, x);
  initial #10 begin
    $display("CHECK end n=%0d x=%0.17g y=%0.17g", n, x, y);
    $finish;
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    r#"CHECK loop t=750 n=1 x=0.864065974087609 y=1.81814138642806"#,
    r#"CHECK watch t=750 n=1 x=0.864065974087609"#,
    r#"CHECK loop t=1500 n=2 x=0.770639975455129 y=1.58006835378695"#,
    r#"CHECK watch t=1500 n=2 x=0.770639975455129"#,
    r#"CHECK loop t=2250 n=3 x=0.706429288234685 y=1.48861649249162"#,
    r#"CHECK watch t=2250 n=3 x=0.706429288234685"#,
    r#"CHECK loop t=3375 n=4 x=0.579287970619651 y=1.11594679148378"#,
    r#"CHECK watch t=3375 n=4 x=0.579287970619651"#,
    r#"CHECK loop t=4500 n=5 x=0.506845031528946 y=1.02265926536986"#,
    r#"CHECK watch t=4500 n=5 x=0.506845031528946"#,
    r#"CHECK loop t=5625 n=6 x=0.465568289062033 y=0.871201224456156"#,
    r#"CHECK watch t=5625 n=6 x=0.465568289062033"#,
    r#"CHECK loop t=6750 n=7 x=0.442049510143545 y=0.842442422691262"#,
    r#"CHECK watch t=6750 n=7 x=0.442049510143545"#,
    r#"CHECK loop t=7875 n=8 x=0.428648913857147 y=0.826240758846791"#,
    r#"CHECK watch t=7875 n=8 x=0.428648913857147"#,
    r#"CHECK loop t=9000 n=9 x=0.421013484252004 y=0.817069777667139"#,
    r#"CHECK watch t=9000 n=9 x=0.421013484252004"#,
    r#"CHECK end n=9 x=0.42101348425200413 y=0.81706977766713862"#,
];

#[test]
fn timed_loop_with_real_delay_compiles_and_matches_the_interpreter() {
    let stats = [("XEZIM_PROC_LOOP_STATS", "1"), ("XEZIM_FALLBACK_SITES", "1")];
    let (compiled, compiled_err) = run(SRC, "timed_loop_c", &stats);
    let mut off = INTERPRETED.to_vec();
    off.push(("XEZIM_PROC_LOOP_STATS", "1"));
    let (interpreted, interpreted_err) = run(SRC, "timed_loop_i", &off);
    let strip = |s: &str| -> String {
        s.lines()
            .filter(|l| !l.starts_with("[PROC-"))
            .map(|l| format!("{l}\n"))
            .collect()
    };
    assert_eq!(strip(&compiled), strip(&interpreted), "compiled and interpreted output differ");
    assert_eq!(checks(&compiled), EXPECTED, "full output:\n{compiled}");
    let registered = |out: &str, err: &str| {
        out.lines()
            .chain(err.lines())
            .filter(|l| l.starts_with("[PROC-FSM] registered"))
            .count()
    };
    assert_eq!(
        registered(&compiled, &compiled_err),
        1,
        "want the loop compiled as a process state machine:\n{compiled}\n{compiled_err}"
    );
    assert_eq!(
        registered(&interpreted, &interpreted_err),
        1,
        "{interpreted}\n{interpreted_err}"
    );
    // The time reads and the math compile; without the bytecode the math
    // is an expression fallback on every pass.
    assert!(
        !compiled_err.contains("reason=SystemCall_other"),
        "a system function stayed on the interpreter:\n{compiled_err}"
    );
    assert!(
        interpreted_err.contains("reason=SystemCall_other"),
        "the A/B run did not take the interpreter:\n{interpreted_err}"
    );
}
