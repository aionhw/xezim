//! IEEE 1800-2023 §14.14, §16.9.4: `$global_clock` is the event expression of
//! the global clocking.
//!
//! `@($global_clock)` and `assert property (@($global_clock) ...)` tick with
//! the declared edge, as does the clocking name itself, and a use before the
//! declaration works.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn run(edge: &str, declare_first: bool) -> Vec<String> {
    let decl = format!("global clocking gck @({edge} clk); endclocking");
    let uses = r#"
  always @($global_clock) n <= n + 1;
  always @(gck) m <= m + 1;
  assert property (@($global_clock) 1'b1) p++;"#;
    let (first, second) = if declare_first {
        (decl.as_str(), uses)
    } else {
        (uses, decl.as_str())
    };
    output(&format!(
        r#"
module t;
  bit clk = 0;
  int n = 0, m = 0, p = 0;
  always #5 clk = ~clk;
  {first}
  {second}
  initial begin
    #32 $display("%0d %0d %0d", n, m, p);
    $finish;
  end
endmodule
"#
    ))
}

#[test]
fn global_clock_ticks_with_the_declared_posedge() {
    // posedges at 5, 15 and 25
    assert_eq!(run("posedge", true), ["3 3 3"]);
}

#[test]
fn global_clock_ticks_with_the_declared_negedge() {
    // negedges at 10, 20 and 30
    assert_eq!(run("negedge", true), ["3 3 3"]);
}

#[test]
fn a_use_before_the_declaration_works() {
    assert_eq!(run("posedge", false), ["3 3 3"]);
}
