//! §16.12.7, Annex F (§F.5.3): an implication or followed-by antecedent
//! that admits an empty match (`a[*0:2]`) starts no consequent for it; only
//! its nonempty matches do. `a[*0:2] |-> b` with `a` low holds vacuously at
//! every tick, and failed at every tick before.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T "))
        .collect()
}

const SRC: &str = r#"
module t;
  logic clk = 0; always #5 clk = !clk;
  logic a = 0, b = 0, c = 0;
  p0: assert property (@(posedge clk) a[*0:2] |-> b) else $display("T %0t p0 fail", $time);
  p1: assert property (@(posedge clk) a[*0:2] |=> b) else $display("T %0t p1 fail", $time);
  p2: cover property (@(posedge clk) a[*0:1] #-# 1) $display("T %0t p2 cover", $time);
  p3: assert property (@(posedge clk) (c or a[*0]) |-> b) else $display("T %0t p3 fail", $time);
  initial begin
    @(negedge clk); a = 1;
    @(negedge clk); a = 0; c = 1;
    @(negedge clk); c = 0;
    #20 $finish;
  end
endmodule
"#;

#[test]
fn empty_antecedent_match_starts_no_consequent() {
    assert_eq!(
        lines(SRC),
        ["T 15 p0 fail", "T 15 p2 cover", "T 25 p1 fail", "T 25 p3 fail"],
    );
}

/// The repro: `a` stays low, so the only antecedent match is empty.
#[test]
fn never_matching_antecedent_holds() {
    let src = r#"
module t;
  logic clk = 0; always #5 clk = !clk;
  logic a = 0, b = 0;
  ap: assert property (@(posedge clk) a[*0:2] |-> b) else $display("T %0t fail", $time);
  initial #42 $finish;
endmodule
"#;
    assert_eq!(lines(src), Vec::<String>::new());
}

#[test]
fn nested_zero_length_matches_do_not_trigger_implication() {
    let out = lines(r#"
module t;
  bit clk, a; always #5 clk = !clk;
  p: assert property (@(posedge clk) first_match(a[*0:1]) |-> 0) else $display("T empty");
  q: assert property (@(posedge clk) (a[*0:1] intersect a[*0:1]) |-> 0) else $display("T intersect");
  r: assert property (@(posedge clk) (a[*0:1] and 1) |-> 0) else $display("T consumed");
  initial #7 $finish;
endmodule
"#);
    assert_eq!(out, ["T consumed"]);
}
