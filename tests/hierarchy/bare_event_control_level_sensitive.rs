//! The bare one-term event control is a level list, not `@*` (§9.4.1, §9.4.2).
//!
//! The grammar lets an event control drop its parentheses: `always @clk` is
//! `always @(clk)` (§9.4.1, `event_control ::= @ hierarchical_event_identifier`).
//! It parses as `EventControl::Identifier` / `EventControl::HierIdentifier`
//! rather than as a one-term `EventExpr`, and `event_list_shape` classified
//! every shape it did not recognise as `Implicit` — the `@*` case. The
//! comb-settle path then stripped the control and re-derived the sensitivity
//! from the body's READ set, so `always @clk q = d;` behaved as
//! `always_comb q = d;`: `q` followed `d` with no clock event at all.
//!
//! The damage lands on vendor memory models, which are commonly written
//! `always @ CLK_` — a level list, so the body can branch on the clock's
//! level. Such a body latches its control inputs on any activation and has
//! side effects, so waking it on a data change is destructive: the ARM
//! `RAM_2048x32` UD model X-fills its entire array from `failedWrite(0)` when
//! it is entered in a state only a real clock event can produce.
//!
//! Each test compares against the parenthesised spelling of the same list,
//! which was always routed to the edge path, so a failure means the two
//! spellings of one legal construct disagree.
//!
//! The bodies are chosen to avoid the predicates that route a block to the
//! edge path for other reasons (a self-referential body, a blocking call), or
//! the misrouting would be masked.

use xezim::simulate;

fn lines(result: &xezim::compiler::Simulator) -> Vec<String> {
    result.output.iter().map(|e| e.message.clone()).collect()
}

/// A single plain term with no parentheses is a level list: the body runs on a
/// change of `clk` and never on a change of what it reads.
#[test]
fn bare_one_term_list_is_level_sensitive_not_inferred() {
    let result = simulate(
        r#"
module bare_one_term (input wire clk, input wire d, output reg q);
  always @ clk q = d;
endmodule

module paren_one_term (input wire clk, input wire d, output reg q);
  always @(clk) q = d;
endmodule

module tb;
  reg  clk = 1'b0, d = 1'b0;
  wire q_bare, q_paren;

  bare_one_term  u_bare  (.clk(clk), .d(d), .q(q_bare));
  paren_one_term u_paren (.clk(clk), .d(d), .q(q_paren));

  initial begin
    // §9.4.2: `d` changing is not an event for either block.
    #1 d = 1'b1;
    #1;
    if (q_bare !== 1'b0 || q_paren !== 1'b0)
      $display("FAIL before any clock event: bare=%b paren=%b (want both 0)", q_bare, q_paren);
    else
      $display("PASS no-fire-before-clock");

    // ... and the clock changing is.
    #1 clk = 1'b1;
    #1;
    if (q_bare !== 1'b1 || q_paren !== 1'b1)
      $display("FAIL on the clock change: bare=%b paren=%b (want both 1)", q_bare, q_paren);
    else
      $display("PASS fire-on-clock");

    // A later data change must not re-run the body: `q` keeps the sampled `d`.
    #1 clk = 1'b0;
    #1 d = 1'b0;
    #1;
    if (q_bare !== 1'b1 || q_paren !== 1'b1)
      $display("FAIL re-ran on a data change: bare=%b paren=%b (want both 1)", q_bare, q_paren);
    else
      $display("PASS no-refire-on-data");
    $finish;
  end
endmodule
"#,
        1000,
    )
    .expect("simulation");

    let lines = lines(&result);
    assert!(
        !lines.iter().any(|l| l.contains("FAIL")),
        "bare `always @clk` did not behave as a level list: {lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("PASS")).count(),
        3,
        "expected three checks to run: {lines:?}"
    );
}

