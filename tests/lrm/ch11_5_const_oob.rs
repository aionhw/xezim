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

// §11.5.1: a *dynamic* (runtime, bytecode-compiled) indexed part-select write
// `a[base +: w]`/`a[base -: w]` on a wide vector with a negative low bound
// must rebase the label into physical bits before clipping both ends. The
// older `emit_rebased_index` mixed the narrowly-read unsigned base index with
// a 32-bit low-bound constant, so a negative base struck bits far out of the
// vector (e.g. `s[base+:9]` at base=-10 on `[81:-15]` wrote bits 517..525
// instead of 5..13) and, worse, clobbered the seed for fully-OOB negatives.
// All expected values are verified byte-for-byte against the reference
// simulator.
#[test]
fn c11_5_dyn_indexed_part_select_negative_low_bound() {
    check(
        "dyn_indexed_partsect_neg_low",
        r#"
module top;
  logic [96:0] seed = 97'h1_1234_5678_9abc_def0_1020_3040;
  logic [8:0] bits_to_write = 9'h169;
  logic signed [8:0] base;
  logic [81:-15] down_plus, down_minus;
  logic [-15:81] up_plus, up_minus;

  always_comb begin
    down_plus = seed;  down_minus = seed;
    up_plus = seed;    up_minus = seed;
    down_plus[base+:9] = bits_to_write;
    down_minus[base-:9] = bits_to_write;
    up_plus[base+:9] = bits_to_write;
    up_minus[base-:9] = bits_to_write;
  end

  task automatic sample(input int coordinate);
    base = 9'(coordinate);
    #1;
    $display("T|%0d %h/%h %h/%h",
             coordinate, down_plus, down_minus, up_plus, up_minus);
  endtask

  initial begin
    sample(-33);
    sample(-23);
    sample(-15);
    sample(77);
    sample(98);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|-33 1123456789abcdef010203040/1123456789abcdef010203040 1123456789abcdef010203040/1123456789abcdef010203040",
            "T|-23 1123456789abcdef010203041/1123456789abcdef010203040 1123456789abcdef010203040/1123456789abcdef010203040",
            "T|-15 1123456789abcdef010203169/1123456789abcdef010203041 1693456789abcdef010203040/1123456789abcdef010203040",
            "T|77 0923456789abcdef010203040/1169456789abcdef010203040 1123456789abcdef010203056/1123456789abcdef010203690",
            "T|98 1123456789abcdef010203040/1123456789abcdef010203040 1123456789abcdef010203040/1123456789abcdef010203040",
        ],
        &[],
    );
}