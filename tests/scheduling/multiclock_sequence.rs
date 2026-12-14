//! §16.13.1: a multiclocked sequence. In `@(posedge c1) a ##1 @(posedge c2)
//! b` the `##1` waits for the first tick of `c2` strictly after the tick of
//! `c1` at which `a` matched, and `b` is sampled there; with `##0` a tick of
//! `c2` in the same time step will do. The clock after a clocking event goes
//! on to the end of the sequence.

fn lines(src: &str, max_time: u64, prefix: &str) -> Vec<String> {
    let sim = xezim::simulate(src, max_time).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with(prefix))
        .collect()
}

/// `c1` rises at 5, 15, 25, ...; `c2` at 7, 21, 35, 49, ... Both rise at 35.
const CLOCKS: &str = r#"
  bit c1 = 0, c2 = 0;
  always #5 c1 = ~c1;
  always #7 c2 = ~c2;
"#;

/// `a` holds at the `c1` tick at 5 and `b` at the `c2` tick at 7: the cover
/// hits at 7, once.
#[test]
fn second_clock_samples_its_operand() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 1, b = 1;
  initial begin #10 a = 0; #1 b = 0; end
  cover property (@(posedge c1) a ##1 @(posedge c2) b) $display("MC hit t=%0t", $time);
  initial #60 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MC"), ["MC hit t=7"]);
}

/// `a` matches at the `c1` tick at 35, where `c2` ticks too. `##1` waits for
/// the `c2` tick at 49; `##0` takes the one at 35.
#[test]
fn delay_one_waits_for_a_later_tick_and_delay_zero_takes_this_one() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 0, b1 = 0, b2 = 0;
  initial begin
    #30 a = 1; b1 = 1;
    #10 a = 0; b1 = 0;
    #5 b2 = 1;
    #10 b2 = 0;
  end
  cover property (@(posedge c1) a ##1 @(posedge c2) b1) $display("MC1 t=%0t", $time);
  cover property (@(posedge c1) a ##1 @(posedge c2) b2) $display("MC2 t=%0t", $time);
  cover property (@(posedge c1) a ##0 @(posedge c2) b1) $display("MC0 t=%0t", $time);
  initial #80 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MC"), ["MC0 t=35", "MC2 t=49"]);
}

/// The clock after `@(posedge c2)` goes on to the end of the sequence: `##1 c`
/// waits for the next tick of `c2`, at 21, not of `c1`.
#[test]
fn second_clock_goes_on_to_the_end_of_the_sequence() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 1, b = 1, c = 0;
  initial begin #10 a = 0; #1 b = 0; #6 c = 1; #6 c = 0; end
  cover property (@(posedge c1) a ##1 @(posedge c2) b ##1 c) $display("MC3 t=%0t", $time);
  initial #60 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MC"), ["MC3 t=21"]);
}

/// An assertion fails at the `c2` tick whose sample misses, and an attempt
/// whose first operand misses fails at its own `c1` tick.
#[test]
fn assertion_fails_at_the_second_clock() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 1, b = 0;
  initial #10 a = 0;
  assert property (@(posedge c1) a ##1 @(posedge c2) b) else $display("MCF t=%0t", $time);
  initial #20 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MCF"), ["MCF t=7", "MCF t=15"]);
}
