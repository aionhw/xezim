//! §16.5.1, §16.9.3: static class properties retain their slot-entry value (#2809).

#[test]
fn static_before_clocked_write() {
    let src = r#"
module top;
  class C; static int sm = 6; endclass
  logic clk = 0; always #5 clk = !clk;
  always @(posedge clk) begin C::sm = 12; $display("%0d", $sampled(C::sm)); $finish; end
endmodule
"#;
    let sim = xezim::simulate(src, 10000).unwrap();
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, ["6"]);
}

#[test]
fn multiple_writes_and_concurrent_assertion() {
    let src = r#"
module top;
  class C; static int sm = 6; endclass
  logic clk = 0; always #5 clk = !clk;
  always @(posedge clk) begin
    C::sm = C::sm + 1;
    C::sm = C::sm + 1;
    $display("sample %0d live %0d", $sampled(C::sm),C::sm);
  end
  assert property (@(posedge clk) C::sm == 6) $display("pass"); else $display("fail");
  initial #18 $finish;
endmodule
"#;
    let sim = xezim::simulate(src, 10000).unwrap();
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        messages,
        ["sample 6 live 8", "pass", "sample 8 live 10", "fail"]
    );
}
