//! IEEE 1800-2023 §23.3.2

#[test]
fn ordered_and_named_defaults() {
    let source = r#"
module m1(input rst = 1'b0); endmodule
module m2(input clk, input rst = 1'b1); endmodule
module m3(input rst = 1'b0); endmodule
module m4(input rst = 1'b1); endmodule
module top;
  m1 u1 (.rst());
  m2 u2 (1'b1, );
  m3 u3 (.*, .rst());
  m4 u4 ();
  initial begin #1;
    $display("%b %b %b %b", u1.rst, u2.rst, u3.rst, u4.rst);
    $finish; end
endmodule
"#;
    let result = xezim::simulate(source, 200).expect("simulate");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["z 1 z 1"]);
}
