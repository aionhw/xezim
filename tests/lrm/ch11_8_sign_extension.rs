//! IEEE 1800-2023 §11.8: signed X/Z sign-extension and signedness
//! preservation across width conversion, arithmetic, and constant size casts.
//!
//! §11.8.2 / §11.8.4: when a signed operand is extended to a wider context,
//! its MOST SIGNIFICANT BIT is replicated; when that MSB is X or Z the
//! extension fills with the same X/Z rather than a known zero. §11.8.1 keeps
//! the both-signed flag on the arithmetic X result, and §6.24.1/§11.7 keeps
//! the operand's signedness on a constant-sized cast `N'(v)` (issue #2028 #11).

use crate::harness::{Order, check};

#[test]
fn c11_8_signed_x_extends_x_not_zero() {
    check(
        "signed_x_sign_extension",
        r#"
module top;
    logic signed [3:0] a = 4'sbx001;
    logic signed [7:0] r1;
    logic signed [7:0] P;
    // A signed X MSB must X-extend in a widening context, not zero-extend.
    initial begin
        r1 = a | 8'sb0;
        $display("T|r1=%b", r1);
    end
    // §6.24.1 / §11.7: a constant-sized cast likewise X-extends.
    localparam signed [7:0] Q = 8'(4'sbx001);
    initial begin
        P = Q;
        $display("T|P=%b", P);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r1=xxxxx001", "T|P=xxxxx001"],
        &[],
    );
}

#[test]
fn c11_8_signed_z_arith_shift_and_widen() {
    check(
        "signed_z_sign_extension",
        r#"
module top;
    logic signed [3:0] b = 4'sbz001;
    logic signed [7:0] r2;
    initial begin
        // `>>` on a signed LHS fills with the Z sign bit; the 8-bit result
        // X/Z-extends to 0zzzzz00.
        r2 = b >> 1;
        $display("T|r2=%b", r2);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r2=0zzzzz00"],
        &[],
    );
}

#[test]
fn c11_8_signed_arith_x_keeps_signedness() {
    check(
        "signed_arith_x_keeps_signedness",
        r#"
module top;
    logic signed [3:0] s1 = 4'sb1000, s2 = 4'sbx000;
    logic signed [0:0] sh = 1'bx;
    logic signed [7:0] r3, r4;
    initial begin
        r3 = 4'(s1 + s2);       // X result keeps both-signed -> X-extends to 8 bits
        r4 = 4'(s1 << sh);      // X shift amount likewise
        $display("T|r3=%b r4=%b", r3, r4);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r3=xxxxxxxx r4=xxxxxxxx"],
        &[],
    );
}

#[test]
fn c11_7_const_sized_cast_keeps_signedness() {
    check(
        "const_sized_cast_keeps_signedness",
        r#"
module top;
    localparam int N = 8;
    localparam bit LT = (N'(-4'sd1) < 0);
    initial begin
        $display("T|LT=%b", LT);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|LT=1"],
        &[],
    );
}

#[test]
fn c11_8_unsigned_x_still_zero_extends() {
    check(
        "unsigned_x_zero_extends",
        r#"
module top;
    // Negative control: an UNSIGNED X MSB still zero-extends.
    logic [3:0] u = 4'bx001;
    logic [7:0] r;
    initial begin
        r = u | 8'b0;
        $display("T|r=%b", r);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r=0000x001"],
        &[],
    );
}

/// §11.4.13, §11.4.14, §11.8.1: a set membership is a 1-bit unsigned result
/// and a streaming concatenation is unsigned, so `+` or `-` over one and a
/// signed operand zero-extends that operand, in an `always_ff`, a continuous
/// assignment and a function a compiled statement inlines; a comparison
/// beside a signed operand is unsigned too.
#[test]
fn c11_8_inside_and_streaming_results_are_unsigned() {
    check(
        "inside_streaming_unsigned",
        r#"
module top;
  logic [3:0] n;
  logic signed [7:0] sb;
  logic signed [3:0] s4;
  logic clk = 0;
  logic [12:0] a0, a1, a3, c0, c1, f0, f1;
  logic a2, c2, f2;
  function automatic logic [12:0] g0(logic [3:0] x, logic signed [7:0] y);
    return (x inside {4'd3, 4'd7}) + y;
  endfunction
  function automatic logic [12:0] g1(logic [3:0] x);
    return (x inside {4'd3, 4'd5}) - 1'sb1;
  endfunction
  function automatic logic g2(logic [3:0] x, logic signed [3:0] y);
    return (x inside {4'd3}) > y;
  endfunction
  always_ff @(posedge clk) begin
    a0 <= (n inside {4'd3, 4'd7}) + sb;
    a1 <= (n inside {[4'd2:4'd5]}) - 1'sb1;
    a2 <= (n inside {4'd3}) < sb;
    a3 <= {<<{n}} - 1'sb1;
  end
  assign c0 = {<<{n}} + sb;
  assign c1 = (n inside {4'd3, 4'd7}) - sb;
  assign c2 = (n inside {4'd3}) > s4;
  always_comb begin
    f0 = g0(n, sb);
    f1 = g1(n);
    f2 = g2(n, s4);
  end
  initial begin
    n = 4'd3; sb = 8'h87; s4 = 4'h9;
    #1 clk = 1; #1 clk = 0;
    $display("T|0=%h %h %h %h / %h %h %h / %h %h %h", a0, a1, a2, a3, c0, c1, c2, f0, f1, f2);
    n = 4'd4; sb = 8'hf0; s4 = 4'h8;
    #1 clk = 1; #1 clk = 0;
    $display("T|1=%h %h %h %h / %h %h %h / %h %h %h", a0, a1, a2, a3, c0, c1, c2, f0, f1, f2);
    n = 4'd7; sb = 8'h05; s4 = 4'h1;
    #1 clk = 1; #1 clk = 0;
    $display("T|2=%h %h %h %h / %h %h %h / %h %h %h", a0, a1, a2, a3, c0, c1, c2, f0, f1, f2);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|0=0088 0000 1 000b / 0093 1f7a 0 / 0088 0000 0",
            "T|1=00f0 0000 1 0001 / 00f2 1f10 0 / 00f0 1fff 0",
            "T|2=0006 1fff 1 000d / 0013 1ffc 0 / 0006 1fff 0",
        ],
        &[],
    );
}
