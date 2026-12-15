//! IEEE 1800-2017 §6.17, §15.5.5: `event done = ack;` makes both names
//! refer to one synchronization object, so triggering either one wakes the
//! processes waiting on either one. A wait on `done` never woke.

#[test]
fn event_declared_with_alias_initializer_shares_triggers() {
    let src = r#"
module eadi;
  event ack;
  event done = ack;
  int na, nd;
  initial begin
    #1 -> ack;
    #1 -> done;
    #1 $display("EADI na=%0d nd=%0d", na, nd);
    $finish;
  end
  always @(ack)  na++;
  always @(done) nd++;
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"EADI na=2 nd=2"), "{lines:?}");
}
