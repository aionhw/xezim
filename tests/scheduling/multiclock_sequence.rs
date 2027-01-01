//! §16.13.1: a multiclocked sequence. In `@(posedge c1) a ##1 @(posedge c2)
//! b` the `##1` waits for the first tick of `c2` strictly after the tick of
//! `c1` at which `a` matched, and `b` is sampled there; with `##0` a tick of
//! `c2` in the same time step will do. The clock after a clocking event goes
//! on to the end of the sequence.

fn lines(src: &str, max_time: u64, prefix: &str) -> Vec<String> {
    let sim = xezim::simulate(src, max_time).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with(prefix))
        .collect()
}

/// `c1` rises at 5, 15, 25, ...; `c2` at 7, 21, 35, 49, ... Both rise at 35.
const CLOCKS: &str = r#"
  bit c1 = 0, c2 = 0;
  always #5 c1 = ~c1;
  always #7 c2 = ~c2;
"#;

/// `a` holds at the `c1` tick at 5 and `b` at the `c2` tick at 7: the cover
/// hits at 7, once.
#[test]
fn second_clock_samples_its_operand() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 1, b = 1;
  initial begin #10 a = 0; #1 b = 0; end
  cover property (@(posedge c1) a ##1 @(posedge c2) b) $display("MC hit t=%0t", $time);
  initial #60 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MC"), ["MC hit t=7"]);
}

/// `a` matches at the `c1` tick at 35, where `c2` ticks too. `##1` waits for
/// the `c2` tick at 49; `##0` takes the one at 35.
#[test]
fn delay_one_waits_for_a_later_tick_and_delay_zero_takes_this_one() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 0, b1 = 0, b2 = 0;
  initial begin
    #30 a = 1; b1 = 1;
    #10 a = 0; b1 = 0;
    #5 b2 = 1;
    #10 b2 = 0;
  end
  cover property (@(posedge c1) a ##1 @(posedge c2) b1) $display("MC1 t=%0t", $time);
  cover property (@(posedge c1) a ##1 @(posedge c2) b2) $display("MC2 t=%0t", $time);
  cover property (@(posedge c1) a ##0 @(posedge c2) b1) $display("MC0 t=%0t", $time);
  initial #80 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MC"), ["MC0 t=35", "MC2 t=49"]);
}

/// The clock after `@(posedge c2)` goes on to the end of the sequence: `##1 c`
/// waits for the next tick of `c2`, at 21, not of `c1`.
#[test]
fn second_clock_goes_on_to_the_end_of_the_sequence() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 1, b = 1, c = 0;
  initial begin #10 a = 0; #1 b = 0; #6 c = 1; #6 c = 0; end
  cover property (@(posedge c1) a ##1 @(posedge c2) b ##1 c) $display("MC3 t=%0t", $time);
  initial #60 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MC"), ["MC3 t=21"]);
}

/// An assertion fails at the `c2` tick whose sample misses, and an attempt
/// whose first operand misses fails at its own `c1` tick.
#[test]
fn assertion_fails_at_the_second_clock() {
    let src = format!(
        r#"
module t;
  {CLOCKS}
  bit a = 1, b = 0;
  initial #10 a = 0;
  assert property (@(posedge c1) a ##1 @(posedge c2) b) else $display("MCF t=%0t", $time);
  initial #20 $finish;
endmodule
"#
    );
    assert_eq!(lines(&src, 100, "MCF"), ["MCF t=7", "MCF t=15"]);
}

/// §16.13.2/§16.14.6: a procedural concurrent assertion whose property is
/// multiclocked. `clk` rises at 5, 15, ...; `c1` at 8, 18, ...; `c2` at
/// 3, 13, ... The one queued instance starts at the `clk` tick at 5, and
/// each clocked part is sampled at its own clock: `b`/`a` set at 6 are
/// seen at the `c1` tick at 8, not at 5. Every form passes exactly once.
#[test]
fn procedural_multiclocked_property_forms() {
    let src = r#"
module t;
  logic clk = 0, c1 = 0, c2 = 0;
  logic a = 1, b = 0, d = 0, e = 0;
  int p0 = 0, f0 = 0, pa = 0, fa = 0, pi = 0, fi = 0;
  int pf = 0, ff = 0, pe = 0, fe = 0;
  always #5 clk = !clk;
  initial begin #8 c1 = 1; forever #5 c1 = !c1; end
  initial begin #3 c2 = 1; forever #5 c2 = !c2; end
  initial begin
    a0: assert property (@(posedge clk) a ##0 @(posedge c1) b) p0++; else f0++;
    aa: assert property ((@(posedge clk) a) and (@(posedge c1) e)) pa++; else fa++;
    ai: assert property (@(posedge clk) a |-> @(posedge c1) b) pi++; else fi++;
    af: assert property (@(posedge clk) if (a) @(posedge c1) b) pf++; else ff++;
    ae: assert property (@(posedge clk) if (b) @(posedge c1) a else @(posedge c2) d)
          pe++; else fe++;
    #6 b = 1; e = 1;
    #5 d = 1;
    #13 $display("MCP %0d/%0d %0d/%0d %0d/%0d %0d/%0d %0d/%0d",
          p0, f0, pa, fa, pi, fi, pf, ff, pe, fe);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        lines(src, 100, "MCP"),
        ["MCP 1/0 1/0 1/0 1/0 1/0"]
    );
}

/// §16.13.1: an `intersect` operand naming the leading clock again does
/// not change the clock, and the intersect matches.
#[test]
fn intersect_with_the_leading_clock_named_again() {
    let src = r#"
module t;
  bit c1 = 0, s1sig = 1, s2sig = 1;
  int pc = 0, fc = 0;
  always #5 c1 = ~c1;
  sequence s1; s1sig ##1 s1sig; endsequence
  sequence s2; s2sig ##1 s2sig; endsequence
  a1: assert property (@(posedge c1) s1 intersect @(posedge c1) s2) pc++; else fc++;
  initial begin
    #45 $display("MCI pc=%0d fc=%0d", pc, fc);
    $finish;
  end
endmodule
"#;
    let out = lines(src, 100, "MCI");
    assert_eq!(out.len(), 1);
    assert!(out[0].ends_with("fc=0"), "{out:?}");
    assert!(!out[0].contains("pc=0"), "{out:?}");
}

/// §16.13.2: `always (a and @(negedge nclk) b)` under `@(posedge clk)`:
/// each `clk` tick starts an evaluation whose `b` is sampled at the
/// nearest `nclk` negedge. With both held, no attempt fails.
#[test]
fn always_over_a_multiclocked_property() {
    let src = r#"
module t;
  int p = 0, f = 0;
  logic clk = 0, nclk = 0, a = 1, b = 1;
  a1: assert property (@(posedge clk) always (a and @(negedge nclk) b)) p++; else f++;
  initial begin
    fork
      repeat (4) begin #5 clk = 1; #5 clk = 0; end
      repeat (4) begin #5 nclk = 1; #5 nclk = 0; end
    join
    #1 $display("MCA f=%0d", f);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src, 100, "MCA"), ["MCA f=0"]);
}
