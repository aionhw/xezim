//! IEEE 1800-2023 §11.5.1: bit- and part-selects evaluated in a *constant*
//! context with an index/range outside the vector bounds.
//!
//! A 4-state base reads X in every out-of-range position (an out-of-range
//! single-bit select is X, a partially-overrun range keeps its in-range low
//! bits and reads X in the overrun positions). A 2-state base instead reads 0
//! in its out-of-range positions. Previously constant bit-selects overran to
//! `Value::zero(1)` (so a 4-state `P[9]` folded 0 instead of X) — the
//! out-of-range positions of a range-select had been fixed but the single-bit
//! Index path had not (issue #2028 #2).
//!
//! All expected values are verified byte-for-byte against the reference
//! simulator.

use crate::harness::{Order, check};

#[test]
fn c11_5_const_oob_bit_select() {
    check(
        "const_oob_bit_select",
        r#"
module top;
    // 4-state base, out-of-range single-bit select reads x.
    localparam logic [3:0] P = 4'b1010;
    localparam logic P9 = P[9];
    // in-range bit selects as usual.
    localparam logic P2 = P[2];
    // 2-state base, out-of-range select reads 0 (not x).
    localparam bit [3:0] B = 4'b1010;
    localparam bit B5 = B[5];
    initial $display("T|P9=%b P2=%b B5=%b", P9, P2, B5);
endmodule
"#,
        "top",
        Order::Exact,
        &["T|P9=x P2=0 B5=0"],
        &[],
    );
}

#[test]
fn c11_5_const_oob_range_select() {
    check(
        "const_oob_range_select",
        r#"
module top;
    // Partially-overrun range on a 4-state base: keep in-range low bits and
    // read x in the overrun positions.
    localparam logic [3:0] P = 4'b1010;
    localparam logic [3:0] R = P[5:2];
    // element of a packed array parameter, in range.
    localparam logic [3:0][3:0] QA = 16'hFEDC;
    localparam logic [3:0] QA1 = QA[1];
    initial $display("T|R=%b QA1=%b", R, QA1);
endmodule
"#,
        "top",
        Order::Exact,
        &["T|R=xx10 QA1=1101"],
        &[],
    );
}