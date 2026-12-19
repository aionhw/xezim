//! IEEE 1800-2023 §11.4.3 / §11.4.6 / §11.8: logical/implicit equality and
//! power operators used in a *packed range bound* (`type [(expr):0]`) fold as
//! constants in the i64 const evaluator.
//!
//! Previously `const_eval_i64_with_params_env` had no arms for `->`
//! (`LogImplies`), `<->` (`LogEquiv`), `==?`/`!=?` (`WildcardEq`/`WildcardNeq`)
//! or a negative exponent in `**`, so every such bound fell through to `None`
//! and the dimension was sized as if the bound were 0 (issue #2026 #10).
//! - `->` is `!a || b`, `<->` is `(a != 0) == (b != 0)`.
//! - `==?`/`!=?` are wildcard; the right operand's x/z are don't-cares, and a
//!   left x at a non-masked position makes the result x (an x result is not a
//!   static bound).
//! - `a ** -n` is 1 divided by `a ** n`, truncated toward zero (`1 ** -3` = 1,
//!   `2 ** -3` = 0).
//!
//! All expected `$bits` values are verified byte-for-byte against the
//! reference simulator.

use crate::harness::{Order, check};

#[test]
fn c11_4_implies_equiv_bounds() {
    check(
        "const_bound_implies_equiv",
        r#"
module top;
    // -> : !0 || 0 = 1 -> 2 bits.  <-> : (1==1) = 1 -> 2 bits.
    logic [(1'b0 -> 1'b0):0] wa;
    logic [(1'b1 <-> 1'b1):0] wd;
    logic [(1'b1 <-> 1'b0):0] wf;   // 0 -> 1 bit
    logic [(1'b1 -> 1'b0):0] wg;    // !1 || 0 = 0 -> 1 bit
    initial $display("T|wa=%0d wd=%0d wf=%0d wg=%0d",
        $bits(wa), $bits(wd), $bits(wf), $bits(wg));
endmodule
"#,
        "top",
        Order::Exact,
        &["T|wa=2 wd=2 wf=1 wg=1"],
        &[],
    );
}

#[test]
fn c11_4_wildcard_eq_bounds() {
    check(
        "const_bound_wildcard_eq",
        r#"
module top;
    // ==? treats right-side x as don't-care -> 1 -> 2 bits.
    logic [(4'b1010 ==? 4'b10xx):0] wb;
    // !=? of an exact match -> 0 -> 1 bit.
    logic [(4'b1010 !=? 4'b1010):0] we;
    // clean wildcard match -> 1 -> 2 bits.
    logic [(4'b1010 ==? 4'b1010):0] wc;
    initial $display("T|wb=%0d we=%0d wc=%0d",
        $bits(wb), $bits(we), $bits(wc));
endmodule
"#,
        "top",
        Order::Exact,
        &["T|wb=2 we=1 wc=2"],
        &[],
    );
}

#[test]
fn c11_4_power_negative_exp_bounds() {
    check(
        "const_bound_power_negative",
        r#"
module top;
    logic [(1 ** (-3)):0] wa;   // 1 ** -3 = 1 -> 2 bits
    logic [(2 ** 3):0] wb;      // 2 ** 3  = 8 -> 9 bits
    logic [(2 ** (-3)):0] wc;   // 2 ** -3 = 0 -> 1 bit
    logic [(0 ** 0):0] wd;      // 0 ** 0  = 1 -> 2 bits
    initial $display("T|wa=%0d wb=%0d wc=%0d wd=%0d",
        $bits(wa), $bits(wb), $bits(wc), $bits(wd));
endmodule
"#,
        "top",
        Order::Exact,
        &["T|wa=2 wb=9 wc=1 wd=2"],
        &[],
    );
}