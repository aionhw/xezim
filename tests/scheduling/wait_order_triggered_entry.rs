//! IEEE 1800-2017 §15.5.4: `wait_order` entry state and failure reporting.
//! Only the first event can wait for the persistent triggered event; a
//! later event already `.triggered` in the entry time step has already
//! failed the sequence. Without an else clause a failure is a run-time
//! error, not a warning.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 10000)
        .expect("sim")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn first_event_already_triggered_counts_as_satisfied() {
    let out = run(r#"
module top;
  event a, b;
  int f;
  initial begin
    ->a;
    fork
      begin wait_order(a, b) f = 1; else f = 2; end
      begin #1 ->b; end
    join
    $display("f=%0d", f);
    $finish;
  end
endmodule
"#);
    assert!(out.iter().any(|m| m == "f=1"), "output: {:?}", out);
}

#[test]
fn later_event_already_triggered_fails_at_entry() {
    let out = run(r#"
module top;
  event a, b;
  int f;
  initial begin
    ->b;
    wait_order(a, b) f = 1; else f = 2;
    $display("f=%0d", f);
    $finish;
  end
  initial begin #10 $display("TIMEOUT"); $finish; end
endmodule
"#);
    assert!(out.iter().any(|m| m == "f=2"), "output: {:?}", out);
    assert!(!out.iter().any(|m| m == "TIMEOUT"), "output: {:?}", out);
}

#[test]
fn single_event_already_triggered_passes() {
    let out = run(r#"
module top;
  event a;
  int f;
  initial begin
    ->a;
    wait_order(a) f = 1; else f = 2;
    $display("f=%0d", f);
    $finish;
  end
  initial begin #10 $display("TIMEOUT"); $finish; end
endmodule
"#);
    assert!(out.iter().any(|m| m == "f=1"), "output: {:?}", out);
}

#[test]
fn failure_without_else_is_a_run_time_error() {
    let out = run(r#"
module top;
  event a, b;
  int f;
  initial begin
    fork
      begin #2 ->b; end
      begin wait_order(a, b) f = 1; end
    join
    $display("done f=%0d", f);
    $finish;
  end
endmodule
"#);
    assert!(
        out.iter().any(|m| m.starts_with("** Error: wait_order")),
        "output: {:?}",
        out
    );
    assert!(
        !out.iter().any(|m| m.contains("[warning] wait_order")),
        "output: {:?}",
        out
    );
    assert!(out.iter().any(|m| m == "done f=0"), "output: {:?}", out);
}
