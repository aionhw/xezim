//! IEEE 1800-2017 §9.2.3, §21.2.1.7: `%m` in a `final` block names the
//! scope that holds the block. It printed the scope of the process that
//! called `$finish` (`top.h`) for every instance's final block.

const SRC: &str = r#"
module fms_tr (input logic clk); final $display("FMS %m terminating"); endmodule
module fms_host (input logic clk);
  int n = 0;
  always @(posedge clk) begin n++; if (n == 3) $finish; end
endmodule
module fms_top; logic clk = 0; always #1 clk = ~clk;
  fms_host h(.clk(clk));
  fms_tr t0(.clk(clk)); fms_tr t1(.clk(clk));
  final $display("FMS %m top final");
endmodule
"#;

#[test]
fn percent_m_in_final_block_names_its_own_scope() {
    let sim = xezim::simulate(SRC, 1000).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|l| l.starts_with("FMS"))
        .collect();
    assert!(lines.contains(&"FMS fms_top.t0 terminating"), "{lines:?}");
    assert!(lines.contains(&"FMS fms_top.t1 terminating"), "{lines:?}");
    assert!(lines.contains(&"FMS fms_top top final"), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains(".h ")), "{lines:?}");
}
