//! IEEE 1800-2023 §9.4.2.1, §16.8, §17.2, A.2.10: an event formal takes a
//! whole event expression, with `or`, a comma-free list and `iff`, as its
//! actual or its default.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Of a property and a sequence.
#[test]
fn defaults_and_lists() {
    let got = lines(
        r#"
module top;
  logic clk = 0, clk2 = 0, en = 0, a = 1; int f = 0, n = 0, m = 0, k = 0, w = 0;
  always #5 clk = !clk; always #10 clk2 = !clk2; initial #22 en = 1;
  property p(event e = posedge clk); @(e) 0; endproperty
  sequence q(event e); @(e) a; endsequence
  sequence d(event e = negedge clk iff en); @(e) a; endsequence
  a1: assert property (p()) else f++;
  c1: cover property (q(posedge clk or posedge clk2)) n++;
  c2: cover property (q(posedge clk iff en)) m++;
  c3: cover property (d) k++;
  c4: cover property (q(.e((posedge clk2) or negedge clk2))) w++;
  initial begin #42 $display("T|%0d %0d %0d %0d %0d", f, n, m, k, w); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["4 6 2 2 4"]);
}

/// §16.9.3: an iff guard suppresses the second rising edge.
#[test]
fn guarded_sampled_clock_and_event_list() {
    assert_eq!(
        lines(
            r#"
module top;
  bit clk, en, d, other, e;
  always #5 clk = !clk;
  initial begin #2 d=1; e=1; en=1; #6 en=0; d=0; e=0; #11 en=1; #20 $finish; end
  initial #14 other = 1;
  always @(negedge clk)
    $display("T|%b %b", $past(d,1,,@(posedge clk iff en)),
              $past(e,1,,@(posedge clk iff en or posedge other)));
endmodule
"#
        ),
        ["1 1", "1 0", "0 0"]
    );
}
