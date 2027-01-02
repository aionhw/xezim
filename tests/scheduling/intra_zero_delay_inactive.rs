//! §4.9.3, §4.4.2.3: a blocking intra-assignment delay of `#0` schedules
//! the process as an Inactive event for the current time, so an Active
//! reader queued before it still sees the old value. The writing process
//! itself resumes after the assignment, so its next statement reads the
//! new value.

#[test]
fn intra_zero_delay_assigns_in_inactive_region() {
    let sim = xezim::simulate(
        r#"
module top;
  int x = 0, y = -1, go = 0, z = 0, w = -1;
  always @(go) z = go;
  always @(z) y = x;
  initial begin
    #1;
    go = 1;
    x = #0 1;
    w = x;
    #1;
    $display("y=%0d w=%0d x=%0d", y, w, x);
    $finish;
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["y=0 w=1 x=1"]);
}
