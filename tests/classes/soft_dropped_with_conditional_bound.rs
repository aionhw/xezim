//! IEEE 1800-2017 §18.5.14.1: a soft constraint that cannot hold with the
//! hard constraints is discarded and randomize() succeeds. With a hard
//! bound written with the conditional operator (§11.4.11),
//! `m0 >= ((lo >= 0) ? lo : 0)`, the joint solver left the bound to the
//! evaluator, which judges it only once `lo` and `m0` are fixed. It could
//! not prove the set with `soft m1 == -1` infeasible, ran out of its budget
//! trying values of `lo`, never dropped the soft constraint, and
//! randomize() returned 0. A relation on a conditional operand is now the
//! relation on the arm its condition selects.

#[test]
fn soft_constraint_dropped_against_a_conditional_bound() {
    let src = r#"
class c;
  rand int lo, m0, m1;
  constraint k { soft m1 == -1; m0 >= ((lo >= 0) ? lo : 0); m0 <= m1; }
endclass
class c_left;
  rand int lo, m0, m1;
  constraint k { soft m1 == -1; ((lo >= 0) ? lo : 0) <= m0; !(m0 > m1); }
endclass
class c_neg;
  rand int lo; rand int unsigned m0;
  constraint k { lo inside {[-4:4]}; !(m0 != ((lo > 0) ? lo : -lo)); }
endclass
class c_keep;
  rand int lo, m0, m1;
  constraint k { soft m1 == 7; m0 >= ((lo >= 0) ? lo : 0); m0 <= m1; }
endclass
module top;
  c a; c_left b; c_neg n; c_keep k;
  int fails, bad;
  initial begin
    a = new(); b = new(); n = new(); k = new();
    repeat (20) begin
      if (!a.randomize()) fails++;
      else if (!(a.m0 >= ((a.lo >= 0) ? a.lo : 0) && a.m0 <= a.m1)) bad++;
      if (!b.randomize()) fails++;
      else if (!(b.m0 >= ((b.lo >= 0) ? b.lo : 0) && b.m0 <= b.m1)) bad++;
      if (!n.randomize()) fails++;
      else if (!(n.lo >= -4 && n.lo <= 4 && n.m0 == ((n.lo > 0) ? n.lo : -n.lo))) bad++;
      if (!k.randomize()) fails++;
      else if (!(k.m1 == 7 && k.m0 <= 7 && k.m0 >= ((k.lo >= 0) ? k.lo : 0))) bad++;
    end
    $display("T|fails=%0d bad=%0d", fails, bad);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate soft with conditional bound");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, ["T|fails=0 bad=0"]);
}
