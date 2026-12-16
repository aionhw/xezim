//! IEEE 1800-2023 §14.3, §16.14.6 b): a property or sequence declared in a
//! clocking block is clocked by the block's event, and `cb.name` names it.
//! `assert property (cb.p)` failed on every tick: the declaration was skipped,
//! so `cb.p` read as nothing.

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
fn a_property_of_a_clocking_block_runs_on_the_block_clock() {
    let out = lines(
        r#"
module t;
  bit clk = 0, a = 1, b = 0;
  int p = 0, f = 0;
  always #5 clk = ~clk;
  clocking cb @(posedge clk);
    property pp; a; endproperty
    property pb; b; endproperty
  endclocking
  assert property (cb.pp) p++; else f++;
  assert property (cb.pb) else $display("R fail t=%0t", $time);
  initial begin #30 $display("R p=%0d f=%0d", p, f); $finish; end
endmodule
"#,
    );
    assert_eq!(out, ["R fail t=5", "R fail t=15", "R fail t=25", "R p=3 f=0"]);
}

#[test]
fn a_sequence_of_a_clocking_block_runs_on_the_block_clock() {
    // `a ##1 b` on negedge: a at 10, b at 20.
    let out = lines(
        r#"
module t;
  bit clk = 0, a = 0, b = 0;
  always #5 clk = ~clk;
  clocking cn @(negedge clk);
    sequence s; a ##1 b; endsequence
  endclocking
  initial begin #8 a = 1; #4 a = 0; b = 1; #10 b = 0; end
  cover property (cn.s) $display("R s t=%0t", $time);
endmodule
"#,
    );
    assert_eq!(out, ["R s t=20"]);
}
