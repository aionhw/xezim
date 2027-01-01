//! §16.16.1: a multiclocked sequence or property with a unique
//! semantic leading clock attempts on that clock when no explicit,
//! inferred or default leading clock is given: the first arm of a
//! concatenation, the antecedent of an implication, and the sequence
//! of `strong(...)` each supply it.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 200).unwrap_or_else(|e| panic!("simulation failed: {e}\n{src}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn leading_clock_from_first_concatenation_arm() {
    let src = r#"
module t;
  logic clk = 0, nclk = 0, a = 1, b = 1;
  int pc = 0, fc = 0;
  always #5 clk = !clk;
  always begin #2; forever #5 nclk = !nclk; end
  a1: assert property ((@(posedge clk) a) ##1 (@(negedge nclk) b)) pc++; else fc++;
  initial begin
    #40 $display("L|%0d|%0d", pc, fc);
    $finish;
  end
endmodule
"#;
    let out = lines(src);
    assert_eq!(out.len(), 1);
    assert!(out[0].starts_with("L|") && !out[0].starts_with("L|0|"), "{out:?}");
    assert!(out[0].ends_with("|0"), "{out:?}");
}

#[test]
fn leading_clock_from_implication_antecedent() {
    let src = r#"
module t;
  logic clk = 0, nclk = 0, a = 1, b = 0, c = 0;
  int pc = 0, fc = 0;
  always #5 clk = !clk;
  always begin #2; forever #5 nclk = !nclk; end
  a1: assert property ((@(posedge clk) a ##1 @(negedge nclk) b) |=> c)
    pc++; else fc++;
  initial begin
    #6 b = 1;
    #5 c = 1;
    #21 $display("L|%0d|%0d", pc, fc);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src), vec!["L|2|0"]); // attempts starting at t=5 and t=15 pass by t=32
}

#[test]
fn leading_clock_from_strong_sequence() {
    let src = r#"
module t;
  logic clk = 0, nclk = 0, a = 1, b = 1;
  int pc = 0, fc = 0;
  always #5 clk = !clk;
  always begin #2; forever #5 nclk = !nclk; end
  a1: assert property (strong(@(posedge clk) a ##1 @(negedge nclk) b))
    pc++; else fc++;
  initial begin
    #40 $display("L|%0d|%0d", pc, fc);
    $finish;
  end
endmodule
"#;
    let out = lines(src);
    assert_eq!(out.len(), 1);
    assert!(out[0].starts_with("L|") && !out[0].starts_with("L|0|"), "{out:?}");
    assert!(out[0].ends_with("|0"), "{out:?}");
}
