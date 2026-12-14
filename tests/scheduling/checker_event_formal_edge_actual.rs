//! IEEE 1800-2023 §17.2, §17.7: a checker's `event` formal bound to an edge
//! (`ck c(posedge clk, a)`) drives `always_ff @formal` in the checker body.
//!
//! The substitution kept the checker-local name of the formal, which is no
//! signal, so the block never ran. Core change: aionhw/xezim-core#362.
//! Tracks aionhw/xezim-core#361.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn posedge_and_negedge_actuals_tick_the_block() {
    let out = output(
        r#"
checker ck(event clk, logic a);
  int n = 0;
  always_ff @clk n <= n + 1;
endchecker
module t;
  bit clk = 0, a = 1;
  ck c_pos(posedge clk, a);
  ck c_neg(negedge clk, a);
  always #5 clk = ~clk;
  initial begin
    #32;
    $display("%0d %0d", c_pos.n, c_neg.n);
    $finish;
  end
endmodule
"#,
    );
    // clk rises at 5, 15, 25 and falls at 10, 20, 30.
    assert_eq!(out, ["3 3"], "{out:?}");
}

#[test]
fn plain_event_actual_ticks_on_any_change() {
    let out = output(
        r#"
checker ck(event clk, logic a);
  int n = 0;
  always_ff @clk n <= n + 1;
endchecker
module t;
  bit clk = 0, a = 1;
  ck c_any(clk, a);
  always #5 clk = ~clk;
  initial begin
    #32;
    $display("%0d", c_any.n);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["6"], "{out:?}");
}

/// The parenthesized event control `always_ff @(formal)` waits for the edge
/// of the actual as the bare `@formal` does.
#[test]
fn parenthesized_event_control_ticks_on_the_edge() {
    let out = output(
        r#"
checker ck(event clk, logic a);
  int n = 0;
  always_ff @(clk) n <= n + 1;
endchecker
module t;
  bit clk = 0, a = 1;
  ck c_pos(posedge clk, a);
  always #5 clk = ~clk;
  initial begin
    #32;
    $display("%0d", c_pos.n);
    $finish;
  end
endmodule
"#,
    );
    // clk rises at 5, 15 and 25.
    assert_eq!(out, ["3"], "{out:?}");
}
