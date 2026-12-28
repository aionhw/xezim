//! IEEE 1800-2023 §16.9.7, §16.9.8, §16.11, §16.12.2: a subroutine call
//! attached to a sequence executes at every end point of that sequence.
//! The matches of `seq1 or seq2` are the union of the operands' matches, so
//! two operands ending at the same tick are two matches and both attached
//! calls run, even though a sequence used as a property (like
//! `first_match`) is decided by its earliest ending tick and discards
//! matches ending later. `first_match` likewise keeps every match ending
//! at its earliest tick.
//!
//! The run stopped exploring the tick at its first match, so only one of
//! two same-tick attached calls executed.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

/// One procedural cover attempt; `pc` counts attached calls plus the cover
/// pass statement.
fn run(body: &str) -> Vec<String> {
    output(&format!(
        r#"
module t;
  logic clk = 0, a = 1, b = 1, c = 1, d = 0;
  int pc = 0, w;
  function void incp(); pc++; endfunction
  sequence s(local output int v);
    ((a, v = 1, incp())) or ((b, v = 2, incp()));
  endsequence
  always #5 clk = !clk;
  initial begin
    {body}
  end
endmodule
"#
    ))
}

#[test]
fn both_or_operands_ending_at_one_tick_call() {
    // §16.9.7: two matches at the tick, two attached calls, one cover pass.
    let out = run(
        r#"
    c1: cover property (@(posedge clk) ((a, incp())) or ((b, incp()))) pc++;
    #11 $display("pc=%0d", pc); $finish;
"#,
    );
    assert_eq!(out, ["pc=3"], "{out:?}");
}

#[test]
fn delayed_or_operands_ending_at_one_tick_call() {
    // Both operands start at the first tick and end two ticks later.
    let out = run(
        r#"
    b = 0;
    c1: cover property (@(posedge clk) ((a ##2 b, incp())) or ((c ##2 d, incp()))) pc++;
    fork
      begin @(negedge clk); @(negedge clk); b = 1; d = 1; end
      begin repeat (3) @(posedge clk); #1 $display("pc=%0d", pc); $finish; end
    join
"#,
    );
    assert_eq!(out, ["pc=3"], "{out:?}");
}

#[test]
fn local_output_threads_ending_at_one_tick_call() {
    // §16.8.2: each matching thread of the named sequence runs its items.
    let out = run(
        r#"
    c1: cover property (@(posedge clk) s(w)) pc++;
    #11 $display("pc=%0d", pc); $finish;
"#,
    );
    assert_eq!(out, ["pc=3"], "{out:?}");
}

#[test]
fn first_match_keeps_every_match_at_its_earliest_tick() {
    // §16.9.8: both inner matches end at the earliest tick, so both inner
    // calls run; the call attached to the `first_match` sequence itself
    // runs once for that end point, plus one cover pass.
    let out = run(
        r#"
    b = 0;
    c1: cover property (@(posedge clk)
      (first_match((a ##[2:3] b, incp()) or (c ##[1:2] d, incp())), incp())) pc++;
    fork
      begin @(negedge clk); @(negedge clk); b = 1; d = 1; end
      begin repeat (3) @(posedge clk); #1 $display("pc=%0d", pc); $finish; end
    join
"#,
    );
    assert_eq!(out, ["pc=4"], "{out:?}");
}

#[test]
fn one_call_attached_over_an_or_runs_once_per_end_point() {
    // A single attached call whose sequence matches two ways at one tick
    // has one end point at that tick: one call, one cover pass.
    let out = run(
        r#"
    c1: cover property (@(posedge clk) ((a or b, incp()))) pc++;
    #11 $display("pc=%0d", pc); $finish;
"#,
    );
    assert_eq!(out, ["pc=2"], "{out:?}");
}

#[test]
fn a_match_ending_after_the_first_is_discarded() {
    // §16.12.2 / §16.14.3: the cover attempt succeeds at the earliest
    // match, so the operand ending a tick later owes no attached call.
    let out = run(
        r#"
    c1: cover property (@(posedge clk) ((a ##1 b, incp())) or ((b, incp()))) pc++;
    #21 $display("pc=%0d", pc); $finish;
"#,
    );
    assert_eq!(out, ["pc=2"], "{out:?}");
}
