//! IEEE 1800-2023 §15.5.2, §9.4.2: triggering a named event unblocks every
//! process waiting on it. A parked `@(e)` waiter saw a trigger only as a
//! change of the event's 1-bit signal against the value it captured on
//! parking, so two triggers of `e` in one time slot before the waiter was
//! next examined toggled the signal back and hid both: the waiter stayed
//! parked, and an `always` block whose own forked children did the
//! triggering never ran again.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 1000).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// One child triggers the event twice in the same slot.
#[test]
fn event_triggered_twice_by_own_child_wakes_waiter() {
    let src = r#"
module top;
  event tick;
  int n = 0;
  always @(tick) begin
    n++;
    $display("%0t step %0d", $time, n);
    if (n < 4) fork begin #1; -> tick; -> tick; end join_none
  end
  initial begin #1 -> tick; #20 $display("n=%0d", n); $finish; end
endmodule
"#;
    let out = lines(src);
    for want in ["1 step 1", "2 step 2", "3 step 3", "4 step 4", "n=4"] {
        assert!(out.iter().any(|l| l == want), "missing {want:?}: {out:?}");
    }
}

/// Two children each trigger the event once in the same slot.
#[test]
fn event_triggered_by_two_children_in_one_slot_wakes_waiter() {
    let src = r#"
module top;
  event tick;
  int n = 0;
  always @(tick) begin
    n++;
    $display("%0t step %0d", $time, n);
    if (n < 4) begin
      fork begin #1; -> tick; end join_none
      fork begin #1; -> tick; end join_none
    end
  end
  initial begin #1 -> tick; #20 $display("n=%0d", n); $finish; end
endmodule
"#;
    let out = lines(src);
    for want in ["1 step 1", "2 step 2", "3 step 3", "4 step 4", "n=4"] {
        assert!(out.iter().any(|l| l == want), "missing {want:?}: {out:?}");
    }
}

/// Triggers from children forked at different times that meet in one slot:
/// the waiter wakes in that slot, not one slot later.
#[test]
fn event_triggers_meeting_in_one_slot_wake_waiter_in_that_slot() {
    let src = r#"
module top;
  event tick;
  int n = 0;
  always @(tick) begin
    n++;
    $display("%0t step %0d", $time, n);
    if (n < 4) begin
      fork begin #1; -> tick; end join_none
      fork begin #2; -> tick; end join_none
    end
  end
  initial begin #1 -> tick; #20 $display("n=%0d", n); $finish; end
endmodule
"#;
    let out = lines(src);
    for want in ["1 step 1", "2 step 2", "3 step 3", "4 step 4"] {
        assert!(out.iter().any(|l| l == want), "missing {want:?}: {out:?}");
    }
}

/// A waiter that parks between the two triggers wakes for the second one
/// only, once; one parked before both wakes once too.
#[test]
fn event_waiter_parked_between_two_triggers_wakes_once() {
    let src = r#"
module top;
  event e;
  int a = 0, b = 0;
  initial forever begin @(e); a++; end
  initial begin
    #1;
    fork
      begin -> e; #0; -> e; end
      begin @(e); b++; end
    join_none
    #5 $display("a=%0d b=%0d", a, b);
  end
endmodule
"#;
    let out = lines(src);
    assert!(out.iter().any(|l| l == "a=2 b=1"), "{out:?}");
}
