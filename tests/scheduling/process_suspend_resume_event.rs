//! §9.7: a process suspended while waiting on an event control is
//! desensitized from it; `resume()` resensitizes it to the same control.
//! A trigger (or clock edge) during suspension is lost and does not
//! advance the process past the wait on resume.

use xezim::simulate;

#[test]
fn suspended_event_waiter_needs_a_new_trigger_after_resume() {
    let src = r#"
module top;
  process p;
  event e;
  int stage = 0;
  initial begin
    fork begin
      p = process::self();
      @e; stage = 1;
      @e; stage = 2;
    end join_none
    #1; p.suspend();
    #1; ->e;
    #1;
    if (stage != 0) $display("FAIL during %0d", stage);
    p.resume();
    #1;
    if (stage != 0) $display("FAIL resumed %0d", stage);
    ->e; #1;
    if (stage != 1) $display("FAIL first %0d", stage);
    ->e; #1;
    $display("STAGE|%0d", stage);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(out, vec!["STAGE|2"]);
}

#[test]
fn suspended_edge_waiter_needs_a_new_edge_after_resume() {
    let src = r#"
module top;
  process p;
  logic clk = 0;
  int stage = 0;
  initial begin
    fork begin
      p = process::self();
      @(posedge clk); stage = 1;
    end join_none
    #1; p.suspend();
    #1; clk = 1;
    #1; p.resume();
    #1;
    if (stage != 0) $display("FAIL resumed %0d", stage);
    clk = 0; #1; clk = 1; #1;
    $display("STAGE|%0d", stage);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(out, vec!["STAGE|1"]);
}
