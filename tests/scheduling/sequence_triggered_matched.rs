//! §16.13.6: the `triggered` and `matched` methods of a named sequence with
//! its own clock. `s.triggered` is true in the time step in which a match of
//! `s` ends, from the Observed region on, so `wait (s.triggered)` resumes
//! then and a property on the same clock sees it at that tick. `s.matched`,
//! read by a property on another clock, is true at the first tick of that
//! clock after the match ends, once per match (§16.13.5). A sequence without
//! a clock of its own and a named event's `triggered` (§15.5.3) keep their
//! behaviour.

fn lines(src: &str, max_time: u64, prefix: &str) -> (xezim::compiler::Simulator, Vec<String>) {
    let sim = xezim::simulate(src, max_time).expect("simulate");
    let out = sim
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with(prefix))
        .collect();
    (sim, out)
}

/// The two matches of `s` end at the posedges at 15 and 45 (`a` sampled at
/// 5 and 35, `b` at 15 and 45).
const STIMULUS: &str = r#"
  always #5 clk = ~clk;
  initial begin
    #2 a = 1; #10 a = 0; b = 1; #10 b = 0;
    #10 a = 1; #10 a = 0; b = 1; #10 b = 0;
  end
"#;

/// §16.13.6: `wait (s.triggered)` resumes in the time step of each match's
/// end, and not in a step without one.
#[test]
fn triggered_resumes_a_wait_at_each_match_end() {
    let src = format!(
        r#"
module t;
  bit clk = 0, a = 0, b = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  {STIMULUS}
  initial forever begin
    wait (s.triggered);
    $display("TM trig t=%0t", $time);
    @(negedge clk);
  end
  initial #70 $finish;
endmodule
"#
    );
    let (_, out) = lines(&src, 1_000, "TM ");
    assert_eq!(out, ["TM trig t=15", "TM trig t=45"], "{out:?}");
}

/// §16.13.6: `triggered` is false in a time step without a match end, and
/// in the Active region of the match's step, before the Observed region
/// finds the match. A property on the sequence's clock sees it at the tick
/// of the match, and the hidden tracking of the sequence counts as no
/// assertion: only the cover's two hits are tallied.
#[test]
fn triggered_is_false_outside_the_match_step() {
    let src = format!(
        r#"
module t;
  bit clk = 0, a = 0, b = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  {STIMULUS}
  always @(posedge clk) if (s.triggered) $display("TM active t=%0t", $time);
  initial begin
    #16 $display("TM late t=%0t v=%0d", $time, s.triggered);
    #30 $display("TM late t=%0t v=%0d", $time, s.triggered);
  end
  cover property (@(posedge clk) s.triggered) $display("TM cov t=%0t", $time);
  initial #70 $finish;
endmodule
"#
    );
    let (sim, out) = lines(&src, 1_000, "TM ");
    assert_eq!(
        out,
        [
            "TM cov t=15",
            "TM late t=16 v=0",
            "TM cov t=45",
            "TM late t=46 v=0"
        ],
        "{out:?}"
    );
    assert_eq!(sim.assertion_site_count(), 1);
    assert_eq!(sim.assertion_pass_total(), 2);
    assert_eq!(sim.assertion_fail_total(), 0);
}

