//! IEEE 1800-2023 §9.2.2.2: two `always_comb` blocks that each begin with
//! default assignments and read each other's outputs settle without hitting
//! the settle limit when their outputs end unchanged (#1736).

#[test]
fn mutual_always_comb_default_assignments_converge() {
    let src = r#"module top;
  logic clk = 0;
  logic req, gnt, busy_q = 0;
  logic [3:0] cnt_q = 0, nxt;
  always_comb begin
    req = 1'b0;
    nxt = cnt_q;
    if (!busy_q) begin
      req = 1'b1;
      if (gnt) nxt = cnt_q + 1;
    end
  end
  always_comb begin
    gnt = 1'b0;
    if (req) gnt = 1'b1;
  end
  always_ff @(posedge clk) cnt_q <= nxt;
  initial begin
    repeat (5) begin #5 clk = 1; #5 clk = 0; end
    $display("cnt=%0d", cnt_q);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["cnt=5"]);
    assert_eq!(
        sim.settle_limit_report().0,
        0,
        "mutual default-assignment always_comb blocks should converge without hitting settle limit"
    );
}

#[test]
fn genuine_comb_oscillator_still_hits_settle_limit() {
    let src = r#"module top;
  logic a = 0, b = 0;
  always_comb a = ~b;
  always_comb b = a;
  initial begin
    #1 $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    assert!(
        sim.settle_limit_report().0 > 0,
        "a genuine combinational oscillator must still report non-convergence"
    );
}
