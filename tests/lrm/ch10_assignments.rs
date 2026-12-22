//! IEEE 1800-2023 clause 10: assignment statements.
//!
//! Expectations updated for #566: `%p` prints vector members as `'h` hex,
//! a packed union's first member, `%0p` as `%p`, and no space before an
//! associative array's closing brace.

use crate::harness::{Order, check};

// §10.6.2: force/release on a bit-select or part-select of a net
#[test]
fn c10_6_2_force_net_bitselect() {
    check(
        "10.6.2_force_net_bitselect",
        include_str!("sv/10.6.2_force_net_bitselect.sv"),
        "rfb",
        Order::Exact,
        &["T|r1|w=00110001", "T|r2|w=00110000", "T|r3|w=11110000"],
        &[],
    );
}

// §10.6.2: force net bitselect same step
#[test]
fn c10_6_2_force_net_bitselect_same_step() {
    check(
        "10.6.2_force_net_bitselect_same_step",
        include_str!("sv/10.6.2_force_net_bitselect_same_step.sv"),
        "ffb2",
        Order::Exact,
        &["T|10.6.2|w=11110001"],
        &[],
    );
}

// §10.3.3, §10.4.1, §10.4.2, §10.4, §10.6.1, §10.8, ...: continuous assigns, net delays, NBA ordering, assign/deassign, force/release, patterns
#[test]
fn c10_assignments() {
    check(
        "c10_assign",
        include_str!("sv/c10_assign.sv"),
        "c10",
        Order::Exact,
        &[
            "T|10.3.3a|wd=x wn=x",
            "T|10.11|al1=6",
            "T|10.3.3b|wd=5 wn=5",
            "T|10.3.3c|wd=5",
            "T|10.3.3d|pd=0 (pulse filtered)",
            "T|10.3.3e|rf=1",
            "T|10.3.3f|rf=1",
            "T|10.3.3g|rf=0",
            "T|10.3.3h|tz=0",
            "T|10.3.3i|tz=z",
            "T|10.3.4a|sw=x WeX",
            "T|10.3.4b|sw2=1 Pu1 sw3=z HiZ",
            "T|10.4.2a|1 2",
            "T|10.4.2b|2 1",
            "T|10.4.2c|'{7, 0, 9, 0}",
            "T|10.6.1a|pv=c",
            "T|10.6.1b|pv=c",
            "T|10.6.1c|pv=2",
            "T|10.6.2a|fv=ff",
            "T|10.6.2b|fv=ff",
            "T|10.6.2c|fnet=9",
            "T|10.6.2d|fnet=9",
            "T|10.6.2e|fnet=2",
            "T|10.6.2f|fwb=00110001",
            "T|10.6.2g|fwb=00110000",
            "T|10.6.2h|fwb=11110000",
            "T|10.6.2l|fv=03",
            "T|10.6.2m|fv=04",
            "T|10.9.1a|'{5, 5, 5, 5}",
            "T|10.9.1b|'{0, 10, 0, 30}",
            "T|10.9.1c|'{8, 8, 8, 8}",
            "T|10.9.1d|'{1, 2, 3, 4}",
            "T|10.9.1e|10111111",
            "T|10.9.1f|'{'hf, 'hf}",
            "T|10.9.2|'{x:1, y:'{2, 3}}",
            "T|10.9.2b|'{x:4, y:'{4, 4}}",
            "T|10.9.1g|'{'{7, 7}, '{7, 7}}",
            "T|10.10a|'{1, 2, 3, 4, 5}",
            "T|10.10b|10",
            "T|10.10c|'{1, 1, 2}",
            "T|10.10d|0",
            "T|10.8a|11111110",
            "T|10.8b|b",
            "T|10.8c|11111000",
            "T|10.4.cmp|7",
            "T|10.4.cmp2|-4",
            "T|10.4.cmp3|10",
        ],
        &[],
    );
}

// §10.3.1, §10.3.2, §10.6.2: net declaration assignments, strengths on continuous assigns, force/release
#[test]
fn c10_assignments_more() {
    check(
        "c10_more",
        include_str!("sv/c10_more.sv"),
        "c10x",
        Order::Exact,
        &[
            "T|10.3.2|cv=4",
            "T|10.3.4c|w1=1 St1 w2=x WeX w3=0 Pu0",
            "T|10.3.4d|bus=zz",
            "T|10.3.4e|bus=11",
            "T|10.3.4f|bus=00xx00xx",
            "T|10.3.4g|bus=22",
            "T|10.3.1a|wdl=x",
            "T|10.3.1b|wdl=1",
            "T|10.3.2b|cv=8 psn=17 pss=17 split=7a",
            "T|10.6.2n|fw=f",
            "T|10.6.2o|fw=1",
            "T|10.6.2p|cv=0",
            "T|10.6.2q|cv=2",
            "T|10.6.2r|55",
            "T|10.6.2s|55",
        ],
        &[],
    );
}

/// §10.9.1: a continuous array assignment uses a matching type key before
/// the default. A different element type of the same shape uses the default.
#[test]
fn continuous_array_pattern_prefers_matching_type_key() {
    check(
        "continuous_array_type_key_precedence",
        r#"
module top;
    typedef int row_t[2];
    typedef logic [7:0] byte_row_t[2];
    row_t matching[2], unrelated[2];
    assign matching = '{row_t:'{7, 8}, default:0};
    assign unrelated = '{byte_row_t:'{7, 8}, default:0};
    initial begin
        #1;
        $display("T|matching=%0d %0d %0d %0d", matching[0][0], matching[0][1], matching[1][0], matching[1][1]);
        $display("T|other=%0d %0d %0d %0d", unrelated[0][0], unrelated[0][1], unrelated[1][0], unrelated[1][1]);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|matching=7 8 7 8", "T|other=0 0 0 0"],
        &[],
    );
}

