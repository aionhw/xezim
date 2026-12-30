//! IEEE 1800-2023 clause 11: operators and expressions.

use crate::harness::{Order, check, check_error, check_no_error, t_lines};

// §11.4.8 / §11.8.1: signed bitwise results keep `is_signed` (both operands
// signed) and sign-extend a narrower signed operand. Exercises the 4-state
// bytecode VM loop (always @(posedge clk)) where the old word_ops `vm_bit*`
// fast paths and `Value::bitwise_*` hardcoded an unsigned result, breaking
// downstream `>>>` (issue #2026 #8).
#[test]
fn c11_4_8_signed_bitwise_keeps_signedness() {
    check(
        "signed_bitwise_4state_vm",
        r#"
module top;
    logic clk = 0;
    logic signed [7:0]  a = -8'sd4, b = -8'sd4;
    logic signed [15:0] b16 = 16'shAAAA;
    logic signed [7:0]  r1, r2, r3, r4;
    logic signed [15:0] ra1, ra2, ra3;
    always @(posedge clk) begin
        r1  <= (a & b) >>> 1;   // 0xFC >>> 1 -> 0xFE (arithmetic)
        r2  <= (a ^ b) >>> 1;   // 0x00 >>> 1 -> 0x00
        r3  <= (a ~^ b) >>> 1;  // 0xFF >>> 1 -> 0xFF
        r4  <= (a | b) >>> 1;   // 0xFC >>> 1 -> 0xFE
        ra1 <= a & b16;         // sign-extend a: 0xFFFC & 0xAAAA = 0xAAA8
        ra2 <= a | b16;         // 0xFFFC | 0xAAAA = 0xFFFE
        ra3 <= a ^ b16;         // 0xFFFC ^ 0xAAAA = 0x5556
    end
    initial begin
        #5 clk = 1; #5; clk = 0; #5;
        $display("T|%h %h %h %h", r1, r2, r3, r4);
        $display("T|%h %h %h", ra1, ra2, ra3);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|fe 00 ff fe", "T|aaa8 fffe 5556"],
        &[],
    );
}

