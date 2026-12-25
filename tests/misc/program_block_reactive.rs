//! Program-block initial statements run through the same executor as module
//! initials — so blocking task/method calls suspend and resume correctly.
//!
//! IEEE 1800.1-2023 §24 (`program` blocks): a `program` block's `initial`
//! processes are scheduled in the *reactive* region. xezim drains them from
//! `pending_reactive`. Previously `drain_reactive_region` ran each statement
//! through the bare `exec_statement` loop, which has no blocking-task inlining
//! and no method `this`-binding. A `program` initial that called a task whose
//! body blocked (`#delay`/`@event`/`wait`) ran that body SYNCHRONOUSLY — the
//! blocking control was not honoured, the caller's continuation ran at t=0,
//! and (for the genuine UVM path) `this` came back null.
//!
//! The fix routes the queued statements through `run_process_stmts` with a
//! fresh pid — exactly the executor module initials use — so a `program top`
//! behaves like a `module top`. These regressions pin that:
//!
//!   1. A bare-name blocking task (with a `wait` body) called from a program
//!      initial SUSPENDS until the condition holds, then runs its
//!      continuation (pre-fix: the `wait` was ignored, continuation ran at t0).
//!   2. A `#delay` task body suspends the program initial, advancing time
//!      before the continuation.

use xezim::simulate;

fn messages(sim: &xezim::compiler::Simulator) -> Vec<String> {
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// A program-block initial that calls a blocking task (containing `wait`) must
/// suspend and resume, running its continuation *after* the wait releases.
/// Pre-fix the `wait` was not honoured: "RESUMED t=0 q=0".
const WAIT_TASK: &str = r#"
program top;
  int q, reached;
  task automatic hop;
    wait(q == 1);     // blocks until the forked raiser sets q
  endtask
  initial begin
    q = 0; reached = 0;
    fork
      begin
        #5;
        q = 1;
      end
    join_none
    hop();            // bare-name blocking task call
    reached = 1;      // continuation: must run AFTER the wait releases
    $display("RESUMED t=%0t q=%0d reached=%0d", $time, q, reached);
  end
endprogram
"#;

#[test]
fn program_blocking_wait_task_suspends_and_resumes() {
    let sim = simulate(WAIT_TASK, 200).expect("simulate failed");
    let msgs = messages(&sim);
    let line = msgs
        .iter()
        .find(|m| m.starts_with("RESUMED"))
        .unwrap_or_else(|| panic!("initial never resumed; output: {:?}", msgs));
    // The wait must block until q==1 at t=5; the continuation runs at t=5.
    // Pre-fix: "RESUMED t=0 q=0 reached=1" (the wait ran synchronously).
    assert!(
        line.contains("t=5") && line.contains("q=1") && line.contains("reached=1"),
        "expected resume at t=5 with q=1, got: {}\noutput: {:?}",
        line,
        msgs
    );
}

/// A `#delay` inside a task called from a program initial must advance time
/// before the caller's continuation. Pre-fix the body ran without suspending.
const DELAY_TASK: &str = r#"
program top;
  int t_after;
  task automatic stall;
    #7;
  endtask
  initial begin
    stall();
    t_after = $time;
    $display("AFTER delay t_after=%0d at %0t", t_after, $time);
  end
endprogram
"#;

#[test]
fn program_blocking_delay_task_advances_time() {
    let sim = simulate(DELAY_TASK, 200).expect("simulate failed");
    let msgs = messages(&sim);
    let line = msgs
        .iter()
        .find(|m| m.starts_with("AFTER delay"))
        .unwrap_or_else(|| panic!("continuation never ran; output: {:?}", msgs));
    assert!(
        line.contains("t_after=7"),
        "expected time advanced to 7 across the blocking task call, got: {}\noutput: {:?}",
        line,
        msgs
    );
}

/// Program-top must match module-top for the same blocking-task construct —
/// the whole point of routing both through the same executor.
const MOD_EQUIV: &str = r#"
module top;
  int q, reached;
  task automatic hop;
    wait(q == 1);
  endtask
  initial begin
    q = 0; reached = 0;
    fork begin #5; q = 1; end join_none
    hop();
    reached = 1;
    $display("MOD_RESUMED t=%0t q=%0d reached=%0d", $time, q, reached);
  end
endmodule
"#;

#[test]
fn module_top_blocking_wait_task_is_the_reference() {
    let sim = simulate(MOD_EQUIV, 200).expect("simulate failed");
    let msgs = messages(&sim);
    let line = msgs
        .iter()
        .find(|m| m.starts_with("MOD_RESUMED"))
        .unwrap_or_else(|| panic!("module initial never resumed; output: {:?}", msgs));
    // Reference behaviour: the program-top case above must match this exactly.
    assert!(
        line.contains("t=5") && line.contains("q=1") && line.contains("reached=1"),
        "module reference should resume at t=5, got: {}\noutput: {:?}",
        line,
        msgs
    );
}

/// IEEE 1800 §24.3. Nested program initials sample after module NBA updates.
#[test]
fn nested_program_sees_module_nba() {
    let src = r#"
module top;
  bit flag;
  initial flag <= 1;
  program automatic p;
    initial $display("REACTIVE %0d", flag);
  endprogram
  initial #1 $finish;
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate nested program");
    let lines = messages(&sim);
    assert!(lines.iter().any(|m| m == "REACTIVE 1"), "{lines:?}");
}

/// §§11.5.1, 23.10.1, 23.11, 24.3. A nested program and a bound
/// observer share elaborated declarations across instance rewrites.
#[test]
fn nested_program_and_bound_observer_keep_constant_selects() {
    let src = r#"
typedef struct packed { int hi; } cfg_t;
module leaf(input logic [7:0] d);
  logic [3:0] y;
  always_comb begin
    localparam N = 4;
    y = d[N+3:4];
  end
endmodule
module mon #(int P=1) (input logic [3:0] s);
  initial #1 $display("BOUND %0d %h", P,s);
endmodule
module top;
  localparam cfg_t C = '{hi:7};
  logic [3:0] a=4'ha,b=3;
  leaf u({a,b});
  bind top.u mon m(.s(y));
  defparam u.m.P=C.hi;
  program p;
    initial begin
      localparam HI=2;
      $display("NESTED %h",a[HI:0]);
      #2 $finish;
    end
  endprogram
endmodule
"#;
    let sim = simulate(src, 10).expect("elaborate nested program and instance bind");
    let lines = messages(&sim);
    for expected in ["NESTED 2", "BOUND 7 a"] {
        assert!(lines.iter().any(|line| line == expected), "{lines:?}");
    }
}
