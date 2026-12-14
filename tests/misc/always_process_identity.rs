//! §9.7 per-process identity (`process::self()`, `status()`, `suspend()`,
//! `resume()`, `kill()`) across `always @(posedge clk)`, `always_ff`,
//! `always_comb`, `always @*`, and multiply-instantiated `always` blocks.

use xezim::simulate;

fn t_lines(src: &str, max_time: u64) -> Vec<String> {
    let sim = simulate(src, max_time).expect("simulation failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

#[test]
fn always_edge_blocks_have_distinct_process_self_and_stable_across_fires() {
    let src = r#"
module top;
  logic clk = 0;
  process pa1, pa2, pc;
  int eq1 = 1, eq2 = 1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (pa1 == null) pa1 = process::self();
    else eq1 &= (pa1 == process::self());
  end
  always @(posedge clk) begin
    if (pa2 == null) pa2 = process::self();
    else eq2 &= (pa2 == process::self());
  end
  initial begin
    pc = process::self();
  end
  initial #40 begin
    $display("T|nonnull=%0d", (pa1 != null) && (pa2 != null) && (pc != null));
    $display("T|distinct=%0d", (pa1 != pa2) && (pa1 != pc) && (pa2 != pc));
    $display("T|stable=%0d", eq1 && eq2);
    $display("T|statuses=%0d,%0d", pa1.status(), pa2.status());
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|nonnull=1",
            "T|distinct=1",
            "T|stable=1",
            "T|statuses=2,2",
        ]
    );
}

#[test]
fn always_comb_star_and_multi_instance_have_distinct_process_self() {
    let src = r#"
module sub(input logic clk);
  process p;
  always @(posedge clk) begin
    if (p == null) p = process::self();
  end
endmodule

module top;
  logic clk = 0;
  logic a = 0, b = 0;
  process p_clk, p_comb1, p_comb2, p_star, p_init;
  always #5 begin
    if (p_clk == null) p_clk = process::self();
    clk = ~clk;
  end
  always_comb begin
    a = clk;
    if (p_comb1 == null) p_comb1 = process::self();
  end
  always_comb begin
    b = ~clk;
    if (p_comb2 == null) p_comb2 = process::self();
  end
  always @* begin
    if (clk || !clk) begin
      if (p_star == null) p_star = process::self();
    end
  end
  sub u1(clk);
  sub u2(clk);
  initial begin
    p_init = process::self();
    #20;
    $display("T|comb_distinct=%0d",
      (p_comb1 != null) && (p_comb2 != null) && (p_star != null)
      && (p_comb1 != p_comb2) && (p_comb1 != p_star) && (p_comb2 != p_star)
      && (p_comb1 != p_clk) && (p_comb1 != p_init));
    $display("T|inst_distinct=%0d",
      (u1.p != null) && (u2.p != null) && (u1.p != u2.p) && (u1.p != p_comb1));
    $display("T|statuses=%0d,%0d,%0d,%0d",
      p_init.status(), p_comb1.status(), u1.p.status(), u2.p.status());
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|comb_distinct=1",
            "T|inst_distinct=1",
            "T|statuses=1,2,2,2",
        ]
    );
}

#[test]
fn always_edge_block_supports_suspend_resume_and_kill() {
    let src = r#"
module top;
  logic clk = 0;
  int cnt1 = 0, cnt2 = 0;
  process p1, p2;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (p1 == null) p1 = process::self();
    cnt1++;
  end
  always @(posedge clk) begin
    if (p2 == null) p2 = process::self();
    cnt2++;
  end
  initial begin
    #12;
    $display("T|s1=%0d cnt1=%0d cnt2=%0d", p1.status(), cnt1, cnt2);
    p1.suspend();
    $display("T|susp=%0d", p1.status());
    #20;
    $display("T|paused cnt1=%0d cnt2=%0d", cnt1, cnt2);
    p1.resume();
    #12;
    $display("T|resumed s1=%0d moved=%0d cnt2=%0d", p1.status(), cnt1 > 1, cnt2);
    p1.kill();
    $display("T|killed=%0d", p1.status());
    begin
      int snap = cnt1;
      #20;
      $display("T|after_kill same=%0d cnt2=%0d", cnt1 == snap, cnt2);
    end
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|s1=2 cnt1=1 cnt2=1",
            "T|susp=3",
            "T|paused cnt1=1 cnt2=3",
            "T|resumed s1=2 moved=1 cnt2=4",
            "T|killed=4",
            "T|after_kill same=1 cnt2=6",
        ]
    );
}
