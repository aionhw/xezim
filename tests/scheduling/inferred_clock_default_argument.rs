//! IEEE 1800-2023 §16.14.7: `$inferred_clock` as the default of a formal
//! argument is replaced by the clock inferred where the property is
//! instantiated; for the top-level instance of an assertion that is the
//! assertion's own inferred clock, here the default clocking. The clocking
//! event `@(c)` read as `$inferred_clock` (a constant 0), so the assertion
//! never ran.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn a_defaulted_inferred_clock_is_the_default_clocking() {
    let out = lines(
        r#"
module t;
  bit clk = 0, a = 1;
  int m = 0, f = 0;
  always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  default disable iff 1'b0;
  property pr(bit e, event c = $inferred_clock, bit d = $inferred_disable);
    @(c) disable iff (d) e;
  endproperty
  assert property (pr(a)) m++; else f++;
  cover property (pr(a)) m++;
  initial #30 begin $display("R m=%0d f=%0d", m, f); $finish; end
endmodule
"#,
    );
    // Ticks at 5, 15 and 25: one pass and one cover each.
    assert_eq!(out, ["R m=6 f=0"]);
}

#[test]
fn an_explicit_clock_actual_still_wins() {
    let out = lines(
        r#"
module t;
  bit clk = 0, clk2 = 0, a = 1;
  int m = 0;
  always #5 clk = ~clk;
  always #10 clk2 = ~clk2;
  default clocking cb @(posedge clk); endclocking
  property pr(bit e, event c = $inferred_clock); @(c) e; endproperty
  assert property (pr(a, clk2)) m++;
  initial #30 begin $display("R m=%0d", m); $finish; end
endmodule
"#,
    );
    // `@(clk2)`: clk2 changes at 10 and 20 before 30.
    assert_eq!(out, ["R m=2"]);
}

#[test]
fn a_defaulted_clock_keeps_the_event_filter() {
    let out = lines(r#"
module t;
  bit clk = 0, en = 0;
  int hits = 0;
  always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  property p(event c = $inferred_clock); @(c iff en) 1'b1; endproperty
  cover property (p()) hits++;
  initial begin #12 en = 1; #10 en = 0; #8 $display("R hits=%0d", hits); $finish; end
endmodule
"#);
    assert_eq!(out, ["R hits=1"]);
}
