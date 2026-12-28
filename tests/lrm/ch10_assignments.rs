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

/// §10.9/§11.3: an unpacked-array typedef (`logic[3:0] quad_t [2]`) resolves
/// to the element IntegerVector, so its assignment pattern count is the number
/// of unpacked ROWS (2), not the packed vector width (4). The pattern is
/// accepted, and case equality over the unpacked arrays compares element-wise.
#[test]
fn unpacked_array_typedef_pattern_count_ok() {
    check(
        "unpacked_array_typedef_pattern_count",
        r#"
module top;
    typedef logic [3:0] quad_t [2];
    quad_t q1 = '{4'b000x, 4'b1111};
    quad_t q2 = '{4'b000x, 4'b1111};
    quad_t q3 = '{4'b0000, 4'b1111};
    logic m, d;
    initial begin
        m = (q1 === q2);
        d = (q1 !== q3);
        $display("T|%b %b", m, d);
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|1 1"],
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

/// §10.6.2: a `release` re-establishes the continuous assigns that drive the
/// released bits when their targets select below a member of a packed
/// structure: an element of a member, a member of that element, bits and
/// parts of a member, a member of an element of a packed or an unpacked
/// array, and the same on a net. The lines are Verilator 5.046's.
#[test]
fn release_reestablishes_assigns_that_select_below_a_member() {
    check(
        "release_member_select_assigns",
        r#"
typedef struct packed { logic [3:0] a; logic [3:0] b; } e_t;
typedef struct packed { e_t [1:0] R; logic [3:0] q; } s_t;
module top;
  logic [3:0] x = 4'h1, y = 4'h2, z = 4'h3;
  s_t n, m;
  e_t [1:0] pa;
  e_t ua [2];
  wire s_t wn;
  // Targets that select below a member: an element of a member, a member of
  // that element, bits and parts of a member, a member of an element of a
  // packed and of an unpacked array, and the same on a net. Every bit is
  // driven.
  assign n.R[1] = {x, y};
  assign n.R[0].a = z;
  assign n.R[0].b = x;
  assign n.q = y;
  assign m.R = {x, y, z, x};
  assign m.q[3] = 1'b1;
  assign m.q[2] = 1'b0;
  assign m.q[1:0] = y[1:0];
  assign pa[1].a = x;
  assign pa[1].b = y;
  assign pa[0] = {z, x};
  assign ua[1].a = y;
  assign ua[1].b = z;
  assign ua[0] = {x, y};
  assign wn.R[1] = {z, z};
  assign wn.R[0].a = x;
  assign wn.R[0].b = y;
  assign wn.q = z;
  task show(input int t);
    $display("T|%0d n=%h m=%h pa=%h ua=%h%h wn=%h", t, n, m, pa, ua[1], ua[0], wn);
  endtask
  initial begin
    #1 show(1);
    force n = '0; force m = '0; force pa = '0; force ua[1] = '0; force wn = '0;
    #1 show(2);
    release n; release m; release pa; release ua[1]; release wn;
    #1 show(3);
    force n.R[1] = 8'hff; force n.R[0].a = 4'hf; force m.q = 4'h0; force pa[1].a = 4'hf;
    force ua[1].a = 4'hf; force wn.R[0].a = 4'hf;
    #1 show(4);
    x = 4'h9; y = 4'ha; z = 4'hb;
    #1 show(5);
    release n.R[1]; release n.R[0].a; release m.q; release pa[1].a; release ua[1].a;
    release wn.R[0].a;
    #1 show(6);
    $finish;
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|1 n=12312 m=1231a pa=1231 ua=2312 wn=33123",
            "T|2 n=00000 m=00000 pa=0000 ua=0012 wn=00000",
            "T|3 n=12312 m=1231a pa=1231 ua=2312 wn=33123",
            "T|4 n=fff12 m=12310 pa=f231 ua=f312 wn=33f23",
            "T|5 n=fff9a m=9ab90 pa=fab9 ua=fb9a wn=bbfab",
            "T|6 n=9ab9a m=9ab9a pa=9ab9 ua=ab9a wn=bb9ab",
        ],
        &[],
    );
}

/// §10.6.2: the same for concatenations of members, members of unpacked
/// structures, interface members, output port actuals, gate outputs, a
/// two-dimensional array and a structure inside an instance. The lines are
/// Verilator 5.046's.
#[test]
fn release_reestablishes_every_form_of_member_select_driver() {
    check(
        "release_member_select_forms",
        r#"
typedef struct packed { logic [3:0] a; logic [3:0] b; } e_t;
typedef struct packed { e_t [1:0] R; logic [3:0] q; } s_t;
typedef struct { s_t p; int n; } us_t;
interface ifc; s_t s; endinterface
module drv(ifc i, input logic [3:0] p);
  assign i.s.R[1].a = p;
  assign i.s.R[1].b = p + 4'h1;
  assign i.s.R[0] = {p, p};
  assign i.s.q[3:2] = p[1:0];
  assign i.s.q[1:0] = p[3:2];
endmodule
module sub(input logic [3:0] p);
  s_t l;
  assign l.R[1].a = p;
  assign l.R[1].b = ~p;
  assign l.R[0] = {p, p};
  assign l.q = 4'h5;
endmodule
module leaf(input logic [3:0] p, output logic [3:0] o, output e_t oe);
  assign o = p;
  assign oe.a = ~p;
  assign oe.b = p;
endmodule
module top;
  logic [3:0] x = 4'h1, y = 4'h2, z = 4'h3;
  s_t c, d, h, g;
  us_t w;
  us_t wa [2];
  s_t [1:0] po;
  e_t u2 [2][3];
  ifc i0();
  drv dr(.i(i0), .p(x));
  sub s0(.p(x));
  assign u2[1][2].a = x;
  assign u2[1][2].b = y;
  // concatenations of members and of selects below a member
  assign {c.R, c.q} = {x, y, z, x, y};
  assign {d.R[1].a, d.R[1].b, d.R[0]} = {z, y, x, x};
  assign {d.q[3:2], d.q[1:0]} = z;
  // unpacked structure leaves
  assign w.p.R[1] = {x, y};
  assign w.p.R[0].a = x;
  assign w.p.R[0].b = z;
  assign w.p.q = y;
  assign wa[1].p.R[1] = {z, y};
  assign wa[1].p.R[0] = {x, y};
  assign wa[1].p.q[3:0] = x;
  // output port actuals
  leaf l0(.p(x), .o(h.R[1].a), .oe(h.R[0]));
  leaf l1(.p(y), .o(h.R[1].b), .oe());
  assign h.q = 4'h7;
  leaf l2(.p(z), .o(po[1].q), .oe(po[1].R[1]));
  assign po[1].R[0] = {y, x};
  assign po[0] = '1;
  // generate loop and gate outputs
  for (genvar k = 0; k < 2; k++) begin : gl
    assign g.R[k].a = x + k;
    assign g.R[k].b = y + k;
  end
  for (genvar k = 0; k < 4; k++) begin : gb
    buf (g.q[k], z[k]);
  end
  task show(input int t);
    $display("T|%0d c=%h d=%h w=%h wa=%h i=%h h=%h po=%h g=%h u2=%h l=%h", t, c, d, w.p, wa[1].p, i0.s, h, po, g,
      u2[1][2], s0.l);
  endtask
  initial begin
    #1 show(1);
    force c = '0; force d = '0; force w.p = '0; force wa[1].p = '0; force i0.s = '0;
    force h = '0; force po = '0; force g = '0; force u2[1][2] = '0; force s0.l = '0;
    #1 show(2);
    release c; release d; release w.p; release wa[1].p; release i0.s;
    release h; release po; release g; release u2[1][2]; release s0.l;
    #1 show(3);
    x = 4'h9; y = 4'ha; z = 4'hb;
    #1 show(4);
    $finish;
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|1 c=12312 d=32113 w=12132 wa=32121 i=12114 h=12e17 po=c3213fffff g=23123 u2=12 l=1e115",
            "T|2 c=00000 d=00000 w=00000 wa=00000 i=00000 h=00000 po=0000000000 g=00000 u2=00 l=00000",
            "T|3 c=12312 d=32113 w=12132 wa=32121 i=12114 h=12e17 po=c3213fffff g=23123 u2=12 l=1e115",
            "T|4 c=9ab9a d=ba99b w=9a9ba wa=ba9a9 i=9a996 h=9a697 po=4ba9bfffff g=ab9ab u2=9a l=96995",
        ],
        &[],
    );
}

