//! A combinational cycle between an `always @(*)` and the instances that
//! read what it writes. Breaking the cycle has to run that driver before
//! those instances. Breaking it at the latest instance instead lets the
//! instance sample the driver's previous value for one pass: the final
//! values still settle, but the instance body executes on inputs it will
//! not keep, and a coverage count of that body disagrees with a simulator
//! that schedules the driver first.

#[test]
fn comb_cycle_runs_the_driver_before_its_readers() {
    let src = r#"
module leaf(
  input  logic       ena,
  input  logic [5:0] lim,
  input  logic [5:0] cnt,
  output logic [7:0] y
);
  logic hit;
  assign hit = (cnt == lim);
  always @(*) begin
    y = 0;
    if (hit) y = 0;
    else if (ena && (cnt <= lim)) begin
      y = 8'd1;
      $display("LEAF_HIT %m");
    end
  end
endmodule
module top;
  logic sel, drv;
  logic [5:0] lim, cnt;
  logic [7:0] y0, y1, y2, y3, y4;
  always @(*) begin
    drv = sel;
    if (y3 == 8'hff) drv = sel;
    if (y4 == 8'hff) drv = sel;
  end
  leaf u0(.ena(~drv), .lim(lim), .cnt(cnt), .y(y0));
  leaf u1(.ena(~drv), .lim(lim), .cnt(cnt), .y(y1));
  leaf u2(.ena(~drv), .lim(lim), .cnt(cnt), .y(y2));
  leaf u3(.ena(~drv), .lim(lim), .cnt(cnt), .y(y3));
  leaf u4(.ena(~drv), .lim(lim), .cnt(cnt), .y(y4));
  initial begin
    sel = 0; lim = 0; cnt = 0;
    #10;
    lim = 63;
    sel = 1;
    #1 $display("DONE drv=%b y=%0d,%0d,%0d,%0d,%0d", drv, y0, y1, y2, y3, y4);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 20).expect("simulate");
    let text: Vec<&str> = sim.output.iter().map(|line| line.message.as_str()).collect();
    assert!(
        text.iter().all(|line| !line.starts_with("LEAF_HIT")),
        "a reader ran before the driver:\n{}",
        text.join("\n")
    );
    assert!(
        text.iter().any(|line| *line == "DONE drv=1 y=0,0,0,0,0"),
        "{}",
        text.join("\n")
    );
}
