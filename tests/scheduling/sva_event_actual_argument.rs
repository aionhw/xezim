//! §16.8.2, A.2.10: a formal argument of type `event` of a named sequence or property takes an
//! event_expression actual, `q(posedge clk2)`, and the formal used as a clocking event (`@(e)`)
//! then clocks the body on that edge. The parser read only an ordinary expression there, so
//! `posedge` in an actual argument was a parse error and the file was rejected.

fn check(source: &str, expected: &[&str]) {
    let actual: Vec<_> = xezim::simulate(source, 1_000_000)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|s| s.starts_with("T|"))
        .collect();
    assert_eq!(actual, expected);
}

/// `posedge`, `negedge` and a named `.e(posedge clk2)` actual, for a sequence and a property,
/// in an instantiated module. `b` stays 0, so each attempt fails one clock after it starts.
#[test]
fn edge_actuals_clock_sequence_and_property_formals() {
    check(
        r#"
`timescale 1ns/1ns
module m(input logic clk2);
  logic a = 1, b = 0;
  sequence q_e(event e);
    @(e) a ##1 b;
  endsequence
  property p_e(event e, logic x);
    @(e) x |-> ##1 b;
  endproperty
  ap_q: assert property (q_e(posedge clk2)) else $display("T|%0t q", $time);
  ap_n: assert property (q_e(negedge clk2)) else $display("T|%0t n", $time);
  ap_p: assert property (p_e(posedge clk2, a)) else $display("T|%0t p", $time);
  ap_x: assert property (q_e(.e(posedge clk2))) else $display("T|%0t x", $time);
endmodule
module t;
  logic clk2 = 0;
  always #5 clk2 = !clk2;
  m u(clk2);
  initial #32 $finish;
endmodule
"#,
        &[
            "T|15 q", "T|15 p", "T|15 x", "T|20 n", "T|25 q", "T|25 p", "T|25 x", "T|30 n",
        ],
    );
}

/// The example of the report: a top-level `ap_qe` on `q_e(posedge clk2)` fails like the same
/// sequence written with `@(posedge clk2)` in its body.
#[test]
fn posedge_actual_matches_the_written_clock() {
    let body = |seq: &str, inst: &str| {
        format!(
            r#"
module t;
  logic clk = 0, clk2 = 0;
  always #5 clk = !clk;
  always #5 clk2 = !clk2;
  logic a = 1, b = 0;
  {seq}
  ap_qe: assert property ({inst}) else $display("T|%0t", $time);
  initial #42 $finish;
endmodule
"#
        )
    };
    let expected = ["T|15", "T|25", "T|35"];
    check(
        &body("sequence q_e(event e); @(e) a ##1 b; endsequence", "q_e(posedge clk2)"),
        &expected,
    );
    check(
        &body("sequence q_e; @(posedge clk2) a ##1 b; endsequence", "q_e"),
        &expected,
    );
}