/// §6.21, §15.5.3, §16.13.6: an action's local event shadows a sequence with
/// the same name, even while the action runs for a concurrent assertion.
#[test]
fn assertion_action_reads_its_local_event() {
    let src = r#"
module top;
  bit clk = 0;
  always #5 clk = ~clk;
  sequence s; @(posedge clk) 1'b0; endsequence
  cover property (@(posedge clk) 1'b1) begin
    event s;
    -> s;
    $display("TM t=%0t event=%0d", $time, s.triggered);
  end
  initial #16 $finish;
endmodule
"#;
    let (_, out) = lines(src, 1_000, "TM ");
    assert_eq!(out, ["TM t=5 event=1", "TM t=15 event=1"], "{out:?}");
}

/// §16.13.6, §16.13.5: `s.matched` on another clock holds each match until
/// the first tick of that clock after it (21 for the match at 15, 49 for the
/// one at 45) and is false at the later ticks; `s.triggered` there never
/// coincides with a match end.
#[test]
fn matched_is_seen_once_at_the_next_tick_of_another_clock() {
    let src = r#"
module t;
  bit clk = 0, c2 = 0, a = 0, b = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  always #5 clk = ~clk;
  always #7 c2 = ~c2;
  initial begin
    #2 a = 1; #10 a = 0; b = 1; #10 b = 0;
    #10 a = 1; #10 a = 0; b = 1; #10 b = 0;
  end
  cover property (@(posedge c2) s.matched) $display("TM matched t=%0t", $time);
  cover property (@(posedge c2) s.triggered) $display("TM triggered t=%0t", $time);
  initial #80 $finish;
endmodule
"#;
    let (_, out) = lines(src, 1_000, "TM ");
    assert_eq!(out, ["TM matched t=21", "TM matched t=49"], "{out:?}");
}

/// §16.13.6: the sequence is tracked from the first clock tick, not from the
/// first read. A wait reached at 7 resumes at the match ending at 15, whose
/// attempt started at 5; a wait reached at 16, after that match's time step,
/// does not see it and resumes at the next one (45).
#[test]
fn triggered_read_late_still_sees_attempts_started_before() {
    let src = format!(
        r#"
module t;
  bit clk = 0, a = 0, b = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  {STIMULUS}
  initial begin #7 wait (s.triggered); $display("TM early t=%0t", $time); end
  initial begin #16 wait (s.triggered); $display("TM after t=%0t", $time); end
  initial #70 $finish;
endmodule
"#
    );
    let (_, out) = lines(&src, 1_000, "TM ");
    assert_eq!(out, ["TM early t=15", "TM after t=45"], "{out:?}");
}

/// §16.13.6: `matched` is true only at the reader's first tick at or after
/// the match end, whether or not the reader evaluates it there. At 21 `en`
/// is 0 and the read is short-circuited; at 35 the match at 15 is no longer
/// seen. The match at 45 is seen at 49.
#[test]
fn matched_is_not_seen_after_the_first_tick_of_the_reader() {
    let src = r#"
module t;
  bit clk = 0, c2 = 0, a = 0, b = 0, en = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  always #5 clk = ~clk;
  always #7 c2 = ~c2;
  initial begin
    #2 a = 1; #10 a = 0; b = 1; #10 b = 0;
    #10 a = 1; #10 a = 0; b = 1; #10 b = 0;
  end
  initial #28 en = 1;
  cover property (@(posedge c2) en && s.matched) $display("TM matched t=%0t", $time);
  initial #80 $finish;
endmodule
"#;
    let (_, out) = lines(src, 1_000, "TM ");
    assert_eq!(out, ["TM matched t=49"], "{out:?}");
}

/// Guard: a function-local struct named like the sequence keeps its own
/// `matched` and `triggered` members, read while the sequence's `triggered`
/// is true (§16.13.6, §13.4).
#[test]
fn a_local_named_like_the_sequence_hides_it() {
    let src = format!(
        r#"
module t;
  typedef struct {{ int matched; int triggered; }} st_t;
  bit clk = 0, a = 0, b = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  {STIMULUS}
  function automatic int f();
    st_t s;
    s.matched = 7;
    s.triggered = 9;
    return s.matched * 10 + s.triggered;
  endfunction
  initial begin wait (s.triggered); $display("TM f=%0d t=%0t", f(), $time); end
  initial #70 $finish;
endmodule
"#
    );
    let (_, out) = lines(&src, 1_000, "TM ");
    assert_eq!(out, ["TM f=79 t=15"], "{out:?}");
}

/// Guards: a sequence without a clock of its own is not tracked (reading its
/// `triggered` adds no assertion); an unreferenced clocked sequence adds no
/// assertion; a named event's `triggered` still resumes its wait (§15.5.3)
/// in a design that tracks a sequence.
#[test]
fn unclocked_sequences_and_named_events_keep_their_behaviour() {
    let src = r#"
module t;
  bit clk = 0, a = 0, b = 0;
  int evhit = -1, shit = -1;
  bit sut;
  event ev;
  sequence su; a ##1 b; endsequence
  sequence s; @(posedge clk) a ##1 b; endsequence
  sequence unused; @(posedge clk) b ##1 a; endsequence
  always #5 clk = ~clk;
  initial begin #2 a = 1; #10 a = 0; b = 1; #10 b = 0; end
  initial #17 -> ev;
  initial begin wait (ev.triggered); evhit = $time; end
  initial begin wait (s.triggered); shit = $time; end
  initial #20 sut = su.triggered;
  initial #40 begin
    $display("TM evhit=%0d shit=%0d", evhit, shit);
    $finish;
  end
endmodule
"#;
    let (sim, out) = lines(src, 1_000, "TM ");
    assert_eq!(out, ["TM evhit=17 shit=15"], "{out:?}");
    assert_eq!(sim.assertion_site_count(), 0);
    assert_eq!(sim.assertion_pass_total(), 0);
}

/// §16.13.6: `triggered` and `matched` combine with other operands in a
/// property on the sequence's own clock: the covers see the match ending at
/// 15 together with `c`, and `c |-> s.triggered` does not fail. `c` is 1 only
/// around the tick at 15.
#[test]
fn triggered_and_matched_combine_in_a_property_on_the_same_clock() {
    let src = r#"
module t;
  bit clk = 0, a = 0, b = 0, c = 0;
  int nt = 0, nm = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  always #5 clk = ~clk;
  initial begin #2 a = 1; #10 a = 0; b = 1; c = 1; #10 b = 0; c = 0; end
  cover property (@(posedge clk) s.triggered && c) nt++;
  cover property (@(posedge clk) s.matched && c) nm++;
  assert property (@(posedge clk) c |-> s.triggered)
    else $display("TM fail t=%0t", $time);
  initial #40 begin $display("TM nt=%0d nm=%0d", nt, nm); $finish; end
endmodule
"#;
    let (_, out) = lines(src, 1_000, "TM ");
    assert_eq!(out, ["TM nt=1 nm=1"], "{out:?}");
}

/// §16.13.6 and §16.9.5: a wait on the end point and a named-event wait
/// observe the same match. The sequence's match item executes once.
#[test]
fn sequence_event_and_triggered_share_a_single_match() {
    let src = r#"
module top;
  bit clk = 0, a = 0, b = 0;
  int calls, events;
  function void count_match();
    calls++;
  endfunction
  sequence s; @(posedge clk) (a, count_match()) ##1 b; endsequence
  always #5 clk = ~clk;
  always @(s) events++;
  initial begin #2 a = 1; #10 a = 0; b = 1; #10 b = 0; end
  initial begin wait (s.triggered); $display("TM triggered=%0d", $time); end
  initial #26 begin
    $display("TM calls=%0d events=%0d", calls, events);
    $finish;
  end
endmodule
"#;
    let (_, out) = lines(src, 1_000, "TM ");
    assert_eq!(out, ["TM triggered=15", "TM calls=1 events=1"], "{out:?}");
}

/// §16.13.6: the methods of a sequence declared in an instantiated module,
/// read inside that module, by a property on the sequence's clock, by one on
/// another clock and by a procedure. The inlined instance names the
/// sequence by its prefixed key (`u.s`), which the read's check against the
/// tracked sequence names turned away, so none of them ever saw a match.
#[test]
fn methods_of_a_sequence_in_an_instance() {
    let src = r#"
module m(input bit clk, a, b);
  sequence s; @(posedge clk) a ##1 b; endsequence
  ct: cover property (@(posedge clk) s.triggered) $display("TM %0t triggered", $time);
  cm: cover property (@(negedge clk) s.matched) $display("TM %0t matched", $time);
  initial begin wait (s.triggered); $display("TM %0t wait", $time); end
endmodule
module t;
  bit clk = 0, a = 0, b = 0;
  m u(.*);
  always #5 clk = ~clk;
  initial begin
    #2 a = 1; #10 a = 0; b = 1; #10 b = 0;
    #10 a = 1; #10 a = 0; b = 1; #10 b = 0;
  end
  initial #60 $finish;
endmodule
"#;
    let (_, out) = lines(src, 1_000, "TM ");
    assert_eq!(
        out,
        ["TM 15 triggered", "TM 15 wait", "TM 20 matched", "TM 45 triggered", "TM 50 matched"],
        "{out:?}"
    );
}

/// #2837, §16.13.6. An unclocked sequence inherits its assertion's clock.
/// The second and third ticks each complete one overlapping attempt.
#[test]
fn sequence_methods_inherit_the_assertion_clock() {
    let src = r#"
module top;
  bit clk, a = 1, b = 1;
  int triggers, hits;
  sequence s; a ##1 b; endsequence
  assert property (@(posedge clk) s.triggered |-> 1'b1) triggers++;
  assert property (@(posedge clk) s.matched |-> 1'b1) hits++;
  initial begin
    repeat (6) #5 clk = !clk;
    #1 $display("TM %0d %0d", triggers, hits);
  end
endmodule
"#;
    let (_, out) = lines(src, 100, "TM ");
    assert_eq!(out, ["TM 2 2"]);
}
