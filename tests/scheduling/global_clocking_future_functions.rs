//! IEEE 1800-2023 §16.9.4: the global clocking future sampled value
//! functions (`$future_gclk`, `$rising_gclk`, `$falling_gclk`,
//! `$steady_gclk`, `$changing_gclk`) read the sample of the next global
//! clock tick. An assertion that uses them is decided, and runs its action
//! block, at the global clock tick after the last tick of its own clock.
//! Each function returned 0.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 300)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

/// Global clock ticks at 10, 20, ..., 110. `sig` is sampled 1 at 10, 0 at 20
/// to 50, 1 at 60 to 80 and 0 from 90; `clk` falls between the samples of 10
/// and 20 and of 50 and 60, as in Figure 16-4.
fn figure_16_4(items: &str) -> String {
    format!(
        r#"
module t;
  bit g = 0, clk = 1, sig = 1, rst = 0;
  global clocking gck @(posedge g); endclocking
  initial begin #10; repeat (11) begin g = 1; #5 g = 0; #5; end $finish; end
  initial begin #12 clk = 0; #20 clk = 1; #20 clk = 0; #20 clk = 1; end
  initial begin #12 sig = 0; #40 sig = 1; #30 sig = 0; end
  initial begin #82 rst = 1; #2 rst = 0; end
{items}
endmodule
"#
    )
}

#[test]
fn values_are_those_of_table_16_2() {
    let out = lines(&figure_16_4(
        r#"
  function automatic int at(); return $time / 10 - 1; endfunction
  cover property (@($global_clock) $future_gclk(sig)) $display("R future %0d", at() * 10);
  cover property (@($global_clock) $rising_gclk(sig)) $display("R rising %0d", at() * 10);
  cover property (@($global_clock) $falling_gclk(sig)) $display("R falling %0d", at() * 10);
  cover property (@($global_clock) $changing_gclk(sig)) $display("R changing %0d", at() * 10);
  int steady = 0;
  cover property (@($global_clock) $steady_gclk(sig)) steady++;
  final $display("R steady=%0d", steady);
"#,
    ));
    assert_eq!(
        out,
        [
            "R falling 10",
            "R changing 10",
            "R future 50",
            "R rising 50",
            "R changing 50",
            "R future 60",
            "R future 70",
            "R falling 80",
            "R changing 80",
            "R steady=7",
        ]
    );
}

#[test]
fn a_failure_is_reported_at_the_next_global_tick() {
    let out = lines(&figure_16_4(
        r#"
  a1: assert property (@($global_clock) $changing_gclk(sig) |-> $falling_gclk(clk))
      else $display("R not stable at %0t", $time);
"#,
    ));
    assert_eq!(out, ["R not stable at 90"]);
}

#[test]
fn a_reset_after_the_last_tick_does_not_disable_the_attempt() {
    let out = lines(&figure_16_4(
        r#"
  a3: assert property (@($global_clock) disable iff (rst) $changing_gclk(sig) |-> $falling_gclk(clk))
      else $display("R one tick at %0t", $time);
  // The attempts of 10 and 80 take two ticks. The reset is between those of
  // the second, which it disables.
  a4: assert property (@($global_clock) disable iff (rst) $falling_gclk(sig) && clk |=> $changing_gclk(sig))
      else $display("R two ticks at %0t", $time);
  a5: assert property (@($global_clock) $falling_gclk(sig) && clk |=> $changing_gclk(sig))
      else $display("R no reset at %0t", $time);
"#,
    ));
    assert_eq!(
        out,
        [
            "R two ticks at 30",
            "R no reset at 30",
            "R one tick at 90",
            "R no reset at 100",
        ]
    );
}

#[test]
fn an_assertion_clock_apart_from_the_global_clock() {
    // The assertion clock is sampled between global ticks: `c` ticks at 13,
    // 16 and 33, `v` is 1 there and 2, 2 and 4 at the global ticks after.
    let out = lines(
        r#"
module t;
  bit g = 0, c = 0;
  bit [7:0] v = 1;
  global clocking gck @(posedge g); endclocking
  initial begin #10; repeat (5) begin g = 1; #5 g = 0; #5; end $finish; end
  initial begin
    #13 c = 1; #1 c = 0; #2 c = 1; #1 c = 0; #1 v = 2; #4 v = 1; #11 c = 1; #2 v = 4;
  end
  cover property (@(posedge c) v == 1 && $future_gclk(v) == 2) $display("R two at %0t", $time);
  cover property (@(posedge c) $future_gclk(v) + v == 5) $display("R five at %0t", $time);
  cover property (@(posedge c) $steady_gclk(v)) $display("R steady at %0t", $time);
endmodule
"#,
    );
    assert_eq!(out, ["R two at 20", "R two at 20", "R five at 40"]);
}

#[test]
fn past_and_future_functions_agree_in_a_sequence() {
    // §16.9.4 Example 4: the two forms are equivalent.
    let out = lines(&figure_16_4(
        r#"
  default clocking dck @(posedge g); endclocking
  a4: assert property (##1 $stable_gclk(sig)) else $display("R past at %0t", $time);
  a5: assert property ($steady_gclk(sig)) else $display("R future at %0t", $time);
"#,
    ));
    assert_eq!(
        out,
        [
            "R past at 20",
            "R future at 20",
            "R past at 60",
            "R future at 60",
            "R past at 90",
            "R future at 90",
        ]
    );
}

#[test]
fn a_kill_after_the_last_tick_does_not_reach_the_attempt() {
    let out = lines(&figure_16_4(
        r#"
  a1: assert property (@($global_clock) $steady_gclk(sig)) else $display("R failed at %0t", $time);
  initial #56 $assertkill;
"#,
    ));
    // Killed at 56: the attempt of 50 still fails at 60, and none starts after.
    assert_eq!(out, ["R failed at 20", "R failed at 60"]);
}

#[test]
fn past_values_and_local_variables_belong_to_the_assertion_tick() {
    let out = lines(&figure_16_4(
        r#"
  // Stable since the last tick, and about to change.
  cover property (@($global_clock) $past(sig) == sig && $changing_gclk(sig))
    $display("R last stable %0t", $time);
  property p;
    bit v;
    @($global_clock) (1, v = sig) ##1 (v != $future_gclk(sig));
  endproperty
  cover property (p) $display("R local %0t", $time);
"#,
    ));
    assert_eq!(
        out,
        [
            "R last stable 20",
            "R local 30",
            "R last stable 60",
            "R local 60",
            "R local 70",
            "R last stable 90",
            "R local 90",
            "R local 100",
        ]
    );
}
