//! Where the combinational topological sort breaks a cycle (§4.4, §4.7,
//! #1728). §4.7 leaves the order open; these designs check that a stall
//! places the cycle's driver first and never an entry downstream of the
//! cycle, so no reader runs on the driver's previous value when an order
//! that avoids it exists. The settled values are the reference simulator's.

fn run(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 20).expect("simulate");
    sim.output.iter().map(|line| line.message.clone()).collect()
}

fn check(text: &[String], done: &str) {
    assert!(
        text.iter().all(|line| !line.starts_with("LEAF_HIT")
            && line != "DOWN_STALE"
            && !line.starts_with("BAD")),
        "an entry ran on the driver's previous value:\n{}",
        text.join("\n")
    );
    assert!(text.iter().any(|line| line == done), "{}", text.join("\n"));
}

/// The driver is a child instance, elaborated before the readers in its parent.
#[test]
fn a_driver_in_a_child_instance_runs_before_parent_readers() {
    let src = r#"
// The driver lives in a child instance (elaborated first), the readers are
// always blocks of the parent: the entry order of the issue reversed.
module drvmod(input logic sel, input logic [7:0] ya, yb, output logic drv);
  always @(*) begin
    drv = sel;
    if (ya == 8'hff) drv = sel;
    if (yb == 8'hff) drv = sel;
  end
endmodule
module top;
  logic sel, drv;
  logic [5:0] lim, cnt;
  logic [7:0] y [5];
  drvmod d(.sel(sel), .ya(y[3]), .yb(y[4]), .drv(drv));
  for (genvar i = 0; i < 5; i++) begin : g
    wire ena = ~drv;
    wire hit = (cnt == lim);
    always @(*) begin
      y[i] = 0;
      if (hit) y[i] = 0;
      else if (ena && (cnt <= lim)) begin
        y[i] = 8'd1;
        $display("LEAF_HIT %0d", i);
      end
    end
  end
  initial begin
    sel = 0; lim = 0; cnt = 0;
    #10;
    lim = 63;
    sel = 1;
    #1 $display("DONE drv=%b y=%0d,%0d,%0d,%0d,%0d", drv, y[0], y[1], y[2], y[3], y[4]);
  end
endmodule
"#;
    check(&run(src), "DONE drv=1 y=0,0,0,0,0");
}

/// A reader of the driver that is not on the cycle and has the widest fanout of the design.
#[test]
fn an_entry_downstream_of_a_cycle_waits_for_the_cycle() {
    let src = r#"
// A reader of the cycle's driver that is not on the cycle but has the
// widest fanout of the design: it must still run after the driver.
module leaf(input logic ena, input logic [5:0] lim, cnt, output logic [7:0] y);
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
  logic sel, drv, w;
  logic [5:0] lim, cnt;
  logic [7:0] y0, y1, y2, y3, y4;
  wire [11:0] fan;
  always @(*) begin
    drv = sel;
    if (y3 == 8'hff) drv = sel;
    if (y4 == 8'hff) drv = sel;
  end
  always @(*) begin
    w = drv;
    if (!drv && lim == 63) $display("DOWN_STALE");
  end
  for (genvar k = 0; k < 12; k++) begin : f
    assign fan[k] = w ^ k[0];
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
    #1 $display("DONE drv=%b w=%b fan=%h y=%0d,%0d,%0d,%0d,%0d", drv, w, fan, y0, y1, y2, y3, y4);
  end
endmodule
"#;
    check(&run(src), "DONE drv=1 w=1 fan=555 y=0,0,0,0,0");
}

/// A reader on the cycle whose output feeds more entries than the driver does.
#[test]
fn a_reader_on_the_cycle_with_a_wider_fanout_waits_for_the_driver() {
    let src = r#"
// A reader on the cycle (u3) has a wider fanout than the driver: its output
// feeds the driver and twelve other readers.
module leaf(input logic ena, input logic [5:0] lim, cnt, output logic [7:0] y);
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
  wire [11:0] fan;
  always @(*) begin
    drv = sel;
    if (y3 == 8'hff) drv = sel;
    if (y4 == 8'hff) drv = sel;
  end
  for (genvar k = 0; k < 12; k++) begin : f
    assign fan[k] = y3[k % 8];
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
    #1 $display("DONE drv=%b fan=%h y=%0d,%0d,%0d,%0d,%0d", drv, fan, y0, y1, y2, y3, y4);
  end
endmodule
"#;
    check(&run(src), "DONE drv=1 fan=000 y=0,0,0,0,0");
}

/// Ten readers, four of them read back by the driver.
#[test]
fn ten_readers_with_four_on_the_cycle_all_see_the_new_driver() {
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
  logic [7:0] y [10];
  always @(*) begin
    drv = sel;
    if (y[2] == 8'hff) drv = sel;
    if (y[5] == 8'hff) drv = sel;
    if (y[7] == 8'hff) drv = sel;
    if (y[9] == 8'hff) drv = sel;
  end
  leaf u0(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[0]));
  leaf u1(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[1]));
  leaf u2(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[2]));
  leaf u3(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[3]));
  leaf u4(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[4]));
  leaf u5(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[5]));
  leaf u6(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[6]));
  leaf u7(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[7]));
  leaf u8(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[8]));
  leaf u9(.ena(~drv), .lim(lim), .cnt(cnt), .y(y[9]));
  initial begin
    sel = 0; lim = 0; cnt = 0;
    #10;
    lim = 63;
    sel = 1;
    #1 $display("DONE drv=%b y=%0d", drv, y[0]);
    foreach (y[k]) if (y[k] != 0) $display("BAD y[%0d]=%0d", k, y[k]);
  end
endmodule
"#;
    check(&run(src), "DONE drv=1 y=0");
}
