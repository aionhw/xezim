//! §31.4.2 `$timeskew`, §31.4.3 `$fullskew`: a timestamp event whose `&&&`
//! condition is false closes the open window unless remain_active_flag is
//! set, and `$fullskew` takes the change from x at time 0.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("n "))
        .collect()
}

/// Figure 31-2: CP rises at A with MODE true and again at F with MODE false,
/// within the limit. The check goes dormant at F without the flag (Case 1)
/// and reports at B with it (Case 4).
#[test]
fn a_false_reference_condition_ends_timeskew() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module cell_t(input cp, cpn, mode);
  reg timer0 = 0, timer1 = 0, event0 = 0, event1 = 0;
  always @(timer0) $display("n timer0 %0t", $time);
  always @(timer1) $display("n timer1 %0t", $time);
  always @(event0) $display("n event0 %0t", $time);
  always @(event1) $display("n event1 %0t", $time);
  specify
    $timeskew(posedge cp &&& mode, negedge cpn, 50, timer0, 0, 0);
    $timeskew(posedge cp &&& mode, negedge cpn, 50, timer1, 0, 1);
    $timeskew(posedge cp &&& mode, negedge cpn, 50, event0, 1, 0);
    $timeskew(posedge cp &&& mode, negedge cpn, 50, event1, 1, 1);
  endspecify
endmodule
module tb;
  reg cp = 0, cpn = 1, mode = 1;
  cell_t u(cp, cpn, mode);
  initial begin
    #10 cp = 1;
    #10 cp = 0;
    #5 mode = 0;
    #5 cp = 1;
    #50 cpn = 0;
    #5 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["n timer1 60", "n event1 80"]);
}

/// The same rule for `$fullskew`, whose window either terminal can open. A
/// false-conditioned event on the other terminal is no timecheck event and
/// leaves the window alone (the transition at F of Figure 31-3).
#[test]
fn a_false_condition_ends_fullskew_only_on_the_opening_terminal() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module cell_f(input cp, cpn, mode);
  reg off = 0, on = 0;
  always @(off) $display("n off %0t", $time);
  always @(on) $display("n on %0t", $time);
  specify
    $fullskew(posedge cp &&& mode, negedge cpn, 50, 70, off, 0, 0);
    $fullskew(posedge cp &&& mode, negedge cpn, 50, 70, on, 0, 1);
  endspecify
endmodule
module tb;
  reg cp = 0, cpn = 1, mode = 1;
  cell_f u(cp, cpn, mode);
  initial begin
    #10 cp = 1;                  // opens: due at 60
    #10 cp = 0; mode = 0;
    #10 cp = 1;                  // 30: dormant without the flag
    #70 cpn = 0;                 // 100: opens, due at 170
    #10 cp = 0;
    #10 cp = 1;                  // 120: false, not the opener: no effect
    #100 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["n on 60", "n off 170", "n on 170"]);
}

/// x -> 0 at time 0 is a negedge, so it opens the window of `$fullskew`.
#[test]
fn fullskew_takes_an_event_at_time_zero() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module cell_z(input clk, en);
  reg first = 0, second = 0;
  always @(first) $display("n first %0t", $time);
  always @(second) $display("n second %0t", $time);
  specify
    $fullskew(posedge clk, negedge en, 2, 3, first);
    $fullskew(posedge clk, posedge en, 2, 3, second);
  endspecify
endmodule
module tb;
  reg clk, en;
  cell_z u(clk, en);
  initial begin clk = 0; en = 0; #20 $finish; end
endmodule
"#,
    );
    assert_eq!(out, ["n first 3"]);
}

/// §31.4.2: an armed time-based check can be the only future event.
/// A matching data edge cancels it without extending the simulation.
#[test]
fn idle_slots_keep_only_armed_skew_deadlines() {
    let src = r#"
`timescale 1ns/1ns
module cell_t(input cp, cpn);
  reg ntf = 0;
  always @(ntf) $display("n timer %0t", $time);
  specify
    $timeskew(posedge cp, negedge cpn, 5, ntf, 0, 0);
  endspecify
endmodule
module tb;
  reg cp = 0, cpn = 1;
  cell_t u(cp, cpn);
  initial #10 cp = 1;
  // OTHER
  final $display("n end %0t", $time);
endmodule
"#;
    assert_eq!(lines(src), ["n timer 15", "n end 15"]);
    let waiter = src.replace("// OTHER", "initial @(negedge cp) $finish;");
    assert_eq!(lines(&waiter), ["n timer 15", "n end 15"]);
    let cancelled = src.replace("// OTHER", "initial #12 cpn = 0;");
    assert_eq!(lines(&cancelled), ["n end 12"]);
}
