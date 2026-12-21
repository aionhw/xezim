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