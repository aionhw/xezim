//! §10.6.2 / §6.6.1 #1873 Item 3: `release` of an UNDRIVEN net must return
//! the net to its natural value (`z`, or the 0/1 pull of a tri0/tri1) rather
//! than leaving the forced value stuck, because nothing re-drives it.
//! Also covers release inside an edge block re-reading the driven value.
//!
//! Expected lines validated byte-for-byte against reference simulators.

use super::assignment_runner::run;

#[test]
fn release_undriven_net_returns_to_natural() {
    let src = r#"
module top;
  wire w;                 // undriven -> z
  tri0 t0;                // undriven -> pulled 0
  tri1 t1;                // undriven -> pulled 1
  initial begin
    #1;
    force w = 1'b1; force t0 = 1'b1; force t1 = 1'b0;
    #1;
    $display("R| forced w=%b t0=%b t1=%b", w, t0, t1);
    release w; release t0; release t1;
    #1;
    $display("R| after w=%b t0=%b t1=%b", w, t0, t1);
    $finish;
  end
endmodule
"#;
    let got = run("undriven", src).join("\n");
    assert_eq!(got, "forced w=1 t0=1 t1=0\nafter w=z t0=0 t1=1", "{got}");
}

#[test]
fn release_reads_driven_value_in_edge_block() {
    let src = r#"
module top;
  logic clk = 0;
  wire w = clk;               // driven net: w follows clk
  initial forever #5 clk = ~clk;
  initial begin
    force w = 1'b0;
    #1;
    $display("R| forced w=%b", w);
  end
  always @(posedge clk) begin
    release w;
    #0;
    $display("R| edge w=%b clk=%b", w, clk);
  end
  initial #30 $finish;
endmodule
"#;
    let got = run("edge_release", src).join("\n");
    assert!(
        got.lines().all(|l| l == "forced w=0" || l == "edge w=1 clk=1"),
        "{got}"
    );
}

/// What reads the net takes its undriven value at the release: continuous
/// assignments, an `always` block, a gate, a port, and a release of the last
/// forced bits. The expected values are those Icarus Verilog gives.
#[test]
fn readers_of_an_undriven_net_see_its_release() {
    let src = r#"
module rd(input wire [3:0] i, output wire [3:0] y);
  assign y = i;
endmodule
module top;
  wire [3:0] a, b, c, y;
  tri1 t;
  wire [3:0] ay = a, bz = ~b;
  wire ty = t;
  wire g;
  reg [3:0] seen;
  integer runs = 0;
  rd u(c, y);
  and (g, t, 1'b1);
  always @(a) begin seen = a; runs = runs + 1; end
  initial begin
    #1 force a = 4'h3; force b[1:0] = 2'b01; force c = 4'h5; force t = 1'b0;
    #1 $display("R| forced ay=%b bz=%b y=%b ty=%b g=%b seen=%b", ay, bz, y, ty, g, seen);
    runs = 0;
    release a; release b[1:0]; release c; release t;
    #1 $display("R| after ay=%b bz=%b y=%b ty=%b g=%b seen=%b runs=%0d", ay, bz, y, ty, g, seen, runs);
    $finish;
  end
endmodule
"#;
    let got = run("undriven_readers", src).join("\n");
    assert_eq!(
        got,
        "forced ay=0011 bz=xx10 y=0101 ty=0 g=0 seen=0011\n\
         after ay=zzzz bz=xxxx y=zzzz ty=1 g=1 seen=zzzz runs=1",
        "{got}"
    );
}
