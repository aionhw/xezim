//! §11.5.1, §11.6.1: a terminal of a UDP instance or a timing check that
//! selects a bit by a constant expression names the bit its index labels, a
//! negative label included (`n[-1]` or `n[S]` of `wire [3:-4] n`). An index
//! that names no bit (x, or a label the range lacks: `bus[4]` or
//! `bus[3'sb111]` of a 4-bit `bus`) reads x on an input, and an output so
//! selected drives nothing. The UDP values are those of Icarus Verilog 13.0,
//! which rejects an output that names no bit; the timing checks follow §31.3.

use xezim::simulate;

fn t_lines(src: &str) -> Vec<String> {
    let res = simulate(src, 1_000_000).expect("simulate failed");
    res.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T "))
        .collect()
}

#[test]
fn udp_terminals_in_parameterized_and_generated_scopes() {
    let got = t_lines(
        r#"
primitive inv(o, i); output o; input i; table 0 : 1; 1 : 0; endtable endprimitive
primitive buf2(o, a, b); output o; input a, b; table 0 0 : 0; 1 1 : 1; 0 1 : 0; 1 0 : 1; x ? : x; endtable endprimitive
primitive dff(q, c, d); output q; reg q; input c, d; table (01) 0 : ? : 0; (01) 1 : ? : 1; (?0) ? : ? : -; ? (??) : ? : -; endtable endprimitive
module sub #(parameter P = 1, parameter [63:0] W = 64'd2, parameter logic signed [3:0] S = -1) (input logic [3:0] bus, input logic [0:3] asc, input logic clk, output wire [7:0] o);
  localparam L = P + 1;
  inv a0(o[0], bus[P]); inv a1(o[1], asc[P]); inv a2(o[2], bus[L]); inv a3(o[3], bus[W - P]);
  inv a4(o[64'd4], bus[S + 4'sd3]); dff a5(o[5], clk, bus[P + 64'd0]);
  inv #3 a6(o[6], asc[L]); inv a7(o[7], bus[3 - P]);
endmodule
module top; logic [3:0] bus = 0; logic [0:3] asc = 0; logic [7:4] off = 0; logic clk = 0; parameter P = 2;
  wire [7:0] o1, o2; wire [15:0] x; wire [3:0] g; wire [3:0] e = 4'bzzzz;
  sub #(.P(1)) c1(bus, asc, clk, o1);
  sub #(.P(2), .W(64'd3), .S(-4'sd2)) c2(bus, asc, clk, o2);
  for (genvar k = 0; k < 4; k++) begin : gl inv u(g[k], bus[3 - k]); end
  // a select that names no bit reads x
  buf2 n0(x[0], bus[4], 1'b0); buf2 n1(x[1], bus[3'sb111], 1'b1); buf2 n2(x[2], bus[33'h1_0000_0002], 1'b0);
  buf2 n3(x[3], bus[64'sd5], 1'b1); buf2 n4(x[4], bus[P - 3], 1'b0); buf2 n5(x[5], bus[1'bx], 1'b1);
  buf2 n6(x[6], off[3], 1'b0); buf2 n7(x[7], asc[64'sd4], 1'b1); buf2 n8(x[8], off[64'd8], 1'b0);
  // and in range
  buf2 n9(x[9], bus[2'sb01], 1'b0); buf2 n10(x[10], off[64'd7], 1'b0); buf2 n11(x[11], asc[33'd3], 1'b0);
  buf2 n12(x[12], bus[64'hffff_ffff_ffff_fffd + 64'd4], 1'b0); buf2 n13(x[13], bus[40'd3 - 40'd2], 1'b0);
  inv w1(e[64'd1], bus[1]); inv w2(e[33'd2], bus[2]);
  initial begin
    for (int k = 0; k < 8; k++) begin
      bus = k * 7 + 1; asc = k * 5 + 2; off = k * 3 + 1; #1 clk = 1; #1 clk = 0; #4;
      $display("T %0d %b %b %b %b %b", k, o1, o2, g, x[13:0], e);
    end
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "T 0 10011111 11011101 0111 00000xxxxxxxxx z11z",
            "T 1 10011101 10011001 1110 00100xxxxxxxxx z11z",
            "T 2 01100000 01100010 0000 11001xxxxxxxxx z00z",
            "T 3 01100010 00100110 1001 11111xxxxxxxxx z00z",
            "T 4 00001001 11111000 0100 00010xxxxxxxxx z01z",
            "T 5 00001011 10111100 1101 00100xxxxxxxxx z01z",
            "T 6 11110110 01000011 0010 11001xxxxxxxxx z10z",
            "T 7 11110100 00000111 1011 11101xxxxxxxxx z10z",
        ]
    );
}

#[test]
fn udp_terminals_that_name_no_bit() {
    let got = t_lines(
        r#"
primitive inv(o, i); output o; input i; table 0 : 1; 1 : 0; endtable endprimitive
primitive buf2(o, a, b); output o; input a, b; table 0 0 : 0; 1 1 : 1; 0 1 : 0; 1 0 : 1; x ? : x; endtable endprimitive
module top; logic [3:0] bus = 0; wire [3:0] e; wire [1:0] x; parameter P = 4;
  assign e = 4'bzzzz;
  inv w0(e[4], bus[0]); inv w1(e[33'h1_0000_0002], bus[1]); inv w2(e[3'sb111], bus[2]); inv w3(e[P - 1], bus[3]);
  buf2 n0(x[0], bus[72'h1_0000_0000_0000_0001], 1'b0); buf2 n1(x[1], bus[P], 1'b1);
  initial begin bus = 4'b0110; #1 $display("T %b %b", e, x); bus = 4'b1001; #1 $display("T %b %b", e, x); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["T 1zzz xx", "T 0zzz xx"]);
}

/// `n[-1]` and `n[S]`, `S = -1`, of `wire [3:-4] n`, `m[-4]` of `[-1:-4] m`,
/// and `n[g - 4]` in a generate loop name a bit; `v[4]` and `v[P + 9]` don't.
#[test]
fn udp_terminals_indexed_by_negative_labels() {
    let got = t_lines(
        r#"
primitive buf_u(output o, input a); table 0 : 0; 1 : 1; endtable endprimitive
primitive and_u(output o, input a, input b); table 0 ? : 0; ? 0 : 0; 1 1 : 1; endtable endprimitive
module sub #(parameter int P = 2, parameter logic signed [2:0] S = -1)(input wire [3:0] v, input wire [3:-4] n, input wire [-1:-4] m, input wire [0:7] a, output wire [16:0] o); localparam L = P + 1; localparam C = 2;
  buf_u u0(o[0], v[P]); buf_u u1(o[1], n[-1]); buf_u u2(o[2], n[S]); buf_u u3(o[3], m[-4]); buf_u u4(o[4], a[L]); buf_u u5(o[5], v[C]); buf_u u6(o[6], v[1]); buf_u u7(o[7], n[P - 4]);
  and_u u8(o[24 - P * 8], v[3], n[3]); buf_u u9(o[9], v[4]); buf_u ua(o[10], v[P + 9]); buf_u ub(o[11], a['h7]); buf_u uc(o[12], v[L]); buf_u ud(o[13], n[-32'sd2]); buf_u ue(o[14], v[2]); buf_u uf(o[15], v[~32'hfffffffe]);
endmodule
module top; logic [3:0] v; logic [3:-4] n; logic [-1:-4] m; logic [0:7] a; wire [16:0] o, p; wire [15:0] q; genvar g; sub s(v, n, m, a, o); sub #(1, -2) t(v, n, m, a, p); for (g = 0; g < 4; g++) begin : gb buf_u u(q[g * 2], v[3 - g]); buf_u w(q[g * 2 + 1], n[g - 4]); buf_u x(q[8 + g], n[-g]); end
  initial begin for (int i = 0; i < 8; i++) begin v = i * 7; n = i * 37; m = i * 5; a = i * 29; #1 $display("T %0d %b %b %b", i, o, p, q[11:0]); end $finish; end endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "T 0 z00000xx000000000 000000xxz00000000 000000000000",
            "T 1 z11101xx011111001 011111xxz01101101 010001110110",
            "T 2 z11010xx001110111 011010xxz11110011 101010011101",
            "T 3 z01101xx010111111 001111xxz10101110 111011101110",
            "T 4 z01110xx110110001 101110xxz00110100 010100100101",
            "T 5 z10001xx001011110 010001xxz01001011 001111010010",
            "T 6 z10110xx111000110 110100xxz11010111 111110111001",
            "T 7 z00001xx000001000 000001xxz10001000 100001001010",
        ]
    );
}

#[test]
fn timing_check_terminals_indexed_by_literals_and_parameters() {
    let src = r#"
`timescale 1ns/1ps
module chk #(parameter P = 1) (input wire ck, input wire [3:0] d);
  reg n1 = 0, n2 = 0, n3 = 0, n4 = 0, n5 = 0; int c1 = 0, c2 = 0, c3 = 0, c4 = 0, c5 = 0;
  specify
    $setup(d[64'd1], posedge ck, 2, n1);
    $hold(posedge ck, d[P], 2, n2);
    $width(posedge d[P + 64'd1], 3, 0, n3);
    $setup(d[33'h1_0000_0002], posedge ck, 2, n4);
    $setup(d[3'sb111], posedge ck, 2, n5);
  endspecify
  always @(n1) c1++; always @(n2) c2++; always @(n3) c3++; always @(n4) c4++; always @(n5) c5++;
endmodule
module top;
  reg ck = 0; reg [3:0] d = 0;
  chk #(.P(1)) u1(ck, d);
  chk #(.P(0)) u0(ck, d);
  initial begin
    #9 d = 4'b1111; #1 ck = 1; #1 d = 4'b1101; #4 ck = 0; #10 d = 4'b0000;
    $display("T violating u1 %0d %0d %0d %0d %0d u0 %0d %0d %0d %0d %0d", u1.c1, u1.c2, u1.c3, u1.c4, u1.c5, u0.c1, u0.c2, u0.c3, u0.c4, u0.c5);
    #5 d = 4'b1111; #10 ck = 1; #10 d = 4'b0000; #5 ck = 0; #5;
    $display("T clean u1 %0d %0d %0d %0d %0d u0 %0d %0d %0d %0d %0d", u1.c1, u1.c2, u1.c3, u1.c4, u1.c5, u0.c1, u0.c2, u0.c3, u0.c4, u0.c5);
    $finish;
  end
endmodule
"#;
    let res = simulate(src, 1_000_000).expect("simulate failed");
    let lines: Vec<String> = res
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect();
    let t: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| l.starts_with("T "))
        .collect();
    assert_eq!(
        t,
        [
            "T violating u1 1 1 0 0 0 u0 1 0 1 0 0",
            "T clean u1 1 1 0 0 0 u0 1 0 1 0 0",
        ]
    );
    let errors: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| l.starts_with("** Error:"))
        .map(|l| l.split(" violation in ").next().unwrap())
        .collect();
    assert_eq!(
        errors,
        [
            "** Error: $setup( d[64'd1]:9 ns, posedge ck:10 ns, 2 ns )",
            "** Error: $setup( d[64'd1]:9 ns, posedge ck:10 ns, 2 ns )",
            "** Error: $hold( posedge ck:10 ns, d[P]:11 ns, 2 ns )",
            "** Error: $width( posedge d[P + 64'd1]:9 ns, negedge d[P + 64'd1]:11 ns, 3 ns )",
        ]
    );
}

/// A timing check on a negative label is built (`d[S]`, `S = -1`, and
/// `d[P - 6]` of `wire [3:-4] d`); one on a label the range lacks
/// (`d[S - 4]`) is not.
#[test]
fn timing_check_terminals_indexed_by_negative_labels() {
    let res = simulate(
        r#"
`timescale 1ns/1ps
module chk #(parameter P = 2, parameter logic signed [2:0] S = -1) (input wire ck, input wire [3:-4] d);
  reg n1 = 0, n2 = 0, n3 = 0; int c1 = 0, c2 = 0, c3 = 0;
  specify
    $setup(d[S], posedge ck, 2, n1);
    $hold(posedge ck, d[P - 6], 2, n2);
    $setup(d[S - 4], posedge ck, 2, n3);
  endspecify
  always @(n1) c1++; always @(n2) c2++; always @(n3) c3++;
endmodule
module top; reg ck = 0; reg [3:-4] d = 0;
  chk #(2, -1) u1(ck, d);
  chk #(3, -2) u2(ck, d);
  initial begin
    #9 d = 8'b1111_1100; #1 ck = 1; #1 d = 8'b1111_1111; #4 ck = 0; #10;
    $display("T violating %0d %0d %0d %0d %0d %0d", u1.c1, u1.c2, u1.c3, u2.c1, u2.c2, u2.c3);
    #5 d = 8'b0000_0000; #10 ck = 1; #10 d = 8'b1111_1111; #5 ck = 0; #5;
    $display("T clean %0d %0d %0d %0d %0d %0d", u1.c1, u1.c2, u1.c3, u2.c1, u2.c2, u2.c3);
    $finish;
  end
endmodule
"#,
        1_000_000,
    )
    .expect("simulate failed");
    let lines: Vec<String> = res
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect();
    let t: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| l.starts_with("T "))
        .collect();
    assert_eq!(
        t,
        ["T violating 1 1 0 1 1 0", "T clean 1 1 0 1 1 0"]
    );
    let errors: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| l.starts_with("** Error:"))
        .map(|l| l.split(" violation in ").next().unwrap())
        .collect();
    assert_eq!(
        errors,
        [
            "** Error: $setup( d[S]:9 ns, posedge ck:10 ns, 2 ns )",
            "** Error: $setup( d[S]:9 ns, posedge ck:10 ns, 2 ns )",
            "** Error: $hold( posedge ck:10 ns, d[P - 6]:11 ns, 2 ns )",
            "** Error: $hold( posedge ck:10 ns, d[P - 6]:11 ns, 2 ns )",
        ]
    );
}

/// §23.6: a terminal that selects a bit of another instance's net by a
/// hierarchical name takes that net's range, not the range of a variable of
/// the same name in the top module.
#[test]
fn hierarchical_udp_terminals_beside_a_same_named_variable() {
    let got = t_lines(
        r#"
primitive buf_u(output o, input a); table 0 : 0; 1 : 1; endtable endprimitive
module s1(input [3:0] p); wire [3:0] bus; assign bus = p; endmodule
module s2(input [3:0] p); wire [3:0] off; assign off = p; endmodule
module s3(input [3:0] p); wire [3:0] asc; assign asc = p; endmodule
module top;
  logic [3:0][7:0] bus = 0; logic [7:4] off = 0; logic [0:3] asc = 0; logic [3:0] v = 4'b0010; wire [2:0] o;
  s1 a(v); s2 b(v); s3 c(v);
  buf_u u1(o[0], a.bus[1]), u2(o[1], b.off[1]), u3(o[2], c.asc[1]);
  initial begin #1 $display("T %b", o); v = 4'b1101; #1 $display("T %b", o); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["T 111", "T 000"]);
}
