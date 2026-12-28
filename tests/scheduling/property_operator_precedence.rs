//! IEEE 1800-2023 Table 16-3, §16.12: `if`-`else`, `always`, `s_eventually`,
//! `nexttime`, `not` and the abort operators take the operand that their
//! precedence gives them.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// `|->` belongs to the property under `if` and `always`, and not to the one
/// under `not`.
#[test]
fn operands() {
    let got = lines(
        r#"
module top;
  logic clk = 0, a = 1, b = 0, c = 1; int f[8] = '{default: 0}; always #5 clk = !clk;
  p0: assert property (@(posedge clk) if (c) a |-> b) else f[0]++;
  p1: assert property (@(posedge clk) if (c) a[*1:2] |-> b) else f[1]++;
  p2: assert property (@(posedge clk) if (c) a |-> a else a |-> b) else f[2]++;
  p3: assert property (@(posedge clk) if (!c) a |-> a else a |-> b) else f[3]++;
  p4: assert property (@(posedge clk) disable iff (0) accept_on (b) a |-> b) else f[4]++;
  p5: assert property (@(posedge clk) not (a |-> b)) else f[5]++;
  p6: assert property (@(posedge clk) if (c) a and b) else f[6]++;
  p7: assert property (@(posedge clk) if (!c) a |-> b) else f[7]++;
  initial begin #42 $display("T|%p", f); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["'{4, 4, 0, 4, 4, 0, 4, 0}"]);
}