/// §10.3.3, §10.6.2: the same for delayed assigns to parts of a net, which
/// was left at `z` after the release. The lines are Verilator 5.046's.
#[test]
fn release_reestablishes_delayed_assigns_to_member_selects_of_a_net() {
    check(
        "release_delayed_member_select",
        r#"
typedef struct packed { logic [3:0] a; logic [3:0] b; } e_t;
typedef struct packed { e_t [1:0] R; logic [3:0] q; } s_t;
module top;
  logic [3:0] x = 4'h1, y = 4'h2;
  wire s_t n;
  wire s_t m;
  assign #1 n.R[1].a = x;
  assign #(1,2) n.R[1].b = y;
  assign #1 n.R[0] = {x, y};
  assign #1 n.q[3:0] = y;
  assign m.R = 16'h1234;
  assign m.q = x;
  initial begin
    #5 $display("T|1 n=%h m=%h", n, m);
    force n = '0; force m.R[1] = 8'h0;
    #5 $display("T|2 n=%h m=%h", n, m);
    release n; release m.R[1];
    #5 $display("T|3 n=%h m=%h", n, m);
    x = 4'h9; y = 4'ha;
    #5 $display("T|4 n=%h m=%h", n, m);
    $finish;
  end
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|1 n=12122 m=12341",
            "T|2 n=00000 m=00341",
            "T|3 n=12122 m=12341",
            "T|4 n=9a9aa m=12349",
        ],
        &[],
    );
}