#[test]
fn unpacked_concat_converts_each_typed_operand_element() {
    check(
        "unpacked_concat_element_conversion",
        r#"
module top;
    typedef bit [3:0] unsigned_row_t[2];
    typedef logic signed [3:0] signed_row_t[2];
    typedef bit [3:0] nibble_t;
    typedef nibble_t [1:0] byte_t;
    typedef byte_t byte_row_t[2];
    logic [7:0] a = 17;
    int dst[4];
    int packed_alias[2];
    assign dst = {unsigned_row_t'{31, a}, signed_row_t'{default: 15}};
    assign packed_alias = {byte_row_t'{255, 173}};
    initial begin
        #1;
        $display("T|dst=%0d %0d %0d %0d", dst[0], dst[1], dst[2], dst[3]);
        $display("T|alias=%0d %0d", packed_alias[0], packed_alias[1]);
        a = 18;
        #1;
        $display("T|dst=%0d %0d %0d %0d", dst[0], dst[1], dst[2], dst[3]);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|dst=15 1 -1 -1", "T|alias=255 173", "T|dst=15 2 -1 -1"],
        &[],
    );
}

/// §10.6.2 and §11.4.2, #2001 and #2005.
#[test]
fn force_concat_refresh_and_indexed_postincrement() {
    check(
        "force_concat_refresh_and_indexed_postincrement",
        r#"
module tb;
  logic [7:0] hi, lo, src;
  int x[4] = '{10, 20, 30, 40};
  int i;
  int y;
  initial begin
    src = 1;
    force {hi, lo} = src << 8;
    #1;
    $display("T|force=%h%h", hi, lo);
    src = 2;
    #1;
    $display("T|refresh=%h%h", hi, lo);
    y = x[i++]++;
    $display("T|assignment=%0d i=%0d x=%0d,%0d,%0d", y, i, x[0], x[1], x[2]);
    $display("T|argument=%0d", x[i++]++);
    $display("T|after i=%0d x=%0d,%0d,%0d", i, x[0], x[1], x[2]);
    $finish;
  end
endmodule
"#,
        "tb",
        Order::Exact,
        &[
            "T|force=0100",
            "T|refresh=0200",
            "T|assignment=10 i=1 x=11,20,30",
            "T|argument=20",
            "T|after i=2 x=11,21,30",
        ],
        &[],
    );
}

/// §11.4.2, #2005: clock-generator detection must leave the index untouched
/// before the assignment runs in Active, even in a two-statement initial.
#[test]
fn indexed_postincrement_in_two_statement_initial() {
    check(
        "indexed_postincrement_in_two_statement_initial",
        r#"
module top;
  int x[4] = '{10, 20, 30, 40};
  int i = 0;
  int y;
  initial begin
    y = x[i++]++;
    $display("T|y=%0d i=%0d x=%0d %0d %0d", y, i, x[0], x[1], x[2]);
  end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|y=10 i=1 x=11 20 30"],
        &[],
    );
}

/// §10.3.3, §3.14.3, §9.4.1: continuous assignments whose delay is a
/// variable. A real delay rounds to its own module's precision, a pulse
/// shorter than the delay is swallowed, a new delay value applies from the
/// next change of the right-hand side, an x delay is zero, a real drives an
/// integral net rounded, and bit- and part-select targets each take their
/// own delay. A select's literal index keeps its own width and sign
/// (§11.5.1, §5.7.1): `2'sb11` is -1 and `2'd5` is 1. Expected lines are
/// Icarus 13's.
#[test]
fn continuous_assign_runtime_delays() {
    check(
        "10.3.3_runtime_delay",
        include_str!("sv/10.3.3_runtime_delay.sv"),
        "rtd",
        Order::Exact,
        &[
            "T|prec|a|yc=1 yf=0",
            "T|prec|b|yc=1 yf=1",
            "T|inertial|a|yp=0 yh=0",
            "T|inertial|b|yp=0 yh=1",
            "T|inertial|c|yp=1 yh=1",
            "T|newdelay|a|yq=0",
            "T|newdelay|b|yq=1",
            "T|newdelay|c|yq=1",
            "T|newdelay|d|yq=0",
            "T|xdelay|yr=1",
            "T|vector|a|yv=01",
            "T|vector|b|yv=06",
            "T|real|a|yrr=1",
            "T|real|b|yrr=4",
            "T|slice|a|sv=1zzz01z0 rv=0_10",
            "T|slice|b|sv=0zzz01z1 rv=1_10",
            "T|slice|c|sv=0zzz10z1 rv=1_01",
            "T|slice|d|sv=0zzz10z1 rv=1_01",
            "T|slice|e|sv=1zzz10z0 rv=0_01",
            "T|lit|a|nb=zzzzzzzz0zzz ni=zzzzzzzzz01z nd=zzzzzz10zzzz nr=zzzzzz010zzz",
            "T|lit|b|nb=zzzzzzzz0zzz ni=zzzzzzzzz01z nd=zzzzzz10zzzz nr=zzzzzz010zzz",
            "T|lit|c|nb=zzzzzzzz1zzz ni=zzzzzzzzz10z nd=zzzzzz01zzzz nr=zzzzzz101zzz",
        ],
        &[],
    );
}
