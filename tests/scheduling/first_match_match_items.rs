//! IEEE 1800-2023 §16.9.7, §16.10: the match items of `first_match(seq,
//! item...)` run when the sequence matches, so a local variable they assign
//! reads back in the rest of the property.
//!
//! The parser dropped the items, so `x` stayed at its default and the
//! assertion failed. Core change: aionhw/xezim-core#364. Tracks
//! aionhw/xezim-core#363.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn run(prop: &str) -> Vec<String> {
    output(&format!(
        r#"
module t;
  bit clk = 0, a = 0, b = 0;
  int p = 0, f = 0;
  always #5 clk = ~clk;
  initial begin
    #2 a = 1; b = 1;
    #20 $display("%0d %0d", p, f);
    $finish;
  end
  property pr;
    int x;
    {prop};
  endproperty
  assert property (@(posedge clk) pr) p++; else f++;
endmodule
"#
    ))
}

#[test]
fn match_item_assignment_reaches_the_consequent() {
    let out = run("first_match(a ##0 b, x = 1) |-> (x == 1)");
    // the property holds on every attempt from the first edge at 5
    assert_eq!(out.len(), 1, "{out:?}");
    let (p, f) = out[0].split_once(' ').expect("p f");
    assert!(p.parse::<u32>().unwrap() > 0, "passes: {out:?}");
    assert_eq!(f, "0", "no failures: {out:?}");
}

#[test]
fn a_wrong_consequent_still_fails() {
    // the item sets x to 1, so a consequent that wants 2 must fail
    let out = run("first_match(a ##0 b, x = 1) |-> (x == 2)");
    let (_, f) = out[0].split_once(' ').expect("p f");
    assert!(f.parse::<u32>().unwrap() > 0, "fails: {out:?}");
}
