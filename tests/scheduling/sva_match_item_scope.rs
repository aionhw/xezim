//! IEEE 1800-2023 §21.2.1.7, §16.10, §16.11: a subroutine called from a
//! sequence match item runs in the scope of the assertion evaluating it, as
//! the assertion's action block does, so `%m` names that instance (and the
//! assertion's label), and a function's `%m` names its declaring instance.
//!
//! Match items ran with the scope of whatever process was current at the
//! clock tick (none), so `%m` printed the root: the top module's name, or
//! the internal name of the hierarchy root with two top modules.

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

#[test]
fn match_item_percent_m_names_the_assertion_scope() {
    let src = r#"
module m(input logic clk, a);
  property p;
    int lv;
    @(posedge clk) (a, lv = 5) ##1 (1, $display("T %0t lv=%0d %m", $time, lv));
  endproperty
  ap: assert property (p);
  assert property (@(posedge clk) a ##1 (1, $display("T %0t unlabeled %m", $time)));
  always @(posedge clk) begin : blk
    pp: assert property (a ##1 (1, $display("T %0t procedural %m", $time)));
  end
  function void f(); $display("T %0t f %m", $time); endfunction
  fp: assert property (@(posedge clk) a ##1 (1, f()));
endmodule
module t;
  logic clk = 0; always #5 clk = !clk;
  logic a = 1;
  m u1(.clk(clk), .a(a));
  initial #22 $finish;
endmodule
module t2;   // a second top module
endmodule
"#;
    let mut out = lines(src);
    out.sort();
    assert_eq!(
        out,
        [
            "T 15 f t.u1.f",
            "T 15 lv=5 t.u1.ap",
            "T 15 procedural t.u1.blk.pp",
            "T 15 unlabeled t.u1",
        ],
    );
}

/// The repro: the only assertion of the design, so no process scope was
/// left over at the tick and `%m` printed the hierarchy root's name.
#[test]
fn match_item_with_local_variable_in_an_instance() {
    let src = r#"
module m(input logic clk, a);
  property p;
    int lv;
    @(posedge clk) (a, lv = 5) ##1 (1, $display("T %0t lv=%0d in %m", $time, lv));
  endproperty
  ap: assert property (p);
endmodule
module t;
  logic clk = 0; always #5 clk = !clk;
  logic a = 1;
  m u1(.clk(clk), .a(a));
  initial #22 $finish;
endmodule
module t2;   // a second top module
endmodule
"#;
    assert_eq!(lines(src), ["T 15 lv=5 in t.u1.ap"]);
}
