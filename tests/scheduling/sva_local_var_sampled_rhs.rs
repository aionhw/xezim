//! IEEE 1800-2017 §16.10, §16.5.1: the right-hand side of a local variable
//! assignment in a sequence match item reads sampled (Preponed) values. It
//! read the value after the time step's nonblocking updates, so a
//! testbench driving the input with `<=` at the clock edge made every
//! attempt fail.

#[test]
fn match_item_assignment_reads_sampled_value() {
    let src = r#"
module svl;
  logic clk = 0;
  always #1 clk++;
  logic [7:0] portin, portout;
  logic in_en, out_en;
  sequence s;
    logic [7:0] lport;
    (in_en, lport = portin) ##1 (out_en && lport == portout);
  endsequence
  a1: assert property (@(posedge clk) in_en |-> s)
    else $display("SVL FAIL at %0t", $time);
  always @(posedge clk) begin
    portout <= (portin < 4) ? portin : portin + 1;
    out_en <= in_en;
  end
  initial begin
    in_en <= 0; out_en <= 0; portin <= 0; portout <= 0;
    repeat (2) @(posedge clk);
    for (int i = 0; i < 6; i++) begin
      @(posedge clk); in_en <= 1; portin <= i;
      @(posedge clk); in_en <= 0; portin <= 0;
    end
    #14 $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let fails: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|l| l.starts_with("SVL FAIL"))
        .collect();
    assert_eq!(fails, ["SVL FAIL at 25", "SVL FAIL at 29"]);
}
