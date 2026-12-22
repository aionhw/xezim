//! IEEE 1800-2023 §28.8, §28.14 (Table 28-8): a resistive bidirectional
//! switch (`rtran`, `rtranif0`, `rtranif1`) reduces the strength of the value
//! it passes; a strong value comes out as a pull (`%v` `Pu0`/`Pu1`). The
//! resistive switches passed the value strong, like `tran`.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 10)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn resistive_bidirectional_switches_pass_a_strong_value_as_pull() {
    let out = lines(
        r#"
module t;
  reg en = 1, dis = 0;
  wire a, b, c, d, e, f, g, h, off, i;
  assign b = 1'b1;
  assign d = 1'b0;
  assign f = 1'b1;
  assign h = 1'b1;
  assign i = 1'b1;
  rtran    (a, b);
  rtranif1 (c, d, en);
  rtranif0 (e, f, dis);
  tran     (g, h);
  rtranif1 (off, i, dis);
  initial #1 $display("R rtran=%v rtranif1=%v rtranif0=%v tran=%v src=%v open=%v", a, c, e, g, b, off);
endmodule
"#,
    );
    assert_eq!(out, ["R rtran=Pu1 rtranif1=Pu0 rtranif0=Pu1 tran=St1 src=St1 open=HiZ"]);
}

#[test]
fn a_strong_driver_on_the_far_terminal_wins_over_the_passed_pull() {
    // Each terminal has its own strong driver; what the `rtran` passes across
    // arrives as a pull and loses to it, instead of colliding into `x`.
    let out = lines(
        r#"
module t;
  wire p, q;
  assign p = 1'b0;
  assign q = 1'b1;
  rtran (p, q);
  initial #1 $display("R p=%v q=%v", p, q);
endmodule
"#,
    );
    assert_eq!(out, ["R p=St0 q=St1"]);
}

/// IEEE 1800 §28.8, §28.14. Every terminal receives an original driver's
/// strength reduced by the fewest resistive switches on any path.
#[test]
fn resistive_chains_preserve_the_strongest_path_in_either_order() {
    let out = lines(
        r#"
module top;
  wire a, b, c, d, e, f;
  assign c = 1'b1;
  assign f = 1'b1;
  rtran (a,b), (b,c);
  rtran (e,f), (d,e);
  initial #1 $display("R %v %v %v %v %v %v", a, b, c, d, e, f);
endmodule
"#,
    );
    assert_eq!(out, ["R We1 Pu1 St1 We1 Pu1 St1"]);
    let out = lines(
        r#"
module top;
  wire a, b, c;
  assign a = 1'b1;
  rtran (a,b), (b,c);
  tran (a,c);
  initial #1 $display("R %v %v %v", a, b, c);
endmodule
"#,
    );
    assert_eq!(out, ["R St1 Pu1 St1"]);
}
