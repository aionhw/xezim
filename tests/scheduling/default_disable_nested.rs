//! IEEE 1800 §16.15: a `default disable iff` extends to nested module
//! declarations (its signals resolving in the declaring scope), a nested
//! declaration's own default overrides the outer one, and the default
//! does not extend into a child instance.

use xezim::simulate;

#[test]
fn default_disable_iff_nested_declarations() {
    let out = simulate(
        r#"
module child(input logic clk);
  a_child: assert property (@(posedge clk) 1'b0) else $display("T|child F");
endmodule
module t;
  logic clk = 0;
  int fc_inherit = 0, fc_override = 0;
  always #5 clk = !clk;
  module m1;
    bit r = 1;
    default disable iff r;
    module m2;
      bit r = 0;
      a_inherit: assert property (@(posedge t.clk) 1'b0) else t.fc_inherit++;
    endmodule
    module m3;
      bit r2 = 0;
      default disable iff r2;
      a_override: assert property (@(posedge t.clk) 1'b0) else t.fc_override++;
    endmodule
    child u(.clk(t.clk));
  endmodule
  initial begin
    repeat (3) @(posedge clk);
    #1 $display("T|inherit fc=%0d override fc=%0d", fc_inherit, fc_override);
    $finish;
  end
endmodule
"#,
        1000,
    )
    .expect("simulation failed");
    let mut lines: Vec<String> = out
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    lines.sort();
    assert_eq!(
        lines,
        [
            "T|child F",
            "T|child F",
            "T|child F",
            "T|inherit fc=0 override fc=3",
        ],
        "{lines:?}"
    );
}
