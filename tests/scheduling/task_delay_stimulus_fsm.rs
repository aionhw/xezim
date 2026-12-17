//! IEEE 1800-2023 §9.2.2.1, §9.4.2 — an initial block that enables a task
//! whose body holds the delay loop is the task form of the free-running
//! delay loop, and compiles to a process FSM by default: the callee inlines
//! with its waits (§13.4), and the loop variable's register lives in the
//! process frame across each suspension.
//!
//! Root cause this guards (the compiled-path baseline of #1920): the
//! initial-block FSM admission counted timing controls only in the block's
//! OWN statements, so a `run()` task carrying the `#` loop left the whole
//! testbench on the AST interpreter — which pays per-write name resolution
//! for every stimulus assignment and runs the loop several times slower
//! than the same body as an FSM. Two more gates sat in the way: a
//! `for (int i = ...)` whose body suspends bailed `For_init_vardecl` (the
//! register-backed loop path admitted only wait-free bodies), and
//! `void'($value$plusargs(...))` — a Paren-wrapped system call — was not
//! recognized as a system task by the FSM's fallback gate. The structural
//! half of each test asserts the block registered as an FSM
//! (XEZIM_PROC_LOOP_STATS=1); the functional half pins the semantics the
//! interpreter path already had.

use std::path::PathBuf;
use std::process::Command;

const TASK_STIMULUS_SV: &str = r#"
`timescale 1ns/1ns
module top;
  // Stimulus driven from a task the initial block enables: the delay loop
  // lives in the CALLEE, not in the block's own statements.
  logic [7:0] sig = 0;
  integer tally = 0;
  integer iters = 8;

  task automatic drive(input integer n, input string tag);
    for (int i = 0; i < n; i++) begin
      sig = 8'(i * 3);
      #2;
    end
    $display("drove %0d (%s): sig=%0d", n, tag, sig);
  endtask

  initial begin
    void'($value$plusargs("iters=%d", iters));
    drive(iters, "run");
    tally = int'(sig);
    $display("tally=%0d iters=%0d", tally, iters);
    $finish;
  end
endmodule
"#;

fn run_bin(case: &str, args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("task_delay_stimulus_fsm_{case}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join("t.sv");
    std::fs::write(&sv_path, TASK_STIMULUS_SV).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", sv_path.to_str().unwrap()]);
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let txt = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), txt)
}

/// The task-called delay loop compiles to a process FSM by default and
/// behaves exactly as the AST path did: the loop runs to its bound, the
/// loop variable survives every `#2` suspension, the string formal reaches
/// the `$display` fallback, and the statements after the call still run.
#[test]
fn task_delay_stimulus_compiles_to_proc_fsm_and_matches_ast_semantics() {
    let (ok, txt) = run_bin("compile", &[], &[("XEZIM_PROC_LOOP_STATS", "1")]);
    assert!(ok, "run failed:\n{txt}");
    assert!(
        txt.contains("drove 8 (run): sig=21"),
        "task ran to its bound with the loop variable intact:\n{txt}"
    );
    assert!(
        txt.contains("tally=21 iters=8"),
        "execution continued past the task call:\n{txt}"
    );
    // Structural: without the admission (and the For/plusargs gates behind
    // it) this block stays an interpreted process and no FSM registers.
    assert!(
        txt.contains("[PROC-FSM] registered pid"),
        "the task-called stimulus initial block must register as a process FSM:\n{txt}"
    );
}

/// The `void'($value$plusargs(...))` fallback inside the FSM still writes
/// its argument: a `+iters=` plusarg must reach the task's bound.
#[test]
fn paren_wrapped_plusargs_fallback_writes_inside_proc_fsm() {
    let (ok, txt) = run_bin("plusargs", &["+iters=5"], &[]);
    assert!(ok, "run failed:\n{txt}");
    assert!(
        txt.contains("drove 5 (run): sig=12"),
        "plusarg bound the task's loop:\n{txt}"
    );
    assert!(
        txt.contains("tally=12 iters=5"),
        "plusarg value visible after the call:\n{txt}"
    );
}
