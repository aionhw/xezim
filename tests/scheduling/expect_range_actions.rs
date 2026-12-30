//! IEEE 1800-2023 §16.17

#[test]
fn expect_range_actions() {
    let source = r#"
module more;
  bit clk;
  always #5 clk=~clk;
  initial begin
    for (int i=0;i<2;i++) begin
      expect (@(posedge clk) 1 ##[1:$] 1) break;
      $display("fell through");
    end
    $display("exit %0d",$time);
  end
  initial begin
    expect (@(posedge clk) 1 ##[4'h2:4'hA] ($time >= 35)) $display("bounded %0d",$time);
    else $display("failed %0d",$time);
  end
  initial #110 $finish;
endmodule
"#;
    let result = xezim::simulate(source, 200).expect("simulate");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["exit 15", "bounded 35"]);
}
