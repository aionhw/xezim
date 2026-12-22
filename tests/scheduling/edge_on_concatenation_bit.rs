//! §9.4.2, §11.4.12, §23.3.3: an edge of a concatenation or replication is the
//! edge of its least significant bit, and an edge of a select of one the edge
//! of the bit it names. A port connected to `{2{clk}}` leaves `{2{clk}}[0]` in
//! the child's `posedge ck[0]`. The values match Icarus where it accepts the
//! source.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|").map(str::to_owned))
        .collect()
}

/// Edges through ports: one and two levels deep, posedge, negedge and either
/// edge, in `always` and in a process, bits that differ, and a replicated
/// vector.
#[test]
fn edges_of_bits_of_a_port_connected_to_a_concatenation() {
    let got = lines(
        r#"
module ff(input clk, output reg [3:0] n = 0); always @(posedge clk) n <= n + 1; endmodule
module ffn(input clk, output reg [3:0] n); initial #1 n = 0; always @(negedge clk) n <= n + 1; endmodule
module two(input [1:0] ck, output [3:0] n0, n1, m1, output reg [3:0] e = 0, w = 0);
  ff a(.clk(ck[0]), .n(n0)); ff b(.clk(ck[1]), .n(n1)); ffn c(.clk(ck[1]), .n(m1));
  always @(edge ck[0]) e = e + 1;
  initial forever begin @(posedge ck[1]); w = w + 1; end
endmodule
module deep(input [3:0] ck, output [3:0] n0, n1, m1, e, w);
  two t(.ck(ck[2:1]), .n0(n0), .n1(n1), .m1(m1), .e(e), .w(w));
endmodule
module lsb(input [1:0] ck, output reg [3:0] n = 0); always @(posedge ck) n <= n + 1; endmodule
module top; reg a = 0, b = 0; reg [1:0] v = 0;
  wire [3:0] r0, r1, rm, re, rw, c0, c1, cm, ce, cw, d0, d1, dm, de, dw, x0, x1, xm, xe, xw, l1, l2;
  two u1(.ck({2{a}}), .n0(r0), .n1(r1), .m1(rm), .e(re), .w(rw));
  two u2(.ck({a, b}), .n0(c0), .n1(c1), .m1(cm), .e(ce), .w(cw));
  deep u3(.ck({2{a, b}}), .n0(d0), .n1(d1), .m1(dm), .e(de), .w(dw));
  two u4(.ck({1{v}}), .n0(x0), .n1(x1), .m1(xm), .e(xe), .w(xw));
  lsb u5(.ck({2{a}}), .n(l1)); lsb u6(.ck({a, b}), .n(l2));
  initial begin
    #5 repeat (3) begin #1 a = 1; #1 a = 0; end
    #1 show; #1 b = 1; #1 b = 0; #1 show; v = 1; #1 v = 2; #1 v = 3; #1 show; $finish;
  end
  task show; $display("T|r=%0d,%0d,%0d,%0d,%0d c=%0d,%0d,%0d,%0d,%0d d=%0d,%0d,%0d,%0d,%0d x=%0d,%0d,%0d,%0d,%0d l=%0d,%0d",
    r0,r1,rm,re,rw,c0,c1,cm,ce,cw,d0,d1,dm,de,dw,x0,x1,xm,xe,xw,l1,l2); endtask
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "r=3,3,3,6,3 c=0,3,3,0,3 d=3,0,0,6,0 x=0,0,0,0,0 l=3,0",
            "r=3,3,3,6,3 c=1,3,3,2,3 d=3,1,1,6,1 x=0,0,0,0,0 l=3,1",
            "r=3,3,3,6,3 c=1,3,3,2,3 d=3,1,1,6,1 x=2,1,0,3,1 l=3,1",
        ]
    );
}

