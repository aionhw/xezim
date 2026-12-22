//! IEEE 1800-2023 §16.14.6: each instance of a module attempts its own
//! procedural concurrent assertions, on its own signals.
//!
//! An assertion's site was looked up by the scope of the process that ran
//! last, not of the edge block executing it, so all instances of `child`
//! shared the site of the first one: it attempted once per instance and the
//! other instances were never checked.

use xezim::simulate;

const SRC: &str = r#"
module child (input logic clk, a, b);
  always @(posedge clk)
    chk: assert property (a |-> b) $display("T|P|%m|%0t", $time);
      else $display("T|F|%m|%0t", $time);
endmodule

module top;
  logic clk = 0, a = 1, good = 1, bad = 0;
  child u0 (.clk, .a, .b(good));
  child u1 (.clk, .a, .b(bad));
  child u2 (.clk, .a, .b(good));
  // Another process runs between the ticks.
  always @(negedge clk) #1 a = 1;
  initial begin
    repeat (6) #5 clk = ~clk;
    $finish;
  end
endmodule
"#;

#[test]
fn each_instance_checks_its_own_procedural_assertion() {
    let sim = simulate(SRC, 1000).expect("simulate failed");
    let mut got: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    got.sort();
    let mut want: Vec<String> = ["P|top.u0", "F|top.u1", "P|top.u2"]
        .iter()
        .flat_map(|i| [5, 15, 25].map(|t| format!("T|{i}.chk|{t}")))
        .collect();
    want.sort();
    assert_eq!(got, want);
}