/// The same list with a body that reads a signal and writes another — no
/// self-reference, so nothing else routes it away from the comb path. The
/// block must stay quiet until the clock changes, and then run exactly once.
#[test]
fn bare_one_term_list_runs_only_on_the_clock() {
    let result = simulate(
        r#"
module watch_bare (input wire clk, input wire d, output reg hit);
  always @ clk if (d === 1'b1) hit = 1'b1;
endmodule

module watch_paren (input wire clk, input wire d, output reg hit);
  always @(clk) if (d === 1'b1) hit = 1'b1;
endmodule

module tb;
  reg  clk = 1'b0, d = 1'b0;
  wire hit_bare, hit_paren;

  watch_bare  u_bare  (.clk(clk), .d(d), .hit(hit_bare));
  watch_paren u_paren (.clk(clk), .d(d), .hit(hit_paren));

  initial begin
    #1 d = 1'b1;
    #1;
    // A reg starts at `x`, so only "set" is a meaningful verdict here.
    if (hit_bare === 1'b1 || hit_paren === 1'b1)
      $display("FAIL ran on a data change: bare=%b paren=%b (want neither set)", hit_bare, hit_paren);
    else
      $display("PASS quiet-before-clock");

    #1 clk = 1'b1;
    #1;
    if (hit_bare !== 1'b1 || hit_paren !== 1'b1)
      $display("FAIL did not run on the clock change: bare=%b paren=%b (want both 1)",
               hit_bare, hit_paren);
    else
      $display("PASS ran-on-clock");
    $finish;
  end
endmodule
"#,
        1000,
    )
    .expect("simulation");

    let lines = lines(&result);
    assert!(
        !lines.iter().any(|l| l.contains("FAIL")),
        "bare `always @clk` ran off its list: {lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("PASS")).count(),
        2,
        "expected both checks to run: {lines:?}"
    );
}

/// The vendor memory-model shape: `always @ CLK_` with a body that latches its
/// control inputs and X-fills the array from the branch only a real clock event
/// can reach. Bouncing the chip enable while the clock is low — the sequence
/// that corrupted the RAM in the design that found this — must leave the
/// memory alone, and a real clock event must still run the body once.
#[test]
fn bare_one_term_memory_model_is_not_woken_by_control_writes() {
    let result = simulate(
        r#"
module ram_ud;
  reg [7:0] mem [0:7];
  reg       clk = 1'b0;
  reg       cen = 1'b1;
  reg       last_clk, cen_lat;
  integer   i;

  initial begin
    for (i = 0; i < 8; i = i + 1) mem[i] = 8'hA5;
    last_clk = 1'bx;
    cen_lat  = 1'bx;
  end

  // §9.4.2: activates on a change of `clk` and on nothing else.
  always @ clk begin
    if (clk === last_clk) begin
      // Unreachable in a conforming simulator; `failedWrite(0)` in the vendor
      // model does exactly this when its guard is entered spuriously.
      for (i = 0; i < 8; i = i + 1) mem[i] = {8{1'bx}};
    end else if (cen === 1'b0) begin
      cen_lat  = cen;
      last_clk = clk;
    end else
      last_clk = clk;
  end
endmodule

module tb;
  ram_ud u ();

  initial begin
    // The chip enable falls and rises again while the clock stays low. Both
    // are data writes; neither is a clock event.
    #1 u.cen = 1'b0;
    #1 u.cen = 1'b1;
    #1;
    if (u.mem[0] !== 8'hA5)
      $display("FAIL the model X-filled its array off a CEN change: mem[0]=%h", u.mem[0]);
    else
      $display("PASS no-fire-on-control");

    // A real clock event still runs the body: with `cen` low it latches.
    u.cen = 1'b0;
    u.clk = 1'b1;
    #1;
    if (u.mem[0] !== 8'hA5)
      $display("FAIL the model X-filled its array on the clock rise: mem[0]=%h", u.mem[0]);
    else if (u.cen_lat !== 1'b0)
      $display("FAIL the clock event did not run the body (cen_lat=%b)", u.cen_lat);
    else
      $display("PASS ran-on-clock");
    $finish;
  end
endmodule
"#,
        1000,
    )
    .expect("simulation");

    let lines = lines(&result);
    assert!(
        !lines.iter().any(|l| l.contains("FAIL")),
        "a bare `always @clk` memory model was woken by a control write: {lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("PASS")).count(),
        2,
        "expected both checks to run: {lines:?}"
    );
}