/// Edges and changes of a concatenation written in the event control itself,
/// which Icarus does not parse: the counts follow from §9.4.2.
#[test]
fn edges_of_a_concatenation_in_the_event_control() {
    let got = lines(
        r#"
module top; reg a = 0, b = 0; integer p[7]; integer i;
  always @(posedge {2{a}}[0]) p[0] = p[0] + 1;
  always @(posedge {a, b}[0]) p[1] = p[1] + 1;
  always @(posedge {a, b}[1]) p[2] = p[2] + 1;
  always @(posedge {a, b}) p[3] = p[3] + 1;
  always @(negedge {2{a}}) p[4] = p[4] + 1;
  always @({2{a}}) p[5] = p[5] + 1;
  always @(posedge ({3{b, a}}[2:1])) p[6] = p[6] + 1;
  initial begin
    #1 for (i = 0; i < 7; i = i + 1) p[i] = 0;
    repeat (3) begin #1 a = 1; #1 a = 0; end
    #1 b = 1; #1 b = 0; #1 $display("T|%0d %0d %0d %0d %0d %0d %0d", p[0], p[1], p[2], p[3], p[4], p[5], p[6]); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["3 1 3 1 3 6 1"]);
}

/// The same waits on a replicated vector with an ascending range, whose bits
/// the header fold leaves to a process, and in processes that wait mid-body.
#[test]
fn waits_on_bits_of_a_replicated_vector() {
    let got = lines(
        r#"
module m(input [3:0] ck, output reg [3:0] n, k, w, c);
  initial begin n = 0; w = 0; #1 k = 0; c = 0; end
  always @(posedge ck[2]) n <= n + 1; always @(ck[3:2]) k = k + 1;
  always begin @(posedge ck[1]); w = w + 1; end
  initial forever begin @(ck[0]) c = c + 1; end
endmodule
module top; reg [0:1] a = 0; reg [1:0] d = 0; wire [3:0] n, k, w, c, n2, k2, w2, c2;
  m u({2{a}}, n, k, w, c); m v({2{d}}, n2, k2, w2, c2);
  initial begin
    #2 a = 2'b01; d = 2'b01; #1 a = 2'b10; d = 2'b10; #1 a = 2'b11; d = 2'b11; #1 a = 0; d = 0; #1 a = 2'b11; d = 2'b11;
    #1 $display("T|%0d %0d %0d %0d  %0d %0d %0d %0d", n, k, w, c, n2, k2, w2, c2); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["3 5 2 5  3 5 2 5"]);
}

/// A flop clocked by a bit of a replicated clock samples with the flops on the
/// clock itself, and a replicated reset resets.
#[test]
fn a_replicated_clock_keeps_step_with_its_source() {
    let got = lines(
        r#"
module ff(input clk, input d, output reg q = 0); always_ff @(posedge clk) q <= d; endmodule
module lane(input [1:0] ck, input ck1, input d, output [3:0] q);
  ff f0(.clk(ck1), .d(d), .q(q[0])); ff f1(.clk(ck[0]), .d(q[0]), .q(q[1]));
  ff f2(.clk(ck[1]), .d(q[1]), .q(q[2])); ff f3(.clk(ck1), .d(q[2]), .q(q[3]));
endmodule
module rst(input [3:0] rn, ck, output reg [3:0] q); genvar g;
  for (g = 0; g < 4; g++) always_ff @(posedge ck[g] or negedge rn[g]) if (!rn[g]) q[g] <= 0; else q[g] <= g[0];
endmodule
module top; logic clk = 0; wire [3:0] q, s; reg rst_n;
  lane l(.ck({2{clk}}), .ck1(clk), .d(1'b1), .q(q)); rst r(.rn({4{rst_n}}), .ck({4{clk}}), .q(s));
  initial begin
    rst_n = 0; #3 $display("T|%b %b", q, s); rst_n = 1;
    repeat (4) begin #1 clk = 1; #1 clk = 0; $display("T|%b %b", q, s); end
    rst_n = 0; #1 $display("T|%b", s); $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "0000 0000",
            "0001 1010",
            "0011 1010",
            "0111 1010",
            "1111 1010",
            "0000"
        ]
    );
}

/// A replicated clock that starts at 1 makes no edge at time 0, also for a flop
/// with an asynchronous reset that stays inactive.
#[test]
fn a_replicated_clock_that_starts_high_makes_no_edge_at_time_0() {
    let got = lines(
        r#"
module rst(input [1:0] rn, ck, output reg [1:0] q = 0, p = 0); genvar g;
  for (g = 0; g < 2; g++) always_ff @(posedge ck[g] or negedge rn[g]) if (!rn[g]) q[g] <= 0; else q[g] <= 1;
  for (g = 0; g < 2; g++) always_ff @(posedge ck[g]) p[g] <= 1;
endmodule
module top; logic clk = 1, rst_n = 1; wire [1:0] q, p;
  rst r(.rn({2{rst_n}}), .ck({2{clk}}), .q(q), .p(p));
  initial begin
    #1 $display("T|%b %b", q, p); #1 clk = 0; #1 $display("T|%b %b", q, p);
    clk = 1; #1 $display("T|%b %b", q, p); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["00 00", "00 00", "11 11"]);
}

/// §9.4.2: a wait on a replicated array element wakes when that element
/// changes, and not for its neighbours.
#[test]
fn waits_on_a_replicated_array_element() {
    let got = lines(
        r#"
module top; reg mem [0:3]; integer i = 1, p = 0, q = 0, r = 0, j;
  initial forever begin @(posedge {2{mem[i]}}); p = p + 1; end
  initial forever begin @({2{mem[i]}}); q = q + 1; end
  always @(posedge {2{mem[2]}}) r = r + 1;
  initial begin
    for (j = 0; j < 4; j++) mem[j] = 0;
    #1 p = 0; q = 0; r = 0;
    #1 mem[1] = 1; #1 mem[1] = 0; #1 mem[1] = 1; mem[2] = 1; #1 mem[3] = 1;
    #1 $display("T|%0d %0d %0d", p, q, r);
    i = 3; #1 mem[3] = 0; #1 mem[3] = 1; #1 $display("T|%0d %0d %0d", p, q, r); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["2 3 1", "3 5 1"]);
}
