//! §16.13.7: a named property with two or more distinct semantic leading
//! clocks gets a separate copy of each local variable per leading clock,
//! initialised at the earliest tick of that clock at or after the attempt
//! begins, and each copy is used by its own subproperty.

fn lines(src: &str, prefix: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with(prefix))
        .collect()
}

/// The attempt begins at the `clk0` tick at 10. The `clk1` copy of `v`
/// initialises at 15, when `e` is 1; the `clk2` copy at 20, when `e` is 2.
/// A single copy initialised at the attempt's start would read `e` as 0.
#[test]
fn each_leading_clock_initialises_its_own_copy() {
    let src = r#"
module t; logic clk0 = 0, clk1 = 0, clk2 = 0; int e = 0, pc = 0, fc = 0;
  property p; int v = e;
    (@(posedge clk1) v == 1) and (@(posedge clk2) v == 2);
  endproperty
  a1: assert property (@(posedge clk0) 1'b1 |-> p) pc++; else fc++;
  initial begin
    #10 clk0 = 1; #2 e = 1; #3 clk1 = 1; #2 e = 2; #3 clk2 = 1; #5;
    $display("MCL pc=%0d fc=%0d", pc, fc);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src, "MCL"), ["MCL pc=1 fc=0"]);
}

/// Each conjunct on its own: the single semantic leading clock's tick
/// initialises the copy, not the outer clock's tick that began the attempt.
#[test]
fn single_leading_clock_initialises_at_its_tick() {
    let src = r#"
module t; logic clk0 = 0, clk1 = 0, clk2 = 0;
  int e = 0, pc1 = 0, fc1 = 0, pc2 = 0, fc2 = 0;
  property p1; int v = e; @(posedge clk1) v == 1; endproperty
  property p2; int v = e; @(posedge clk2) v == 2; endproperty
  a1: assert property (@(posedge clk0) 1'b1 |-> p1) pc1++; else fc1++;
  a2: assert property (@(posedge clk0) 1'b1 |-> p2) pc2++; else fc2++;
  initial begin
    #10 clk0 = 1; #2 e = 1; #3 clk1 = 1; #2 e = 2; #3 clk2 = 1; #5;
    $display("MCL2 p1=%0d/%0d p2=%0d/%0d", pc1, fc1, pc2, fc2);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src, "MCL2"), ["MCL2 p1=1/0 p2=1/0"]);
}
