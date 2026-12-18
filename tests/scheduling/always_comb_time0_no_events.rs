//! IEEE 1800-2017 §9.2.2.2.2: `always_comb` runs once at time zero, after
//! the `initial` and `always` blocks have started, even when nothing else
//! is scheduled at time zero. With no other time-0 event the scheduler left
//! the loop before running the deferred time-0 entries, so `c` stayed x.

#[test]
fn always_comb_runs_at_time_zero_without_other_events() {
    let src = r#"
module acz;
  logic [3:0] c, y;
  always_comb c = 4'h9;
  assign y = c;
  final $display("ACZ c=%b y=%b", c, y);
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"ACZ c=1001 y=1001"), "{lines:?}");
}
