//! §23.3.3.3, §11.5.1: the body of a module drives single bits and ranges of
//! an inout port connected to a concatenation. Each select names the net the
//! concatenation puts there. The expected values match Icarus 13.0.

use xezim::simulate;

const SRC: &str = r#"
`timescale 1ns/1ps
module buf1(inout wire io, input wire i, t, output wire o); assign io = t ? 1'bz : i; assign o = io; endmodule
module par #(parameter P=1)(input wire m, inout wire [3:0] q); assign q[P] = m; assign q[P+1] = ~m; endmodule
module rng(input wire m, inout wire [3:0] q); assign q[2:1] = {m,~m}; endmodule
module off(input wire m, inout wire [7:4] q); assign q[4] = m; assign q[7] = ~m; endmodule
module asc(input wire m, inout wire [0:3] q); assign q[0] = m; assign q[3] = ~m; endmodule
module gen(input wire [3:0] m, inout wire [3:0] q); genvar g; for (g=0;g<4;g=g+1) begin:l buf1 b(.io(q[g]),.i(m[g]),.t(g==2),.o()); end endmodule
module mid(input wire m, inout wire [1:0] q); deep d(.m(m), .r({q[0],q[1]})); endmodule
module deep(input wire m, inout wire [1:0] r); buf1 b(.io(r[0]),.i(m),.t(1'b0),.o()); assign r[1] = ~m; endmodule
module rd(input wire [1:0] s, inout wire [3:0] q, output wire [3:0] o, output wire d, output wire [1:0] p); assign o = q; assign d = q[s]; assign p = q[2:1]; endmodule
module arr(input wire [3:0] m, inout wire [3:0] q); buf1 b[3:0](.io(q), .i(m), .t(4'b0100), .o()); endmodule
module top; reg m=0; reg [1:0] s=1;
  wire a3,a2,a1,a0, b3,b2,b1,b0, c3,c2,c1,c0, d3,d2,d1,d0, e3,e2,e1,e0, f1,f0, h3,h2,h1,h0; wire [3:0] v; wire g3,g0; wire [1:0] w;
  par #(.P(1)) u1(.m(m), .q({a3,a2,a1,a0}));
  rng u2(.m(m), .q({b3,b2,b1,b0})); off u3(.m(m), .q({c3,c2,c1,c0})); asc u4(.m(m), .q({d3,d2,d1,d0}));
  gen u5(.m({4{m}}), .q({e3,e2,e1,e0})); mid u6(.m(m), .q({f1,f0}));
  gen u7(.m({4{m}}), .q({g3,v[2:1],g0})); arr u9(.m({4{m}}), .q({h3,h2,h1,h0}));
  wire z1; wire y; assign y = m; wire [3:0] o; wire d; wire [1:0] p; rd u8(.s(s), .q({y,y,y,y}), .o(o), .d(d), .p(p));
  wire t0,t1; par2 u10(.m(m), .q({t1,t0})); assign t0 = 1'bz; assign t1 = m;
  initial begin #1 show; m=1; s=0; #1 show; m=0; s=3; #1 show; $finish; end
  task show; $display("T|m=%b par=%b rng=%b off=%b asc=%b gen=%b nest=%b mix=%b arr=%b rd=%b,%b,%b two=%b", m,{a3,a2,a1,a0},{b3,b2,b1,b0},{c3,c2,c1,c0},{d3,d2,d1,d0},{e3,e2,e1,e0},{f1,f0},{g3,v[2:1],g0},{h3,h2,h1,h0},o,d,p,{t1,t0}); endtask
endmodule
module par2(input wire m, inout wire [1:0] q); assign q[0]=m; assign q[1]=~m; endmodule
"#;

#[test]
fn selects_of_an_inout_port_drive_the_nets_of_its_concatenation() {
    let sim = simulate(SRC, 10).expect("simulate");
    let got: Vec<_> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    let want = [
        "m=0 par=z10z rng=z01z off=1zz0 asc=0zz1 gen=0z00 nest=01 mix=0z00 arr=0z00 rd=0000,0,00 two=x0",
        "m=1 par=z01z rng=z10z off=0zz1 asc=1zz0 gen=1z11 nest=10 mix=1z11 arr=1z11 rd=1111,1,11 two=x1",
        "m=0 par=z10z rng=z01z off=1zz0 asc=0zz1 gen=0z00 nest=01 mix=0z00 arr=0z00 rd=0000,0,00 two=x0",
    ];
    assert_eq!(got, want);
}
