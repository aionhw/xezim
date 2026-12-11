//! §9 ProcFsm coverage regression checks for issue #1719 E.9: general `initial`
//! and multi-wait `always` bodies execute on the compiled process-FSM engine
//! (rather than the AST `stmt_runner` path) and produce byte-for-byte output
//! identical to the reference simulator for while/for loops with `@event` /
//! `#delay` waits and process-local registers.
//!
//! Each test asserts the exact `T|` output, which is the same evidence used to
//! validate the same bodies against the QuestaSim reference.
//!
//! Scope boundary (kept deliberately on the AST `stmt_runner` path):
//! - `-> ev` / `->> ev` event triggers are not lowered to bytecode (the AST
//!   sink has module-local, instance, and class-event resolution), and
//! - `wait(cond)` is level-sensitive (re-evaluated every tick), which the FSM
//!   wait-park does not model exactly.
//! Forcing them onto the FSM is provably unsafe in the aggregate: running the
//! whole self-test suite with `XEZIM_PROC_FSM=1` (admit all compilable bodies)
//! yields 16+ regressions under `scheduling`. So the default admission stays
//! permissive only for the clocked/delay waits covered here. When these shapes
//! are someday lowered, this file's outputs are the byte-for-byte oracle.

use xezim::simulate;

fn run_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 500).expect("simulation failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// General `initial` with a `while` loop containing `@(posedge clk)` and a
/// `#delay` — the classic clocked stimulus shape that must run as a ProcFsm.
#[test]
fn initial_while_with_event_and_delay_counts_iterations() {
    let src = r#"
module top;
  reg clk = 0;
  reg [3:0] count = 0;
  reg done = 0;
  always #5 clk = ~clk;
  initial begin
    while (count < 4) begin
      @(posedge clk);
      #2;
      count = count + 1;
      $display("T|iteration count=%0d time=%0t", count, $time);
    end
    done = 1;
    $display("T|done count=%0d", count);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run_lines(src),
        vec![
            "T|iteration count=1 time=7",
            "T|iteration count=2 time=17",
            "T|iteration count=3 time=27",
            "T|iteration count=4 time=37",
            "T|done count=4",
        ]
    );
}

/// `for` loop with a process-local loop variable and `@(posedge clk)` — the
/// loop index and accumulator are process-local registers in the FSM frame.
#[test]
fn for_loop_with_process_local_variable_accumulates() {
    let src = r#"
module top;
  reg clk = 0;
  integer total = 0;
  always #5 clk = ~clk;
  initial begin
    int i;
    for (i = 0; i < 3; i = i + 1) begin
      @(posedge clk);
      total = total + i;
      $display("T|iter i=%0d total=%0d time=%0t", i, total, $time);
    end
    $display("T|done total=%0d", total);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run_lines(src),
        vec![
            "T|iter i=0 total=0 time=5",
            "T|iter i=1 total=1 time=15",
            "T|iter i=2 total=3 time=25",
            "T|done total=3",
        ]
    );
}

/// Multi-wait `always @(posedge clk)` whose body has an inner `#delay` — the
/// BFM-transactor shape that must keep its per-activation timing exact on the
/// FSM engine.
#[test]
fn multi_wait_always_with_inner_delay_bfm_shapes() {
    let src = r#"
module top;
  reg clk = 0;
  reg [7:0] bus = 8'h00;
  integer beats = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (beats < 4) begin
      bus <= bus + 8'h10;
      #2;
      bus <= bus + 8'h01;
      beats = beats + 1;
      $display("T|beat beats=%0d bus=%h time=%0t", beats, bus, $time);
    end
  end
  initial begin
    #60;
    $display("T|done beats=%0d bus=%h", beats, bus);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run_lines(src),
        vec![
            "T|beat beats=1 bus=10 time=7",
            "T|beat beats=2 bus=21 time=17",
            "T|beat beats=3 bus=32 time=27",
            "T|beat beats=4 bus=43 time=37",
            "T|done beats=4 bus=44",
        ]
    );
}

/// `repeat` with an `@(posedge clk)` cycle-wait — the §12.7.2 counted-wait
/// path on the FSM engine.
#[test]
fn repeat_cycle_wait_counts_exactly() {
    let src = r#"
module top;
  reg clk = 0;
  integer n = 0;
  always #5 clk = ~clk;
  initial begin
    repeat (3) begin
      @(posedge clk);
      n = n + 1;
      $display("T|tick n=%0d time=%0t", n, $time);
    end
    $display("T|done n=%0d", n);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run_lines(src),
        vec![
            "T|tick n=1 time=5",
            "T|tick n=2 time=15",
            "T|tick n=3 time=25",
            "T|done n=3",
        ]
    );
}