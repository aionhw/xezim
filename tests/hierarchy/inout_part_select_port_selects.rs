//! §23.3.3.3, §11.5.1: the body of a module drives single bits and ranges of
//! an inout port connected to a part-select of a net with constant bounds,
//! a range (`v[4:1]`) or an indexed part-select (`v[3+:4]`), also through an
//! indexed part-select of the port (`q[0 +: 2]`). The port and the selected
//! bits are one net, so every driver inside reaches the parent.
//! The expected values match Icarus 13.0.

use xezim::simulate;

const SRC: &str = r#"
`timescale 1ns/1ps
module buf1(inout wire io, input wire i, t, output wire o); assign io = t ? 1'bz : i; assign o = io; endmodule
module bitd(input wire m, inout wire [1:0] q); assign q[0] = m; endmodule
module rng(input wire m, inout wire [3:0] q); assign q[2:1] = {m, ~m}; endmodule
module asc(input wire m, inout wire [0:3] q); assign q[0] = m; assign q[3] = ~m; endmodule
module off(input wire m, inout wire [7:4] q); assign q[4] = m; assign q[7] = ~m; endmodule
module gen(input wire m, inout wire [3:0] q); genvar g; for (g = 0; g < 4; g = g + 1) begin : l buf1 b(.io(q[g]), .i(m), .t(g == 2), .o()); end endmodule
module mid(input wire m, inout wire [3:0] q); gen u(.m(m), .q(q[3:0])); endmodule
module rd(inout wire [3:0] q, input wire [1:0] s, output wire d, output wire [1:0] p, output wire [3:0] o); assign d = q[s]; assign p = q[2:1]; assign o = q; endmodule
module whole(input wire m, inout wire [1:0] q); assign q = {~m, m}; endmodule
module ixd(input wire m, inout wire [3:0] q); assign q[0 +: 2] = {m, ~m}; assign q[3 -: 1] = m; endmodule
module ixa(input wire m, inout wire [0:3] q); assign q[1 +: 2] = {~m, m}; endmodule
module top;
  reg m = 0; reg [1:0] s = 1;
  wire [3:0] a; wire [5:0] b; wire [0:7] c; wire [9:0] e; wire [7:0] f; wire [7:0] g; wire [5:0] h; wire [3:0] k;
  wire d; wire [1:0] p; wire [3:0] o; wire [3:0] n; wire [0:5] t; wire [7:0] x; wire [7:0] y; wire [5:0] z;
  bitd  u1(.m(m), .q(a[1:0]));
  rng   u2(.m(m), .q(b[4:1]));
  asc   u3(.m(m), .q(c[2:5]));
  off   u4(.m(m), .q(e[8:5]));
  gen   u5(.m(m), .q(f[5:2]));
  mid   u6(.m(m), .q(g[7:4]));
  assign h[3] = m; assign h[1] = ~m;
  rd    u7(.q(h[4:1]), .s(s), .d(d), .p(p), .o(o));
  whole u8(.m(m), .q(k[2:1]));
  bitd  u9(.m(m), .q(n[2-:2]));
  asc   u10(.m(m), .q(t[1+:4]));
  off   u11(.m(m), .q(x[3+:4]));
  ixd   u12(.m(m), .q(y[6:3]));
  ixa   u13(.m(m), .q(z[5:2]));
  initial begin #1 show; m = 1; s = 2; #1 show; $finish; end
  task show; $display("T|m=%b bit=%b,%b rng=%b asc=%b off=%b gen=%b mid=%b rd=%b,%b,%b whole=%b idx=%b,%b,%b ix=%b,%b", m, a, u1.q, b, c, e, f, g, d, p, o, k, n, t, x, y, z); endtask
endmodule
"#;

#[test]
fn selects_of_an_inout_port_drive_the_bits_of_its_part_select() {
    let sim = simulate(SRC, 10).expect("simulate");
    let got: Vec<_> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    let want = [
        "m=0 bit=zzz0,z0 rng=zz01zz asc=zz0zz1zz off=z1zz0zzzzz gen=zz0z00zz mid=0z00zzzz rd=z,0z,z0z1 whole=z10z idx=zz0z,z0zz1z,z1zz0zzz ix=z0z01zzz,z10zzz",
        "m=1 bit=zzz1,z1 rng=zz10zz asc=zz1zz0zz off=z0zz1zzzzz gen=zz1z11zz mid=1z11zzzz rd=1,1z,z1z0 whole=z01z idx=zz1z,z1zz0z,z0zz1zzz ix=z1z10zzz,z01zzz",
    ];
    assert_eq!(got, want);
}
