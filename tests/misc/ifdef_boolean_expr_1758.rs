//! IEEE 1800-2023 §22.6 (#1758): parenthesized boolean expressions in
//! `` `ifdef ``, `` `ifndef `` and `` `elsif `` (`!`, `&&`, `||`, `->`, `<->`,
//! nested parentheses, and trailing comments) select the right branch without
//! leaking tokens into preprocessed output.

#[test]
fn ifdef_ifndef_elsif_boolean_expressions() {
    let src = r#"
`define A
// B is intentionally undefined
module top;
  int pass_cnt = 0;
  initial begin
`ifdef (A) // single ident
    pass_cnt++;
`endif
`ifdef (!B) /* negation */
    pass_cnt++;
`endif
`ifdef (A && !B)
    pass_cnt++;
`endif
`ifdef (A || B)
    pass_cnt++;
`endif
`ifndef (A && B)
    pass_cnt++;
`endif
`ifdef (A && B)
    pass_cnt = -100;
`elsif (A && !B)
    pass_cnt++;
`endif
`ifdef (B -> A)
    pass_cnt++;
`endif
`ifdef (A <-> !B)
    pass_cnt++;
`endif
    $display("PASS_CNT=%0d", pass_cnt);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 10).expect("simulate §22.6 boolean ifdef");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        lines.iter().any(|l| *l == "PASS_CNT=8"),
        "expected PASS_CNT=8, got: {lines:?}"
    );
}