// §11.5.1: an out-of-range bit-select of a 2-state vector reads 0 (not x,
// which is the 4-state behaviour). The declared type — not the runtime
// storage — is the discriminator: an all-defined `bit` is byte-identical to
// an all-defined `logic`. Exercises the AST interpreter path that $display
// uses (issue #2028 #1).
#[test]
fn c11_5_1_two_state_oob_bit_select_is_zero() {
    check(
        "two_state_oob_bit_select",
        r#"
module top;
    bit [7:0] b = 8'hA5;   // 2-state: OOB reads 0
    logic [7:0] l;         // 4-state: OOB reads x
    int idx = 10, xidx = -1;
    initial begin
        $display("T|%b %b", b[idx], b[xidx]);   // 0 0
        $display("T|%b %b", l[15], l[8]);       // x x
        $display("T|%b %b %b %b", b[1'bx], b[-1], b[0], l[0]); // 0 0 1 x
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|0 0", "T|x x", "T|0 0 1 x"],
        &[],
    );
}

// §11.6.1, §11.8.1: a select context does not make relational operands unsigned.
#[test]
fn signed_relational_operands_in_selects() {
    check(
        "signed_relational_operands_in_selects",
        r#"
module top;
    parameter N = 16;
    logic [7:0] x = 8'h80;
    wire a = x[(-4 < 0) ? 7 : 0];
    wire b = x[(0 > -4) ? 7 : 0];
    wire c = x[(-4 < 32'd0) ? 7 : 0];
    wire d = x[(8'sd127 + 8'sd1 < 16'sd0) ? 7 : 0];
    wire [7:0] w = {1'b1, x[7 -: ((N - 20 < 0) ? 3 : 5)]};
    initial #1 $display("T|%b%b%b%b %h", a, b, c, d, w);
endmodule
"#,
        "top",
        Order::Exact,
        &["T|1100 0c"],
        &[],
    );
}

// §11.4.9: a constant reduction used as a select index, a part-select width
// or a replication count folds to its one-bit result, not to its operand, in
// a continuous assignment and in `always_comb` (`data[|4'b0010]` is
// `data[1]`). Expected values match Verilator 5.046.
#[test]
fn c11_4_9_const_reduction_in_selects() {
    check(
        "const_reduction_in_selects",
        r#"
module top;
    logic [7:0] data = 8'b0000_0011;
    wire       w1 = data[|4'b0010];
    wire       w2 = data[&4'b1111];
    wire       w3 = data[^4'b0111];
    wire       w4 = data[~|4'b0010];
    wire       w5 = data[~&4'b1110];
    wire       w6 = data[~^4'b0110];
    wire [1:0] p  = data[0 +: |4'b0010];
    wire [1:0] r  = {|4'b0010{1'b1}};
    logic      c;
    always_comb c = data[|4'b0010];
    initial #1 $display("T|%b%b%b%b%b%b %b %b %b", w1, w2, w3, w4, w5, w6, p, r, c);
endmodule
"#,
        "top",
        Order::Exact,
        &["T|111111 01 01 1"],
        &[],
    );
}

// §11.5.1: a const parameter part-select that runs past the declared high
// bound keeps its in-range low bits and reads x in the overrun bits — it must
// not zero the whole result. A `bit` (2-state) base/target coerces those x to
// 0 (issue #2028 #2).
#[test]
fn c11_5_1_const_param_partial_oob_part_select() {
    check(
        "const_param_partial_oob_part_select",
        r#"
module top;
    localparam logic [7:0] V  = 8'hA5;   // 1010_0101
    localparam logic [15:0] LV = 16'hA5F0;
    localparam bit [7:0]    BV = 8'hA5;
    localparam logic [3:0]  P1 = V[8:6];   // {x,1,0}   -> 0x10
    localparam logic [3:0]  P2 = V[9:7];   // {x,x,1}   -> 0xx1
    localparam logic [3:0]  P3 = V[6:4];   // 001       -> 0010
    localparam logic [15:0] P4 = LV[20:17];// {x,x,x,x} -> all x (16-bit)
    localparam bit [3:0]    P5 = BV[8:6];  // {0,1,0}   -> 0010
    localparam bit [3:0]    P6 = BV[9:7];  // {0,0,1}   -> 0001
    initial begin
        $display("T|%b %b %b", P1, P2, P3);
        $display("T|%b %b %b", P4, P5, P6);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|0x10 0xx1 0010", "T|000000000000xxxx 0010 0001"],
        &[],
    );
}

// §11.5.1 / issue #2028 #3: an indexed-down part-select `x[idx -: W]` whose
// unsigned `idx` is smaller than `W-1` underflows the low bound `idx-(W-1)`
// below 0. The bytecode `Sub` (32-bit, unsigned) previously wrapped that to
// 4294967294, so the runtime dropped the whole write instead of keeping only
// the in-range low bits. Both the blocking and NBA paths must mark the bound
// signed so `to_index` recovers the negative lsb (issue #2028 #3).
#[test]
fn c11_5_1_indexed_down_part_select_underflow() {
    check(
        "indexed_down_part_select_underflow",
        r#"
module top;
    logic clk = 0;
    logic [7:0] xn, xb;   // NBA and blocking targets
    logic [3:0] idx;
    always @(posedge clk) begin
        xb[idx -: 4] = 4'b1001;    // blocking
        xn[idx -: 4] <= 4'b1001;   // NBA
    end
    initial begin
        // in range: low bound = idx-3 = 4 -> bits [7:4]
        idx = 4'd7; xb = 8'h00; xn = 8'h00; #5 clk = 1; #5; clk = 0; #5;
        $display("T|%h %h", xb, xn);   // 90 90
        // underflow: low bound = 2-3 = -1 -> bits [0:2] written (value's bit
        // 0 drops below bit 0), so only bits [2:1:0]=100 remain -> 0x04
        idx = 4'd2; xb = 8'h00; xn = 8'h00; #5 clk = 1; #5; clk = 0; #5;
        $display("T|%h %h", xb, xn);   // 04 04
        // deeper underflow: low bound = 0-3 = -3 -> only bit [0] written
        idx = 4'd0; xb = 8'h00; xn = 8'h00; #5 clk = 1; #5; clk = 0; #5;
        $display("T|%h %h", xb, xn);   // 01 01  (4'b1001 low 1 bit = 1)
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|90 90", "T|04 04", "T|01 01"],
        &[],
    );
}

// §7.4.6 / issue #2028 #4: a slice of an unpacked array that is COMPLETELY
// out of bounds (`a[100 +: 2]` on `a[0:3]`) still names a value array whose
// elements read as the default (x for a 4-state type, 0 for a 2-state one);
// the assignment must proceed and fill defaults rather than being skipped and
// leaving the destination stale.
#[test]
fn c11_5_1_fully_oob_unpacked_slice_reads_defaults() {
    check(
        "fully_oob_unpacked_slice_reads_defaults",
        r#"
module top;
    int a[0:3] = '{1, 2, 3, 4};
    int dst[0:1] = '{99, 99}, dst2[0:1] = '{99, 99};
    bit f[0:3] = '{1, 0, 1, 0};        // 2-state: OOB reads 0
    bit fb[0:1] = '{1, 1};
    int oob_p = 10, oob_n = -5;
    logic [15:0] p;
    initial begin
        dst  = a[oob_p +: 2];   // fully OOB (high): defaults
        dst2 = a[oob_n +: 2];   // fully OOB (negative base): defaults
        fb   = f[oob_p +: 2];   // 2-state OOB: reads 0,0
        p = {dst[0], dst[1], dst2[0], dst2[1], fb[0], fb[1]};
        $display("T|%h", p);   // all defaults packed to 0
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|0000"],
        &[],
    );
}

// §9.2.2.2 / issue #2028 #6: an `always_comb` that reads one region of an
// unpacked array and writes another (disjoint) region must re-fire when the
// READ region changes. The inferred sensitivity previously collapsed every
// slice to the whole-array name, so the block treated its own (partial) write
// as covering the read it performs elsewhere and dropped the dependency — the
// output froze on whatever the settle sampled.
#[test]
fn c11_5_1_always_comb_disjoint_unpacked_slice_sensitivity() {
    check(
        "always_comb_disjoint_unpacked_slice_sensitivity",
        r#"
module top;
    logic [7:0] arr [0:3];
    logic [7:0] src [0:3];
    logic [7:0] d[0:3];
    logic [7:0] e[0:5];
    always_comb arr[0:1] = arr[2:3];      // `:` slice
    always_comb d[0 +: 2] = src[2 +: 2];   // `+:` slice
    always_comb e[0 -: 3] = e[3 -: 3];     // `-:` self-fed slice
    initial begin
        arr[2]=8'h11; arr[3]=8'h22; #1;
        arr[2]=8'hAA; arr[3]=8'hBB; #1;
        src[2]=8'h01; src[3]=8'h02; #1;
        src[2]=8'hCC; src[3]=8'hDD; #1;
        e[3]=8'h01; e[4]=8'h02; e[5]=8'h03; #1;
        e[3]=8'hCC; e[4]=8'hDD; e[5]=8'hEE; #1;
        $display("T|%h %h %h %h %h", arr[0], arr[1], d[0], d[1], e[0]);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|aa bb cc dd cc"],
        &[],
    );
}

// §11.6.1 / issue #2028 #7: the `**` (power) result is sized from the LEFT
// operand only — the exponent is self-determined and must not widen the
// result. Previously both the AST and bytecode sized `a ** e` by the MAX of
// the two operand widths, so with a 4-bit base and a 16-bit exponent the
// power computed at 16 bits (2**4 = 16) instead of the 4-bit base (2**4
// overflows to 0). `eq_c` stayed 0 and `sum` read 17; the reference sizes
// the power at the base width → `eq_c=1`, `sum=1`.
#[test]
fn c11_4_3_power_result_width_is_left_operand() {
    check(
        "power_result_width_is_left_operand",
        r#"
module top;
    logic [3:0] a = 4'd2;
    logic [15:0] e = 16'd4;
    logic signed [7:0] s = -8'sd2;
    logic [3:0] e3 = 4'd3;
    logic eq_c, lt_c;
    assign eq_c = ((a ** e) == 4'd0);
    assign lt_c = ((s ** e3) < 0);
    initial begin
        #1;
        $display("T|eq_c=%b lt_c=%b sum=%0d", eq_c, lt_c, (a ** e) + 4'd1);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|eq_c=1 lt_c=1 sum=1"],
        &[],
    );
}

// §11.4.11 + §20.6.2 / issue #2028 #8: a conditional's CHOSEN arm is computed
// at the ternary's result width (the max of the two arm widths), and `$bits`
// of a conditional reports that static max-arm width — NOT the folded taken
// arm's width. With signed 4-bit `a + b` and 8-bit `d`, the reference computes
// the ternary at 8 bits (10, not the 4-bit wrap −6) and sizes `$bits(c ?
// 4'hF : (d + 8'd0))` at 8.
#[test]
fn c11_4_11_conditional_max_width_signed_arms() {
    check(
        "conditional_max_width_signed_arms",
        r#"
module top;
    logic signed [3:0] a = 4'sd5, b = 4'sd5;
    logic signed [7:0] d = 8'sd0;
    logic c = 1'b1;
    logic [15:0] r;
    assign r = {8'hAA, (c ? 4'hF : 8'h00)};
    initial begin
        #1;
        $display("T|signed_tern=%0d r=%h w=%0d", c ? (a + b) : d, r, $bits(c ? 4'hF : (d + 8'd0)));
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|signed_tern=10 r=aa0f w=8"],
        &[],
    );
}

// §11.6.1 / issue #2028 #9: arithmetic operands are context-resized only to
// WIDEN — an operand already as wide as the target context must keep its full
// width or its high unknowns are truncated before the operation. With 8-bit
// `a`, `b` (b's bit 7 X) and a 4-bit target, `r1 <= a + b` and `r2 <= -b`
// must compute at 8 bits and propagate the X/carry: the reference gives
// `xxxx xxxx`, where the buggy bytecode computed both operands at 4 bits and
// lost the X (`0010 1111`).
#[test]
fn c11_4_3_bytecode_arith_propagates_wide_unknowns() {
    check(
        "bytecode_arith_propagates_wide_unknowns",
        r#"
module top;
    logic clk = 0;
    logic [7:0] a = 8'b1000_0001, b = 8'bx000_0001;
    logic [3:0] r1, r2;
    always @(posedge clk) begin
        r1 <= a + b;
        r2 <= -b;
    end
    initial begin
        #5 clk = 1; #5;
        $display("T|r1=%b r2=%b", r1, r2);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r1=xxxx r2=xxxx"],
        &[],
    );
}

// §10.4.1 / issue #2026 #4: an assignment expression's value is the value
// ASSIGNED to the LHS — after the assignment's own coercions. `(u = -1)` on
// an unsigned 8-bit `u` is unsigned 0xff (so `(u = -1) < 0` is 0), `(b =
// 8'h5x)` on a 2-state `bit` is 0x50 (X dropped), and `(i = 2.7)` on an
// `int` is the rounded 3, not the real 2.7.
#[test]
fn c10_4_1_assign_expr_value_is_assigned_lhs() {
    check(
        "assign_expr_value_is_assigned_lhs",
        r#"
module top;
  logic [7:0] u;
  bit [7:0] b;
  int i;
  real r;
  logic s1;
  logic [7:0] s2;
  real s3, s4;
  initial begin
    s1 = ((u = -1) < 0);
    s2 = (b = 8'h5x);
    s3 = (i = 2.7);
    s4 = ((r = 5) / 2);
    $display("T|s1=%b s2=%h s3=%0.1f s4=%0.1f", s1, s2, s3, s4);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|s1=0 s2=50 s3=3.0 s4=2.5"],
        &[],
    );
}

// §11.4.11 / issue #2026 #9: an X/z conditional must (a) equalize BOTH
// branches to the wider width before the per-bit merge, or a narrow signed arm
// keeps leading unknowns — `1'bx ? n4 : n8` with a 4-bit n4 and 8-bit n8 must
// sign-extend n4 to 0xff (not xxxx1111) — and (b) resolve a STRING conditional
// to the default empty string, both at run time and in a string localparam's
// elaboration (`1'bx ? "a" : "b"` is "").
#[test]
fn c11_4_11_x_condition_merge_widen_and_string_default() {
    check(
        "x_condition_merge_widen_and_string_default",
        r#"
module top;
  string s1 = "abc", s2 = "abd", sr;
  logic signed [3:0] n4 = -4'sd1;
  logic signed [7:0] n8 = -8'sd1;
  logic signed [7:0] sm;
  localparam string PS = 1'bx ? "a" : "b";
  initial begin
    sr = 1'bx ? s1 : s2;
    sm = (1'bx ? n4 : n8);
    $display("T|sr=[%s] sm=%b PS=[%s]", sr, sm, PS);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|sr=[] sm=11111111 PS=[]"],
        &[],
    );
}

/// §11.4.11: an unknown selector preserves equal strings and runs each arm.
#[test]
fn c11_4_11_equal_string_arms_preserve_value_and_effects() {
    check(
        "equal_string_conditional_arms",
        r#"
module top;
  localparam string A = "same";
  localparam string P = 1'bx ? A : "same";
  string s1 = "same", s2 = "same", value;
  logic selector = 1'bx;
  int left_count, right_count;
  function automatic string left();
    left_count++;
    return s1;
  endfunction
  function automatic string right();
    right_count++;
    return s2;
  endfunction
  initial begin
    value = selector ? s1 : s2;
    $display("T|param=%s vars=%s", P, value);
    value = selector ? left() : right();
    $display("T|unknown=%s calls=%0d,%0d", value, left_count, right_count);
    selector = 1'b1;
    value = selector ? left() : right();
    $display("T|known=%s calls=%0d,%0d", value, left_count, right_count);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|param=same vars=same", "T|unknown=same calls=1,1", "T|known=same calls=2,1"],
        &[],
    );
}

/// §11.4.14.4: use the full slice size when it is wider than a machine word.
#[test]
fn c11_4_14_wide_positive_stream_slice_sizes() {
    check(
        "wide_positive_stream_slice_sizes",
        r#"
module top;
  logic [7:0] data = 8'hd2;
  logic [7:0] reversed, unchanged, unpacked_dst;
  initial begin
    reversed = {<<65'sd1{data}};
    unchanged = {<< 80'h1_0000_0000_0000_0000 {data}};
    {<<65'sd1{unpacked_dst}} = data;
    $display("T|small=%h large=%h unpack=%h", reversed, unchanged, unpacked_dst);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|small=4b large=d2 unpack=4b"],
        &[],
    );
}

/// §11.4.14.2/.3: an unpacking streaming assignment `{<<S{target}} = rhs`
/// uses the SAME slice distribution as packing (`reverse_slices`) even when
/// the width is NOT a multiple of the slice size S (a short final partial
/// chunk). The stream-to-target layout is non-involutive: re-packing the
/// unpacked value does NOT reproduce rhs. With a 97-bit stream and `{<<7{}}`
/// the value is 13 whole 7-bit slices plus a 6-bit tail.
///
/// Expected values verified byte-for-byte against the reference simulator.
#[test]
fn c11_4_14_inverse_slice_unpack_short_final_chunk() {
    check(
        "inverse_slice_unpack_short_final_chunk",
        r#"
module top;
  logic [96:0] p = 97'h1DEADBEEF0CAFE123456789ABCDEF;
  logic [96:0] u;
  initial begin
    {<<7{u}} = p;
    $display("T|p=%h", p);
    $display("T|u=%h", u);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|p=1beef0cafe123456789abcdef",
            "T|u=1bcdaf9be16512386fb2f1bb7",
        ],
        &[],
    );
}

/// §11.4.14.2/.3: `{<<S{target}} = rhs` uses the same slice distribution as
/// packing (`reverse_slices`) for BOTH a width that is a multiple of S and
/// a short final partial chunk; the multiple-of-S case behaves identically
/// in the old (self-inverse) model, so it is locked in as the regression
/// anchor for the short-chunk handling.
///
/// Expected values verified byte-for-byte against the reference simulator.
#[test]
fn c11_4_14_inverse_slice_multiple_and_short_final_chunk() {
    check(
        "inverse_slice_multiple_and_short_final_chunk",
        r#"
module top;
  logic [20:0] p = 21'h1DEADBEEF;   // 3 whole 7-bit slices + 0-bit tail (multiple)
  logic [20:0] u;
  logic [22:0] q = 23'h1DEADBEE;    // 3 whole 7-bit slices + 2-bit tail
  logic [22:0] v;
  initial begin
    {<<7{u}} = p;
    {<<7{v}} = q;
    $display("T|mu=%h mv=%h", u, v);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|mu=1bfeb6 mv=6e6eaf"],
        &[],
    );
}

/// §11.4.14: `slice_size ::= simple_type | constant_expression` — a type
/// slice size slices at the number of bits in that type, and only a zero
/// or negative constant expression is an error. The vector types
/// (`bit`/`logic`/`reg`, with packed dimensions), a typedef name, a
/// package-scoped typedef, and a class type parameter were evaluated as
/// the value 0, so each reported "Zero or negative slice size is not
/// allowed" and clamped to a 1-bit slice (the shape UVM's
/// `{<<bit{__array}}` pack/unpack macros expand to, one spurious error
/// per `uvm_field_int` field). A local variable shadowing the typedef
/// name keeps its value meaning (§23.8).
#[test]
fn c11_4_14_stream_slice_size_simple_type() {
    check_no_error(
        "stream_slice_size_simple_type",
        r#"
package p;
  typedef bit [3:0] nib_t;
  localparam int N = 2;
endpackage
class C #(parameter int W = 4, parameter type T = bit [3:0]);
  bit [15:0] x = 16'hABCD;
  function bit [15:0] f1(); return {<<bit[W-1:0]{x}}; endfunction
  function bit [15:0] f2(); return {<<T{x}}; endfunction
endclass
class D #(parameter int M = 2);
  bit [15:0] x = 16'hABCD;
  function bit [15:0] f(); return {<<M{x}}; endfunction
endclass
class SC;
  static const int N = 2;
  static function bit [15:0] f(bit [15:0] x); return {<<N{x}}; endfunction
endclass
class Base; typedef bit [3:0] T; endclass
class E extends Base;
  bit [15:0] x = 16'hABCD;
  function bit [15:0] f(); return {<<T{x}}; endfunction
endclass
class obj; typedef bit [3:0] N; endclass
class Dd; static const int N = 2; endclass
module top;
  typedef bit [3:0] nib_t;
  typedef bit [3:0] N;
  typedef bit [3:0] M;
  typedef enum bit [1:0] {EA, EB, EC} e_t;
  bit [15:0] T;
  bit [7:0] v = 8'hA5, w;
  bit arr[];
  bit [15:0] x = 16'hABCD, y, z, q, e, l;
  function automatic bit [15:0] shadow();
    int nib_t;
    nib_t = 2;
    return {<<nib_t{x}};
  endfunction
  function automatic bit [15:0] shadow_outer();
    int nib_t;
    nib_t = 2;
    begin
      return {<<nib_t{x}};
    end
  endfunction
  initial begin
    C c = new;
    D d = new;
    E e2 = new;
    Dd obj = new;
    {<<bit{arr}} = v;
    w = {<<bit{arr}};
    y = {<<nib_t{x}};
    z = {<<bit[3:0]{x}};
    q = {<<p::nib_t{x}};
    e = {<<e_t{x}};
    l = {<<logic{x}};
    begin : unrelated
      static int nib_t = 2;
    end
    $display("T|arr=%0d w=%h y=%h z=%h q=%h e=%h l=%h f1=%h f2=%h shadow=%h outer=%h qv=%h cv=%h sc=%h inh=%h mem=%h sctp=%h st=%h",
      arr.size(), w, y, z, q, e, l, c.f1(), c.f2(), shadow(), shadow_outer(),
      {<<p::N{x}}, d.f(), SC::f(x), e2.f(), {<<obj.N{x}},
      {<<C#(.T(bit[7:0]))::T{x}}, {<<nib_t{x}});
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|arr=8 w=a5 y=dcba z=dcba q=dcba e=73ea l=b3d5 f1=dcba f2=dcba shadow=73ea outer=73ea qv=73ea cv=73ea sc=73ea inh=dcba mem=73ea sctp=cdab st=dcba"],
        &[],
    );
}

// §11.4.12.1 / issue #2027 #2: a multi-term replication `{N{a,b}}` evaluates
// its operands exactly ONCE, then replicates the bit template N times. The
// bytecode compiler previously compiled each term inside the N loop, running a
// side-effecting operand (here a count-incrementing call) N times.
#[test]
fn c11_4_12_1_multi_term_replication_evaluates_once() {
    check(
        "multi_term_replication_evaluates_once",
        r#"
module top;
    logic clk = 0;
    int cnt = 0;
    logic [23:0] r1;    // {3{a,c}} -> 48-bit, low 24 = c,a,c
    logic [31:0] r2;    // {2{x,y,z}} -> low 32 = z,y,x,z
    function automatic logic [7:0] mk(input logic [7:0] v);
        cnt++;
        return v;
    endfunction
    always @(posedge clk) begin
        r1 <= {3{mk(8'h5A), mk(8'hC3)}};
        r2 <= {2{mk(8'h11), mk(8'h22), mk(8'h33)}};
    end
    initial begin
        #5 clk = 1; #5; clk = 0; #5;
        $display("T|%h %h cnt=%0d", r1, r2, cnt);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|c35ac3 33112233 cnt=5"],
        &[],
    );
}

// §11.4.13 / issue #2027 #3: `inside` over an unpacked operand enumerates its
// element values — a multi-dimensional array flattens to all scalar elements,
// and a slice / sub-array / negative-base row enumerates its own elements.
// The value-range enumeration previously only scanned a whole flat array
// (`name[i]` leaves), missing N-D arrays and slice operands entirely.
#[test]
fn c11_4_13_inside_unpacked_multi_dim_and_slices() {
    check(
        "inside_unpacked_multi_dim_and_slices",
        r#"
module top;
    int m[2][2] = '{'{1, 2}, '{3, 4}};
    int cube[2][2][2] = '{'{ '{0,1}, '{2,3} }, '{ '{4,5}, '{6,7} }};
    int neg[-2:1] = '{10, 20, 30, 40};
    logic r1, r2, r3, r4, r5, r6;
    initial begin
        r1 = (5 inside {m});          // 0 (whole 2-D array)
        r2 = (7 inside {cube});       // 1 (whole 3-D array)
        r3 = (9 inside {cube});       // 0
        r4 = (30 inside {neg});       // 1 (negative-base 1-D)
        r5 = (3 inside {m[1]});       // 1 (second row)
        r6 = (20 inside {neg[-1:0]}); // 1 (slice of negative-base)
        $display("T|%b %b %b %b %b %b", r1, r2, r3, r4, r5, r6);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|0 1 0 1 1 1"],
        &[],
    );
}

// §11.4.13: `inside` over a DYNAMIC array or QUEUE whose element type is
// itself an unpacked array descends to the singular scalar elements: a
// value held in one row (a[0][1] == 13 below) is inside the whole array,
// and a value in none of the rows is not.
#[test]
fn c11_4_13_inside_dyn_and_queue_of_unpacked_rows() {
    check(
        "inside_dyn_and_queue_of_unpacked_rows",
        r#"
module top;
    typedef logic [3:0] row_t[0:1];
    row_t a[];
    row_t q[$];
    row_t grid[2];
    logic [3:0] needle;
    logic r1, r2, r3, r4;
    initial begin
        a = new[1];
        a[0] = '{4'd3, 4'd13};
        q.push_back('{4'd6, 4'd11});
        grid[0] = '{4'd1, 4'd2};
        grid[1] = '{4'd7, 4'd9};
        needle = 4'd13; r1 = (needle inside {a});    // in row a[0]
        needle = 4'd9;  r2 = (needle inside {grid}); // in grid[1]
        needle = 4'd11; r3 = (needle inside {q});    // in row q[0]
        needle = 4'd5;  r4 = (needle inside {a, q, grid}); // absent
        $display("T|%b %b %b %b", r1, r2, r3, r4);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|1 1 1 0"],
        &[],
    );
}

// §11.4.14 / issue #2027 #4: a streaming LHS `{>>{list}} = rhs` distributes
// the RHS bit stream MSB-first to each target. A PLAIN queue or dynamic array
// target in any position (not just the last) resizes to absorb the bits the
// targets after it leave — before, a non-last `q[$]` in `{>>{q, tail}} = src`
// fell through to the scalar path and was never resized or filled (it came
// back 4 zero bytes, tail 0). `{>>{q, tail}}` over 32'h11223344 gives a 3-byte
// queue 11 22 33 and tail 44; a `new[2]` dynamic array grows to 3 to take
// 11 22 33 and its scalar after it takes 44.
#[test]
fn c11_4_14_stream_plain_queue_and_dyn_array_mid_list() {
    check(
        "stream_plain_queue_and_dyn_array_mid_list",
        r#"
module top;
  byte q[$];
  byte tail;
  logic [31:0] src = 32'h1122_3344;
  byte d[];
  byte d_tail;
  initial begin
    {>> {q, tail}} = src;
    d = new[2];
    {>> {d, d_tail}} = src;
    $display("T|q_sz=%0d q0=%h tail=%h | d_sz=%0d d0=%h d1=%h dt=%h",
      q.size(), q.size()>0 ? q[0] : 8'h0, tail, d.size(), d[0], d[1], d_tail);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|q_sz=3 q0=11 tail=44 | d_sz=3 d0=11 d1=22 dt=44"],
        &[],
    );
}

// §11.4.14 legality (issue #2027): a streaming concat whose width/slice is
// statically illegal — a stream into a narrower fixed target, an unpack
// whose source is shorter than the fixed targets need, or a non-positive
// slice size — is a *run-time* error (the LRM says these "shall give an
// error", and the reference simulator reports the width/slice cases at
// run time). xezim reports them at run time too.
#[test]
fn c11_4_14_stream_concat_illegal_forms_error() {
    check_error(
        "stream_truncate_illegal",
        r#"
module top;
  logic [31:0] src = 32'h1234_5678;
  logic [15:0] pack_narrow;
  initial begin
    pack_narrow = {>> {src}};
  end
endmodule
"#,
        "top",
        "streaming concat may not be truncated",
    );
    check_error(
        "stream_fixed_target_width_mismatch",
        r#"
module top;
  logic [7:0] a, b, c;
  logic [15:0] src = 16'h1234;
  initial begin
    {>> {a, b, c}} = src;
  end
endmodule
"#,
        "top",
        "exceeds the source",
    );
    check_error(
        "stream_zero_slice_size",
        r#"
module top;
  logic [7:0] a = 8'hA5, b;
  initial begin
    b = {<< 0 {a}};
  end
endmodule
"#,
        "top",
        "Zero or negative slice size is not allowed.",
    );
    // Issue #2027 #7: a NEGATIVE slice size (a signed constant or runtime
    // value) must also be rejected, not silently clamped to 1. The reference
    // reports the same "Zero or negative slice size" error for
    // `localparam int NEG = -1; {<< NEG {a}}`.
    check_error(
        "stream_negative_slice_size",
        r#"
module top;
  logic [7:0] a = 8'hA5, b;
  localparam int NEG = -1;
  initial begin
    b = {<< NEG {a}};
  end
endmodule
"#,
        "top",
        "Zero or negative slice size is not allowed.",
    );
    // Issue #2027 #7: the slice-size legality check applies to BOTH
    // streaming directions — `{>> 0 {a}}` errors just like `{<< 0 {a}}`,
    // even though `>>` performs no per-slice reversal (the reference
    // reports the same "Zero or negative slice size" error).
    check_error(
        "stream_zero_slice_right_to_left_pack",
        r#"
module top;
  logic [7:0] a = 8'hA5, b;
  initial begin
    b = {>> 0 {a}};
  end
endmodule
"#,
        "top",
        "Zero or negative slice size is not allowed.",
    );
    // The zero-slice UNPACK form (`{>> 0 {a}} = src`) is not a truncation, and
    // the reference simulator runs it clean, so it must NOT report an error.
    t_lines(
        r#"
module top;
  logic [7:0] a;
  logic [7:0] src = 8'h12;
  initial begin
    {>> 0 {a}} = src;
  end
endmodule
"#,
        "top",
    )
    .unwrap_or_else(|e| panic!("stream_zero_slice_right_to_left_unpack: expected clean run, got {e}"));
}

// §11.4.14: streaming a QUEUE OF STRINGS into a string target is a *text*
// stream, not an integral width-crossing — the joined string simply takes all
// the bytes and must NOT trip the truncation legality error that applies to
// integral targets (regression: UVM's `m_uvm_string_queue_join = {>>{i}}`
// over an 8 KiB message queue).
#[test]
fn c11_4_14_stream_string_queue_not_truncation_error() {
    check(
        "stream_string_queue_join",
        r#"
module top;
  function automatic string join_str(ref string q[$]);
    join_str = {>>{q}};
  endfunction
  string q[$] = '{"ab", "cd", "ef"};
  string r;
  initial begin
    r = join_str(q);
    $display("T|r=[%s]", r);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r=[abcdef]"],
        &[],
    );
}

// §11.4.14 / issue #2027: four streaming semantics details verified against
// the reference simulators on one fixture (one simulation, four behaviors):
//   * a stream resized into a dynamic array LEFT-justifies a partial last
//     byte: `{>>{12'habc}}` into `byte d[]` gives `ab c0`, not `ab 0c`
//     (§11.4.14.2; matched the fixed-array target path which already did
//     this).
//   * the FIRST dynamic array of an unpack absorbs the spare bits: in
//     `{>>{hdr, d1, d2, tail}}` the first `d1` takes `a1 a2 a3 a4`, the
//     later `d2` is left empty and `tail` its byte (§11.4.14.3).
//   * a streaming destination BELOW a fixed array's declared start CONSUMES
//     the out-of-range byte: `entries[1:4] with [0:3]` writes `b2 b3 b4`
//     (index 0 is off the array and eats `b1`), reports a bounds error, and
//     leaves `entries[4]` untouched (§11.4.14.4).
//   * an UNTAGGED union streams/packs as its FIRST member: `{>>{su}}` for
//     `struct {byte p; union {byte m; int n} u; byte r}` is `0a0b0c`
//     (u=member m, not the widest member) (§11.4.14.1).
//   * COLLECTIONS of untagged unions stream each element as that element's
//     FIRST member: a fixed array `un2[1:0]` with .m=e1/.m=e0 packs
//     `e1e0`, and an associative `au[int]` with au[7].m=77, au[2].m=22
//     packs `2277` in index order (§11.4.14.1).
#[test]
fn c11_4_14_stream_dynamic_resize_and_union_semantics() {
    check(
        "stream_dynamic_resize_and_union_semantics",
        r#"
module top;
  byte d[];
  logic [31:0] raw;
  byte hdr, tail;
  byte d1[], d2[];
  typedef union { byte m; int n; } un_t;
  typedef struct { byte p; un_t u; byte r; } su_t;
  byte unsigned entries[1:4] = '{8'he1, 8'he2, 8'he3, 8'he4};
  su_t su;
  logic [15:0] r16;
  un_t un2[1:0];
  un_t au [int];
  initial begin
    d = {>>{12'habc}};
    $display("T|resize %0d %h %h", d.size(), d[0], d[1]);
    {>>{hdr, d1, d2, tail}} = 48'h01_a1a2a3a4_ff;
    $display("T|greedy hdr=%h tail=%h d1=%0d d2=%0d %h %h %h %h",
             hdr, tail, d1.size(), d2.size(), d1[0], d1[1], d1[2], d1[3]);
    raw = 32'hb1b2b3b4;
    {>>{entries with [0:3]}} = raw;
    $display("T|below %h %h %h rem=%h", entries[1], entries[2], entries[3], entries[4]);
    su.p = 8'h0a; su.u.m = 8'h0b; su.r = 8'h0c;
    $display("T|union %h", {>>{su}});
    un2[1].m = 8'he1; un2[0].m = 8'he0;
    r16 = {>>{un2}};
    $display("T|fixedarr %h", r16);
    au[7].m = 8'h77; au[2].m = 8'h22;
    r16 = {>>{au}};
    $display("T|assoc %h", r16);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|resize 2 ab c0",
            "T|greedy hdr=01 tail=ff d1=4 d2=0 a1 a2 a3 a4",
            "T|below b2 b3 b4 rem=e4",
            "T|union 0a0b0c",
            "T|fixedarr e1e0",
            "T|assoc 2277",
        ],
        &[],
    );
}

// §11.4.7 / Table 11-2: the logical-implication/equivalence operators `->`
// and `<->` bind LOOSER than the ternary `?:` and are right-associative.
// `a <-> b ? c : d` is `a <-> (b ? c : d)`, so a ternary may nest in their
// RHS (issue #2026 #1).
#[test]
fn c11_4_7_logical_eq_implies_precedence() {
    check(
        "logical_eq_implies_precedence",
        r#"
module top;
  logic [3:0] w;
  initial begin
    // <-> looser than ?: -> a <-> (b ? c : d); c,d are 4-bit, result 1-bit
    w = 1'b1 <-> 1'b1 ? 4'hA : 4'h5; $display("T|%b", w);   // 1<->(A)=1 -> 0001
    // -> looser than ?: -> a -> (b ? c : d)
    w = 1'b0 -> 1'b1 ? 4'hA : 4'h5; $display("T|%b", w);   // 0->A=1 -> 0001
    // ternary else nests <-> -> a ? b : (c <-> d)
    w = 1'b1 ? 4'h3 : 4'hA <-> 4'hA; $display("T|%b", w); // (1?3:A)<->A = 3<->A=1 -> 0001
    // -> right-assoc -> a -> (b -> c)
    w = 1'b1 -> 1'b0 -> 1'b1; $display("T|%b", w);        // 1->(0->1)=1 -> 0001
    // <-> right-assoc -> a <-> (b <-> c)
    w = 1'b0 <-> 1'b0 <-> 1'b1; $display("T|%b", w);      // 0<->(0<->1)=0<->0=1 -> 0001
    // ternary right-assoc -> a ? b : (c ? d : e)
    w = 1'b0 ? 4'h1 : 1'b1 ? 4'h2 : 4'h3; $display("T|%b", w); // 2 -> 0010
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|0001", "T|0001", "T|0001", "T|0001", "T|0001", "T|0010"],
        &[],
    );
}

// §11.4.7 / Table 11-2: `?:` binds TIGHTER than `->`/`<->`, so their
// operand grabs the ternary as a whole: `a ? b : c -> d` is
// `(a ? b : c) -> d` and `a ? b : c <-> d` is `(a ? b : c) <-> d`, not
// `a ? b : (c -> d)`. The ternary's condition/LHS side nests the reverse
// way: `a -> b ? c : d` is `a -> (b ? c : d)`. The first two cases are the
// exact disambiguators that distinguished the correct precedence from the
// buggy tighter `->` build (issue #2026 #1); all verified byte-for-byte
// against the reference simulator.
#[test]
fn c11_4_8_ternary_implies_precedence() {
    check(
        "ternary_implies_precedence",
        r#"
module top;
  logic ra, rb, rc, rd, re;
  assign ra = (1'b1 ? 1'b0 : 1'b0 -> 1'b0);  // (1?0:0)->0 = 0->0 = 1
  assign rb = (1'b1 ? 1'b1 : 1'b0 -> 1'b0);  // (1?1:0)->0 = 1->0 = 0
  assign rc = (1'b1 ? 1'b1 <-> 1'b0 : 1'b0); // 1 ? (1<->0) : 0 = 1 ? 0 : 0 = 0
  assign rd = (1'b0 -> 1'b1 ? 1'b0 : 1'b1);  // 0 -> (1?0:1=0) = 0->0 = 1
  assign re = (1'b1 <-> 1'b1 ? 1'b1 : 1'b0); // 1 <-> (1?1:0=1) = 0
  initial $display("T|ra=%0d rb=%0d rc=%0d rd=%0d re=%0d", ra, rb, rc, rd, re);
endmodule
"#,
        "top",
        Order::Exact,
        &["T|ra=1 rb=0 rc=0 rd=1 re=1"],
        &[],
    );
}

// §11.13: a let formal bound to an UNPACKED ARRAY actual expands to a
// parenthesised base expression that the runtime must treat as transparent.
// `let lget(a, i) = a[i]` called `lget(arr, 2)` and `let lsum3(a) =
// a[0]+a[1]+a[2]` called `lsum3(arr)` previously fell through to a
// bit-select of the whole-array read and returned x (issue #2029).
#[test]
fn c11_13_let_unpacked_array_formal() {
    check(
        "let_unpacked_array_formal",
        r#"
module top;
  let lget(a, i) = a[i];                   // array + index formals
  let lsum3(a) = a[0] + a[1] + a[2];       // array indexed by literal
  logic [7:0] arr [3];
  logic [7:0] r;
  initial begin
    arr[0] = 8'd1; arr[1] = 8'd2; arr[2] = 8'd3;
    r = arr[0] + arr[2];    $display("T|%0d", r);  // 4 (direct)
    r = lget(arr, 8'd2);    $display("T|%0d", r);  // 3 (array + index formal)
    r = lsum3(arr);         $display("T|%0d", r);  // 6 (array formal)
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|4", "T|3", "T|6"],
        &[],
    );
}

// §11.13 / #2029 #6: a zero-arity package `let` used bare (`C = ZERO`),
// scoped bare (`r2 = p::ZERO`) and as a call (`r3 = p::ADD(2)`) resolves to
// the same value every way; the bare form in a `localparam` const-evaluates.
#[test]
fn c11_13_let_zero_arg_pkg_value() {
    check(
        "let_zero_arg_pkg",
        r#"
package p;
  localparam int K = 7;
  let ZERO = K + 1;
  let ADD(a, b = 3) = a + b + K;
endpackage
module top;
  import p::*;
  localparam int C2 = ZERO;
  int r1, r2, r3;
  initial begin
    r1 = ZERO;
    r2 = p::ZERO;
    r3 = p::ADD(2);
    $display("T|C2=%0d r1=%0d r2=%0d r3=%0d", C2, r1, r2, r3);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|C2=8 r1=8 r2=8 r3=12"],
        &[],
    );
}

// §11.13 / #2029 #5: a free identifier of a design-element (module) `let`
// body binds in the let's DECLARING scope, never at a call site. Here a
// block-local `x` shadows the module `x`; `add_x(5)` must still read the
// module `x` (10), giving 15, not the caller's local (100 → 105). The same
// holds whether the local is a compile-time constant or runtime-assigned.
#[test]
fn c11_13_let_free_ident_binds_in_declaring_scope() {
    check(
        "let_declaring_scope",
        r#"
module top;
  int x = 10;
  let add_x(a) = a + x;
  int r1, r2;
  initial begin
    int x;
    x = 100;                 // runtime-assigned caller local, same bare name
    r1 = add_x(5);           // module x=10, not the local 100
    begin
      int x = 100;           // compile-time local in a nested block
      r2 = add_x(5);
    end
    $display("T|r1=%0d r2=%0d", r1, r2);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|r1=15 r2=15"],
        &[],
    );
}


// §11.3.5 / §11.4.7: `&&`, `||` and `->` short-circuit — the right operand
// (and its side effects) is not evaluated once the left decides the result.
// `a -> b` is `!a || b`: a definite 0 `a` makes it 1 without running `b`.
// Exercises both the AST interpreter path ($display / initial block) and the
// 4-state bytecode VM path (always @(posedge clk)), where short-circuiting
// previously only ran in compiled methods (issue #2026 #2).
#[test]
fn c11_3_5_logical_short_circuit_ast_and_bytecode() {
    check(
        "logical_short_circuit",
        r#"
module top;
  // --- AST path (initial block) ---
  int c1=0, c2=0, c3=0, c4=0, c5=0;
  function bit f1(); c1++; return 1; endfunction
  function bit f2(); c2++; return 1; endfunction
  function bit f3(); c3++; return 1; endfunction
  function int f4(); c4++; return 42; endfunction
  function int f5(); c5++; return 99; endfunction
  logic zero = 0, one = 1, r1, r2, r3;
  int r4;
  initial begin
    r1 = zero && f1();
    r2 = one  || f2();
    r3 = zero -> f3();
    r4 = one ? f4() : f5();
    $display("T|a %b%b%b %0d %0d,%0d,%0d,%0d,%0d", r1, r2, r3, r4, c1, c2, c3, c4, c5);
  end

  // --- Bytecode path ---
  logic clk = 0;
  int x = 0, y = 0;
  logic a = 0, b = 1, br1, br2, br3;
  int br4;
  function bit bump_x(); x++; return 1; endfunction
  function bit bump_y(); y++; return 1; endfunction
  always @(posedge clk) begin
    br1 <= a && bump_x();
    br2 <= b || bump_x();
    br3 <= a -> bump_x();
    br4 <= b ? 10 : (bump_y() ? 20 : 30);
  end
  initial begin
    #5 clk = 1; #5;
    $display("T|b %b%b%b %0d %0d,%0d", br1, br2, br3, br4, x, y);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|a 011 42 0,0,0,1,0", "T|b 011 10 0,0"],
        &[],
    );
}

// §11.3.5 / §11.6.1: short-circuit checks conservatively test the WHOLE
// operand, not its low 64 bits. A `>64`-bit truthy value whose low word is
// zero (`128'd1 << 64`) still makes `&&` short-circuit to 1 and `||` skip its
// right operand's effect (issue #2026 #3).
#[test]
fn c11_3_5_wide_operand_short_circuit() {
    check(
        "logical_short_circuit_wide",
        r#"
module top;
  logic [127:0] w = 128'd1 << 64;
  int calls = 0;
  function bit f(); calls++; return 1'b1; endfunction
  logic r1, r3;
  initial begin
    r1 = (w && 1'b1);
    r3 = (w || f());
    $display("T|%b %b %0d", r1, r3, calls);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|1 1 0"],
        &[],
    );
}


// §11.4.12.1: string replication
#[test]
fn c11_4_12_1_string_replication() {
    check(
        "r_strrep",
        include_str!("sv/r_strrep.sv"),
        "rsr",
        Order::Exact,
        &["T|r1|[abcabcabc] 9", "T|r2|[abcabc]", "T|r3|[xyxy]"],
        &[],
    );
}

// §11.4.3: Unary minus on an unsigned operand, self-determined ($display)
#[test]
fn c11_4_3_unary_minus_unsigned_display() {
    check(
        "11.4.3_unary_minus_unsigned_display",
        include_str!("sv/11.4.3_unary_minus_unsigned_display.sv"),
        "rng",
        Order::Exact,
        &["T|r1|13 13", "T|r2|1", "T|r3|253", "T|r4|255", "T|r5|4"],
        &[],
    );
}

// §11.3.2, §11.6.1, §11.8.1: expression bit lengths, signedness, operand sizing
#[test]
fn c11_6_expression_bit_lengths() {
    check(
        "c11_more",
        include_str!("sv/c11_more.sv"),
        "c11x",
        Order::Exact,
        &[
            "T|11.3.2a|14 20 64",
            "T|11.3.2b|4 8",
            "T|11.3.2c|00000000000000000000000000000001 1110",
            "T|11.3.2d|2",
            "T|11.3.2e|1",
            "T|11.3.2f|1",
            "T|11.6.1a|300",
            "T|11.6.1b|150",
            "T|11.6.1c|150",
            "T|11.6.1d|300",
            "T|11.6.1e|wide",
            "T|11.6.1f|wide",
            "T|11.6.1g|44",
            "T|11.6.1h|44",
            "T|11.6.1i|f0",
            "T|11.6.1j|00",
            "T|11.6.1k|3c",
            "T|11.6.1l|3c",
            "T|11.6.1m|0f",
            "T|11.6.1n|f1",
            "T|11.6.1o|e1",
            "T|11.6.1p|1",
            "T|11.6.1q|0",
            "T|11.6.1r|0",
            "T|11.6.1s|0000000100000000",
            "T|11.6.1t|0000000100000000",
            "T|11.6.1u|0000010000000000",
            "T|11.6.1v|0000010000000000",
            "T|11.6.1w|2147483648",
            "T|11.6.1x|00c8",
            "T|11.6.1y|300",
            "T|11.8.1a|-10",
            "T|11.8.1b|446",
            "T|11.8.1c|-3",
            "T|11.8.1d|-1",
            "T|11.8.1e|-5",
            "T|11.8.1f|123",
            "T|11.8.1g|246",
            "T|11.8.1h|246",
            "T|11.8.1i|10",
            "T|11.8.1j|738",
            "T|11.8.1k|1",
            "T|11.8.1l|0",
            "T|11.8.1m|1",
            "T|11.8.1n|100",
            "T|11.8.1o|0",
            "T|11.8.1p|-8",
            "T|11.8.1q|-3 -1",
            "T|11.8.1r|-4",
            "T|11.8.1s|-4",
            "T|11.8.1t|4294967294",
            "T|11.8.1u|-2",
            "T|11.8.1v|0",
            "T|11.8.1w|-4",
            "T|11.8.1x|4",
            "T|11.8.1y|-4",
            "T|11.4.14.4|0000000100000002",
            "T|11.5.1g|adbe df",
            "T|11.5.1h|dead00ef",
            "T|11.5.1i|c0",
            "T|11.4.12.1|5",
            "T|11.4.11g|1xx0",
            "T|11.4.5c|1 0",
            "T|11.4.5d|1",
            "T|11.4.5e|1",
            "T|11.4.2c|xxxx",
            "T|11.4.3l|255 -1.500000",
        ],
        &[],
    );
}

// §11.9, §11.11: tagged union expressions, min:typ:max expressions
#[test]
fn c11_9_tagged_union_and_11_11_minmax() {
    check(
        "c11_misc",
        include_str!("sv/c11_misc.sv"),
        "c11m",
        Order::Exact,
        &[
            "T|11.11a|w=x",
            "T|11.11b|w=1",
            "T|11.11c|2",
            "T|11.9|5",
            "T|11.9b|none",
            "T|11.10.1|B",
            "T|11.10.2|1",
        ],
        &[],
    );
}

// §11.9: reading an inactive member of a tagged union is a run-time error
#[test]
fn c11_9_tagged_union_inactive_member() {
    check_error(
        "11.9_tagged_union_inactive_member",
        include_str!("sv/11.9_tagged_union_inactive_member.sv"),
        "tu_inactive",
        "inactive tagged union member 'a.Valid'",
    );
}

// §6.20.1 / §11.9 (issue #2029 #1): a data localparam/parameter/class-const
// may not be initialized with a tagged-union value — the value is only
// materialized when its type is known from a runtime context, so it has no
// constant folding. The reference rejects the declaration with
// "Parameter value must be constant." instead of folding the `tagged`
// constructor to 0. This is an elaboration rejection, so it surfaces as a
// failed compile/elaborate (`t_lines` returns `Err`), not a run-time error.
#[test]
fn c6_20_1_tagged_union_not_a_constant() {
    // module-body localparam (the issue's reproducer).
    let e1 = t_lines(
        r#"
typedef union tagged packed {
  void Invalid;
  bit [7:0] Valid;
} maybe_b;
module top;
  localparam maybe_b P1 = tagged Valid 8'hA5;
  initial $display("T|done");
endmodule
"#,
        "top",
    )
    .err()
    .unwrap_or_else(|| panic!("module tagged localparam: expected elaboration error"));
    assert!(
        e1.contains("Parameter value must be constant"),
        "module tagged localparam: missing expected message in {e1:?}"
    );

    // The same diagnostic applies to the body of an instantiated module.
    let child = t_lines(
        r#"
module child;
  typedef union tagged packed { void Invalid; bit [7:0] Valid; } maybe_t;
  localparam maybe_t P = tagged Valid 8'ha5;
  initial $display("T|child=%h", P);
endmodule
module top;
  child u();
endmodule
"#,
        "top",
    )
    .unwrap_err();
    assert!(child.contains("Parameter value must be constant"), "{child}");

    // package-level localparam.
    let e2 = t_lines(
        r#"
package p;
  typedef union tagged packed {
    void Invalid;
    bit [7:0] Valid;
  } maybe_b;
  localparam maybe_b P = tagged Valid 8'hA5;
endpackage
module top;
  import p::*;
  initial $display("T|done");
endmodule
"#,
        "top",
    )
    .err()
    .unwrap_or_else(|| panic!("package tagged localparam: expected elaboration error"));
    assert!(
        e2.contains("Parameter value must be constant"),
        "package tagged localparam: missing expected message in {e2:?}"
    );

    // a plain (non-tagged) class-handle localparam is still legal.
    t_lines(
        r#"
class C;
endclass
module top;
  localparam C P = null;
  initial $display("T|done");
endmodule
"#,
        "top",
    )
    .expect("a `null` class localparam must stay legal");

    // class-body localparam (issue #2029 #1 last surface).
    let e3 = t_lines(
        r#"
typedef union tagged packed {
  void Invalid;
  bit [7:0] Valid;
} maybe_b;
class C;
  localparam maybe_b P = tagged Valid 8'hA5;
endclass
module top;
  initial $display("T|done");
endmodule
"#,
        "top",
    )
    .err()
    .unwrap_or_else(|| panic!("class tagged localparam: expected elaboration error"));
    assert!(
        e3.contains("Parameter value must be constant"),
        "class tagged localparam: missing expected message in {e3:?}"
    );

    // class localparam inside a package is rejected the same way.
    let e4 = t_lines(
        r#"
package p;
  typedef union tagged packed {
    void Invalid;
    bit [7:0] Valid;
  } maybe_b;
  class C;
    localparam maybe_b P = tagged Valid 8'hA5;
  endclass
endpackage
module top;
  import p::*;
  initial $display("T|done");
endmodule
"#,
        "top",
    )
    .err()
    .unwrap_or_else(|| panic!("package class tagged localparam: expected elaboration error"));
    assert!(
        e4.contains("Parameter value must be constant"),
        "package class tagged localparam: missing expected message in {e4:?}"
    );
}

// §11.9 (issue #2029 #1): a `tagged` union expression used where its type
// cannot be determined from context is rejected. The reference rejects, e.g.,
// `A == (tagged Valid 8'hA5)` (an untyped `tagged` operand of `==`) with
// "The type of a tagged union expression must be determined from context.",
// while still accepting `tagged` as an assignment RHS, a declaration
// initializer, a conditional-assignment arm, and a cast `maybe_b'(tagged ...)`.
#[test]
fn c11_9_tagged_union_needs_context() {
    // Contextless: `tagged` is the direct RHS operand of `==`.
    let e1 = t_lines(
        r#"
module top;
  typedef union tagged packed {
    void Invalid;
    bit [7:0] Valid;
  } maybe_b;
  maybe_b A = tagged Valid 8'hA5;
  initial $display("T|res=%0d", (A == (tagged Valid 8'hA5)));
endmodule
"#,
        "top",
    )
    .err()
    .unwrap_or_else(|| panic!("contextless `==` tagged: expected elaboration error"));
    assert!(
        e1.contains("The type of a tagged union expression must be determined from context."),
        "contextless `==` tagged: missing expected message in {e1:?}"
    );

    // Same for a unary operand.
    let e2 = t_lines(
        r#"
module top;
  typedef union tagged packed {
    void Invalid;
    bit [7:0] Valid;
  } maybe_b;
  initial $display("T|res=%0d", (!tagged Invalid));
endmodule
"#,
        "top",
    )
    .err()
    .unwrap_or_else(|| panic!("contextless unary tagged: expected elaboration error"));
    assert!(
        e2.contains("The type of a tagged union expression must be determined from context."),
        "contextless unary tagged: missing expected message in {e2:?}"
    );

    // Legal contexts: assignment RHS, declaration initializer,
    // conditional-assignment arm, and cast pattern all stay accepted.
    check(
        "11.9_tagged_union_legal_contexts",
        r#"
module top;
  typedef union tagged packed {
    void Invalid;
    bit [7:0] Valid;
  } maybe_b;
  maybe_b D = tagged Valid 8'hC3;
  maybe_b x;
  maybe_b y;
  bit c = 1;
  initial begin
    x = tagged Valid 8'hA5;
    y = c ? tagged Valid 8'h11 : tagged Invalid;
    y = maybe_b'(tagged Valid 8'h22);
    $display("T|x=%b", x);
    $display("T|y=%b", y);
    $display("T|d=%b", D);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|x=110100101", "T|y=100100010", "T|d=111000011"],
        &[],
    );
}

// §11.2.2, §11.3.6, §11.4.2, §11.4.3, §11.4.4, §11.4.5, ...: all operators, streaming, inside, conditional, concatenation
#[test]
fn c11_operators() {
    check(
        "c11_ops",
        include_str!("sv/c11_ops.sv"),
        "c11",
        Order::Exact,
        &[
            "T|11.4.2a|5 6 7",
            "T|11.4.2b|6",
            "T|11.4.3a|xxxx xxxx",
            "T|11.4.3b|-3 -1 1 -1",
            "T|11.4.3c|1024 -8 0",
            "T|11.4.3d|x -1 1",
            "T|11.4.3e|xxxx",
            "T|11.4.3f|-56",
            "T|11.4.3g|-56",
            "T|11.4.3h|1.414214 3.500000",
            "T|11.4.3i|13",
            "T|11.4.3j|14",
            "T|11.4.4a|x 1",
            "T|11.4.4b|0",
            "T|11.4.4c|1",
            "T|11.4.4d|1",
            "T|11.4.5a|x 1 0 1",
            "T|11.4.5b|0 x",
            "T|11.4.6a|1 0 x",
            "T|11.4.6b|0 x",
            "T|11.4.7a|x 1 1 x",
            "T|11.4.7b|0 1",
            "T|11.4.7c|1 x",
            "T|11.4.7d|0",
            "T|11.4.8a|01xx 01xx 10xx 10xx 11xx",
            "T|11.4.8b|0000",
            "T|11.4.9|1 x x 1 1 1 x",
            "T|11.4.10a|11111100 00111100 00100100",
            "T|11.4.10b|xxxx 0000",
            "T|11.4.10c|11100000",
            "T|11.4.10d|0",
            "T|11.4.10e|00000000",
            "T|11.4.11a|xx10",
            "T|11.4.11b|1111",
            "T|11.4.11c|0.000000",
            "T|11.4.11d|3",
            "T|11.4.11e|xx",
            "T|11.4.12a|101001",
            "T|11.4.12b|101010",
            "T|11.4.12c|1010010100",
            "T|11.4.12d|4",
            "T|11.4.12e|abcd",
            "T|11.4.12f|xyxy",
            "T|11.4.12g|00001111",
            "T|11.4.12h|zzz",
            "T|11.4.13a|1 0 1",
            "T|11.4.13b|1",
            "T|11.4.13c|x 1",
            "T|11.4.13d|1",
            "T|11.4.13e|0",
            "T|11.4.13f|1",
            "T|11.4.14a|10100011",
            "T|11.4.14b|4321",
            "T|11.4.14c|3412",
            "T|11.4.14d|1234",
            "T|11.4.14e|01010011",
            "T|11.4.14f|'{4, 3, 2, 1}",
            "T|11.4.14g|04030201",
            "T|11.4.14h|ab cdef",
            "T|11.4.14i|10000000",
            "T|11.4.14j|'{10, 11}",
            "T|11.4.14k|ddccbbaa",
            "T|11.4.14l|f 123",
            "T|11.4.14m|'{16909060}",
            "T|11.4.14n|c3",
            "T|11.4.14o|01010000",
            "T|11.4.14p|'{-17, -66}",
            "T|11.5.1a|ab 79 bc d",
            "T|11.5.1b|X",
            "T|11.5.1c|X",
            "T|11.5.1d|x",
            "T|11.5.1e|ab b d",
            "T|11.5.1f|x",
            "T|11.6a|10",
            "T|11.6b|0",
            "T|11.6c|08",
            "T|11.6d|00",
            "T|11.6e|010e",
            "T|11.6f|8",
            "T|11.6g|1 12 4",
            "T|11.6h|16",
            "T|11.6.2|10000 0000",
            "T|11.6.2b|8000",
            "T|11.8a|11111101",
            "T|11.8b|00001110",
            "T|11.8c|11111110",
            "T|11.8d|-6",
            "T|11.8e|-1",
            "T|11.8f|15",
            "T|11.8g|0110",
            "T|11.8h|13",
            "T|11.8i|-2 -3",
            "T|11.8j|-3",
            "T|11.8k|1",
            "T|11.8l|-8",
            "T|11.8m|-8",
            "T|11.8n|8",
            "T|11.8o|0",
            "T|11.8.2a|1.500000",
            "T|11.8.2b|1.000000",
            "T|11.8.2c|16.000000",
            "T|11.8.2d|0.000000",
            "T|11.8.2e|4",
            "T|11.8.2f|0.000000",
            "T|11.8.2g|1",
            "T|11.12|9 1 0",
            "T|11.3.6|4",
            "T|11.3.6b|6 6",
            "T|11.4.3k|xxxx",
            "T|11.2.2|1",
            "T|11.2.2b|1",
            "T|11.10|1",
            "T|11.4.11f|3.000000",
        ],
        &[],
    );
}

// §11.4.3 / §11.4.10 / §11.5.1 Fast-Tier two-state lowering: `Div`, `Negate`,
// `AShr` and the dynamic-indexed part-select (`base[idx +: w]`/`[idx -: w]`)
// in a clocked body, which the two-state lowered pipeline executes on clean
// (X-free) operands. The final div-by-zero forces the 4-state all-X path, as
// does an out-of-range part-select index. Verified byte-for-byte against the
// reference simulator.
#[test]
fn c11_two_state_div_neg_ashr_range_select_w() {
    check(
        "two_state_div_neg_ashr_rngselw",
        r#"
module top;
  logic clk = 0;
  logic        [15:0] a, b;
  logic signed [15:0] sa;
  logic        [7:0]  base;
  logic        [4:0]  idx;
  logic        [15:0] q_div, q_neg;
  logic  signed[15:0] q_ashr;
  logic        [3:0]  q_up, q_dn;
  always @(posedge clk) begin
    q_div  <= a / b;
    q_neg  <= -a;
    q_ashr <= sa >>> 3;
    q_up   <= base[idx +: 4];
    q_dn   <= base[idx -: 4];
  end
  initial begin
    a = 16'h5555; b = 16'h0012; base = 8'hA5; idx = 5'd1; sa = -16'sd100;
    repeat (3) begin #5 clk = 1; #5 clk = 0; end
    $display("T|%h %h %h %h %h", q_div, q_neg, q_ashr, q_up, q_dn);
    a = 16'h8000; b = 16'h0004; idx = 5'd4; sa = 16'h0123;
    repeat (3) begin #5 clk = 1; #5 clk = 0; end
    $display("T|%h %h %h %h %h", q_div, q_neg, q_ashr, q_up, q_dn);
    idx = 5'd31;   // out-of-range index on the 8-bit base: both read x
    repeat (3) begin #5 clk = 1; #5 clk = 0; end
    $display("T|%h %h", q_up, q_dn);
    b = 16'h0000;
    repeat (3) begin #5 clk = 1; #5 clk = 0; end
    $display("T|%h", q_div);
    $finish;
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|04bd aaab fff3 2 X",
            "T|2000 8000 0024 a 2",
            "T|x x",
            "T|xxxx",
        ],
        &[],
    );
}

// §10.4.1 / §11.4.1 / §11.4.13 Compiled bytecode lowering for `AssignExpr`
// and `inside` with constant-bound range members `[lo:hi]` in a clocked body.
#[test]
fn c11_compiled_assign_expr_and_inside_ranges() {
    check(
        "compiled_assign_expr_and_inside_ranges",
        r#"
module top;
  logic clk = 0;
  logic [7:0] a, c, x, y;
  logic [3:0] b4;
  bit   [7:0] bit8;
  logic [7:0] u8;
  logic signed [7:0] s8;
  logic       u_lt, s_lt;
  logic [3:0] sel;
  logic       in_hit, in_miss, in_mix, in_xz;

  always @(posedge clk) begin
    y <= (x = a + 8'd1) + 8'd2;
    b4 <= (c[3:0] = 8'hAB);
    u_lt <= ((u8 = -1) < 0);
    s_lt <= ((s8 = -1) < 0);
    bit8 <= (bit8 = 8'h5x);
    in_hit <= (sel inside {[4:7]});
    in_miss <= (sel inside {[10:12]});
    in_mix <= (sel inside {1, [4:7], 12});
    in_xz <= (4'b111x inside {[4:7]});
  end

  initial begin
    a = 8'd10; c = 8'd0; sel = 4'd4;
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    $display("T|1|%0d %0d %h %b %b %h %b %b %b %b",
             x, y, b4, u_lt, s_lt, bit8, in_hit, in_miss, in_mix, in_xz);

    a = 8'd20; sel = 4'd12;
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    $display("T|2|%0d %0d %h %b %b %h %b %b %b %b",
             x, y, b4, u_lt, s_lt, bit8, in_hit, in_miss, in_mix, in_xz);

    sel = 4'd8;
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    $display("T|3|%b %b %b", in_hit, in_miss, in_mix);
    $finish;
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|1|11 13 b 0 1 50 1 0 1 x",
            "T|2|21 23 b 0 1 50 0 1 1 x",
            "T|3|0 0 0",
        ],
        &[],
    );
}

// §11.3.1 / §11.4.11: shortreal arithmetic rounds its f32 result, and a real
// operand takes priority (the result stays real); a ?: with a shortreal arm
// and an integral other arm yields a shortreal. big + one is 16777216.0 in
// shortreal (16777217.0 if mis-typed as real), big + r1 stays 16777217.0, and
// (f ? s : 16777217) is the shortreal 16777216.0.
#[test]
fn c11_3_1_shortreal_rounds_results() {
    check(
        "shortreal_rounds_results",
        r#"
module top;
  shortreal s = 1.5, t = 0.1, big = 16777216.0;
  int i = 2, one = 1, three = 3, j = 1;
  real r1 = 1.0;
  bit f = 0;
  real x4;
  initial begin
    $display("T|arith=%.1f %.10f mix=%.1f", big + one, three * t, big + r1);
    $display("T|cond=%.10f %0d", (1 ? s : i) * t, $bits(s ? 4'd2 : 4'd3));
    x4 = f ? s : 16777217;
    $display("T|cond2=%.1f", x4);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|arith=16777216.0 0.3000000119 mix=16777217.0",
            "T|cond=0.1500000060 4",
            "T|cond2=16777216.0",
        ],
        &[],
    );
}

// §7.4.5 / §11.4.11: an ambiguous struct conditional snapshots both arms, and
// each member's declared in-place initializer (`int a = 9`) must serve as its
// default for X-typed members (`b = xxxx`) rather than the plain type default
// (`a = 0`). The known (`c0`) arm holds the selected branch value.
#[test]
fn c11_4_11_ambiguous_struct_member_defaults() {
    check(
        "ambiguous_struct_member_defaults",
        r#"
module top;
  typedef struct { int a = 9; logic [3:0] b; real c; } rec_t;
  rec_t p, q, pr;
  logic c0 = 0, cx = 1'bx;
  initial begin
    p = '{a:1, b:4'b0011, c:1.0};
    q = '{a:2, b:4'b0011, c:1.0};
    pr = c0 ? p : q;
    $display("T|known a=%0d b=%b c=%.2f", pr.a, pr.b, pr.c);
    pr = cx ? p : q;   // §11.4.11: ambiguous -> empty default
    $display("T|amb a=%0d b=%b c=%.2f", pr.a, pr.b, pr.c);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|known a=2 b=0011 c=1.00", "T|amb a=9 b=xxxx c=0.00"],
        &[],
    );
}

// §7.8 / §11.4.11: an ambiguous associative-array conditional yields an EMPTY
// result (both arms disagree), and writing it to a pre-populated array must
// clear the target's stale entries rather than leave them behind.
#[test]
fn c11_4_11_ambiguous_assoc_clear_stale() {
    check(
        "ambiguous_assoc_clear_stale",
        r#"
module top;
  typedef int map_t [int];
  logic c0 = 0, cx = 1'bx;
  map_t m1, m2, mr;
  initial begin
    m1[1] = 10; m1[2] = 20;
    m2[1] = 10; m2[2] = 21;
    mr = c0 ? m1 : m2;   // known -> m2, clears m1
    $display("T|known num=%0d", mr.num());
    mr[5] = 99;
    mr = cx ? m1 : m2;   // ambiguous -> empty, must drop the stale {5}
    $display("T|amb num=%0d has5=%0d", mr.num(), mr.exists(5));
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|known num=2", "T|amb num=0 has5=0"],
        &[],
    );
}

// §11.2.1 / §20.9 / §21.3.3: `$sformatf`, `$countones`, and the array/type
// query functions with constant arguments (or over a fixed-size variable)
// are constant system function calls, folded at elaboration into a
// `localparam string`. The runtime formatter is stateful, so the const
// evaluator implements a subset of directives (`%0d`, `%s`, `%h`) reachable
// from literal args.
#[test]
fn c11_2_1_constant_sformatf_in_localparam() {
    check(
        "constant_sformatf_localparam",
        r#"
module top;
  localparam string P_FMT = $sformatf("w%0d_%s", 12, "x");
  localparam string P_MIX = $sformatf("%h", 8'hb6);
  initial begin
    $display("T|%s", P_FMT);
    $display("T|%s", P_MIX);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|w12_x", "T|B6"],
        &[],
    );
}

// §11.4.2 / §6.24.1: in a constant function the increment/decrement of a
// one-bit scalar must wrap in the target BEFORE a separate widening cast,
// `bit x; x = 1'b1; x++` wraps to 0 (not 2).
#[test]
fn c11_4_2_const_fn_one_bit_incdec_wraps() {
    check(
        "const_fn_one_bit_incdec_wraps",
        r#"
module top;
  function automatic int inc(input bit post);
    bit x;
    x = 1'b1;
    if (post) x++; else ++x;
    return int'(x);
  endfunction
  function automatic int dec();
    logic x;
    x = 1'b0;
    x--;
    return int'(x);
  endfunction
  localparam int POST_INC = inc(1);
  localparam int PRE_INC = inc(0);
  localparam int POST_DEC = dec();
  initial begin
    $display("T|%0d %0d %0d", POST_INC, PRE_INC, POST_DEC);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|0 0 1"],
        &[],
    );
}

// §11.2.1 / §6.19.5: a built-in method call on a VARIABLE identifier whose
// result depends only on the type (`ev.num()`/`ev.first()`/`ev.last()`) is a
// constant expression, usable in a generate condition to pick a branch.
#[test]
fn c11_2_1_enum_method_on_variable_in_generate() {
    check(
        "enum_method_on_variable_in_generate",
        r#"
module top;
  typedef enum logic [3:0] { RED = 4'd2, GREEN = 4'd5, BLUE = 4'd9 } color_t;
  color_t ev = GREEN;
  localparam int P_NUM = ev.num();
  localparam color_t P_FIRST = ev.first();
  if (ev.num() == 3) begin : g_three
    localparam int K = 33;
  end else begin : g_other
    localparam int K = 0;
  end
  initial begin
    $display("T|%0d %0d %0d", P_NUM, P_FIRST, g_three.K);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|3 2 33"],
        &[],
    );
}

// §6.23 / §11.4.3: type(expr_or_type) yields a canonical per-type constant
// (`bit` vs `logic` differ; the same typedef spelled either way matches), and
// `type(T)'(v)` narrows to T's width rather than a 0-bit size cast.
#[test]
fn c6_23_type_op_key_and_typed_cast() {
    check(
        "type_op_key_and_typed_cast",
        r#"
module top;
  typedef bit [5:0] six_t;
  localparam six_t SAMPLE = 6'd0;
  localparam bit SAME = type(SAMPLE) == type(six_t);
  localparam bit DIFFERENT = type(SAMPLE) != type(logic [5:0]);
  localparam six_t NARROWED = type(SAMPLE)'(8'hd5);
  initial begin
    $display("T|%b %b %0d", SAME, DIFFERENT, NARROWED);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|1 1 21"],
        &[],
    );
}

// §20.4 / §11.2.1: the argument-free `$timeunit`/`$timeprecision` are
// CONSTANT system-function calls: in a localparam initializer they fold to the
// +10^exp power-of-ten exponents of the module's `` `timescale `` at
// elaboration (1ns/1ps -> (-9, -12)), and can size a vector. Previously they
// fell through the constant evaluator's `_ =>` arm to 0.
#[test]
fn c20_4_timescale_constant_functions_fold() {
    // `$timeunit`/`$timeprecision` are sv-2023 system functions; the tool's
    // default is sv2023, but the library harness does not enable it by itself.
    xezim::sv_parser::set_sv2023(true);
    check(
        "timescale_constant_functions_fold",
        r#"
`timescale 1ns/1ps
module top;
  localparam int TU = $timeunit;
  localparam int TP = $timeprecision;
  localparam int W = -TU;
  logic [W-1:0] v;
  initial begin
    $display("T|TU=%0d TP=%0d W=%0d bits=%0d", TU, TP, W, $bits(v));
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|TU=-9 TP=-12 W=9 bits=9"],
        &[],
    );
}
