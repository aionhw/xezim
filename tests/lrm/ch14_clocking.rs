//! IEEE 1800-2023 clause 14: clocking blocks.

use crate::harness::{Order, check};

// §14.10: clocking block events
#[test]
fn c14_10_clocking_block_events() {
    check(
        "c14_more",
        include_str!("sv/c14_more.sv"),
        "c14x",
        Order::Exact,
        &[
            "T|14.9a|t=15 req=11 gnt_sampled=01",
            "T|14.9b|t=27 bidir=5a cb.bidir=5a",
            "T|14.16.2|tgt=02",
            "T|14.10|cb3.ev_sig changed t=65 val=3",
        ],
        &[],
    );
}

// §14.14, §6.24.2: global clocking, $cast on enums
#[test]
fn c14_14_global_clocking_and_6_24_2_cast() {
    check(
        "c_left",
        include_str!("sv/c_left.sv"),
        "cleft",
        Order::Exact,
        &["T|20.11|fails=1", "T|6.24.2d|e=B", "T|14.14|gcnt=3"],
        &[],
    );
}

// §14.16.2: Driving an inout clockvar that is a net inside an interface
#[test]
fn c14_16_clocking_inout_iface_net() {
    check(
        "14.16_clocking_inout_iface_net",
        include_str!("sv/14.16_clocking_inout_iface_net.sv"),
        "rvd",
        Order::Exact,
        &["T|r1|t=8 req=11 bidir=5a", "T|r2|t=18 bidir=77"],
        &[],
    );
}

// §14.3, §14.5: clockvars bound to expressions in interface instances
#[test]
fn c14_5_clocking_expr_iface() {
    check(
        "14.5_clocking_expr_iface",
        include_str!("sv/14.5_clocking_expr_iface.sv"),
        "top",
        Order::Exact,
        &["T|q|u1=1 u2=0", "T|d|u1=1 u2=0"],
        &[],
    );
}

// §14.5, §14.13: a clocking input bound to an expression samples the value
// the expression takes from its operands' samples: arithmetic, a
// concatenation with a select, signed, wide, X, conditional and comparison
// roots, at #1step, #0 and #2 skews, at the expression's width, and
// `@(cb.sum)` fires on a changed sample; a same-named outer variable is
// not sampled instead.
#[test]
fn c14_5_clockvar_expression_binding() {
    check(
        "14.5_clockvar_expression_binding",
        include_str!("sv/14.5_clockvar_expression_binding.sv"),
        "c145e",
        Order::Exact,
        &[
            "T|ev|t=5 sum=4",
            "T|a|sum=4 ins=2d7 cat=00110 s0=13 s2=23",
            "T|b|ng=4 sgx=-2 wide=00000000000000000000 xx=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx cnd=5 un=a red=0",
            "T|c|bits sum=32 ins=11 cat=5",
            "T|ev|t=15 sum=8",
            "T|d|t=16 sum=8 s0=18 s2=23",
        ],
        &[],
    );
}

// §14.5: an input bound to an expression with a unary root samples it.
// (Expected values from §11.4; the reference simulator does not parse a
// unary root here.)
#[test]
fn c14_5_clockvar_expression_unary_root() {
    check(
        "14.5_clockvar_expression_unary",
        include_str!("sv/14.5_clockvar_expression_unary.sv"),
        "c145u",
        Order::Exact,
        &["T|u|un=a red=0 ng=4"],
        &[],
    );
}

// §14.4: Output skew (default output #2)
#[test]
fn c14_16_clocking_output_skew() {
    check(
        "14.16_clocking_output_skew",
        include_str!("sv/14.16_clocking_output_skew.sv"),
        "rcb",
        Order::Exact,
        &[
            "T|r1|t=5000 cb.d=0 cb.dl=0 d=1",
            "T|r1|t=15000 cb.d=1 cb.dl=1 d=2",
            "T|r1|t=25000 cb.d=2 cb.dl=2 d=3",
            "T|r1|t=35000 cb.d=3 cb.dl=3 d=4",
            "T|r2|t=45000 cb.d=3 d=4",
            "T|r2|t=55000 cb.d=4 d=5",
            "T|r3|t=56000 dout=xx",
            "T|r4|t=58000 dout=ab",
        ],
        &[],
    );
}

// §14.5: a clockvar bound to a part-select samples and drives that slice
#[test]
fn c14_5_clockvar_slice_binding() {
    check(
        "14.5_clockvar_slice_binding",
        include_str!("sv/14.5_clockvar_slice_binding.sv"),
        "c145s",
        Order::Exact,
        &[
            "T|14.5|in a=a hi=5",
            "T|14.5|out o_drv=09",
            "T|14.5|out2 o_drv=c9",
            "T|14.5|stale a=a",
            "T|14.5|fresh a=3 hi=c",
        ],
        &[],
    );
}

// §14.4, §14.16: the output skew of a renamed clockvar applies to drives
// issued between clocking events
#[test]
fn c14_4_renamed_clockvar_output_skew() {
    check(
        "14.4_renamed_clockvar_output_skew",
        include_str!("sv/14.4_renamed_clockvar_output_skew.sv"),
        "c144r",
        Order::Exact,
        &["T|14.4|q t=17", "T|14.4|r t=28"],
        &[],
    );
}

// §14.3: clocking block inout signals
#[test]
fn c14_3_clocking_inout_signals() {
    check(
        "r_cbinout",
        include_str!("sv/r_cbinout.sv"),
        "rci",
        Order::Exact,
        &[
            "T|r1|t=5 cb.gnt=0 gnt=1",
            "T|r2|t=8 bidir=5a",
            "T|r3|t=15 cb.bidir=5a",
        ],
        &[],
    );
}

// §14.4, §14.13: Input and output skews: input sampling (#1step, #N)
#[test]
fn c14_4_clocking_input_sampling() {
    check(
        "14.4_clocking_input_sampling",
        include_str!("sv/14.4_clocking_input_sampling.sv"),
        "rcb",
        Order::Exact,
        &[
            "T|r1|t=5000 cb.d=0 cb.dl=0 d=1",
            "T|r1|t=15000 cb.d=1 cb.dl=1 d=2",
            "T|r1|t=25000 cb.d=2 cb.dl=2 d=3",
            "T|r1|t=35000 cb.d=3 cb.dl=3 d=4",
            "T|r2|t=45000 cb.d=3 d=4",
            "T|r2|t=55000 cb.d=4 d=5",
            "T|r3|t=56000 dout=xx",
            "T|r4|t=58000 dout=ab",
        ],
        &[],
    );
}

// §14.13, §7.2: a member of a packed-struct clocking input (`cb.s.v`,
// `vif.cb.s.n.hi`, `cb.r.v` on a renamed clockvar, `cb.s.d[7]`) reads that
// member of the clockvar's sample, x before the first clocking event
#[test]
fn c14_13_clocking_read_struct_member() {
    check(
        "14.13_clocking_read_struct_member",
        include_str!("sv/14.13_clocking_read_struct_member.sv"),
        "c1413m",
        Order::Exact,
        &[
            "T|14.13|before v=x d=xx",
            "T|14.13|module v=1 d=a0 hi=9 d7=1 r.lo=7 w.v=1",
            "T|14.13|task v=1 d=a0 hi=9 k=-3",
            "T|14.13|class v=1 d=a1 hi=9 d7=1 r.v=1 r.lo=7 w.d=3c",
        ],
        &[],
    );
}

// §14.13, §7.2, §9.4.2: an event control on a member of a packed-struct
// clocking input (`@(cb.s.a)`, `@(vif.cb.s.n.hi)`, `@(posedge cb.s.b)`) waits
// for that member's sampled value to change, instead of returning at once
#[test]
fn c14_13_clocking_event_struct_member() {
    check(
        "14.13_clocking_event_struct_member",
        include_str!("sv/14.13_clocking_event_struct_member.sv"),
        "c1413e",
        Order::Exact,
        &[
            "T|14.13|t=16 y=1 z=1 dd=0",
            "T|14.13|t=47 y=0 z=0 dd=3",
            "T|14.13|class a=4 posedge b=2 n.hi=2 d[0]=2 a iff b=2",
            "T|14.13|module a=4 posedge b=2 negedge b=2 d[1:0]=2",
        ],
        &[],
    );
}

// §14.3, §14.4, §14.11, §14.12, §14.16: clocking blocks: skews, cycle delays, default clocking, ## drives
#[test]
fn c14_clocking_blocks() {
    check(
        "c14_clk",
        include_str!("sv/c14_clk.sv"),
        "c14",
        Order::Exact,
        &[
            "T|14.13a|t=5000 cb.d=0 d=1",
            "T|14.13b|t=15000 cb.d=1 d=2 cb.dl=1",
            "T|14.16a|t=15000 dout=xx",
            "T|14.16b|t=16000 dout=xx",
            "T|14.16c|t=18000 dout=ab",
            "T|14.11a|t=35000",
            "T|14.11b|t=35000",
            "T|14.16d|t=35000 dout=ab",
            "T|14.16e|t=45000 dout=ab",
            "T|14.16f|t=58000 dout=cd",
            "T|14.4|t=60000 d0=6 d=6",
            "T|14.12|t=65000 dcb.d=6",
            "T|14.13c|t=95000 n=3",
            "T|14.16g|t=108000 dout=11",
        ],
        &[],
    );
}

// §14.3, §14.4: an edge output skew drives on that edge of the clock after the
// clocking event.
#[test]
fn c14_4_clocking_edge_output_skew() {
    check(
        "c14_edge_skew",
        include_str!("sv/c14_edge_skew.sv"),
        "c14e",
        Order::Exact,
        &[
            "T|edge|t=14000 u=0 d=0",
            "T|edge|t=18000 u=0 d=1",
            "T|edge|uz rose t=20000",
            "T|edge|t=21000 u=1 d=1",
        ],
        &[],
    );
}

// §14.16: drives at, after `##1`, and between clocking events through a
// negedge skew, a renamed posedge-skew output and a two-state output.
#[test]
fn c14_16_clocking_negedge_skew_timing() {
    check(
        "c14_negedge_timing",
        include_str!("sv/c14_negedge_timing.sv"),
        "c14nt",
        Order::Multiset,
        &[
            "T|chg|t=20000 u=1",
            "T|chg|t=30000 w=1",
            "T|chg|t=30000 v=1",
            "T|chg|t=35000 qn=1",
            "T|chg|t=25000 b=0",
        ],
        &[],
    );
}

// §14.16 / §14.16.2: a between-event drive and the next event's drive mature
// together and the last one wins.
#[test]
fn c14_16_2_clocking_offedge_negedge_last_wins() {
    check(
        "c14_offedge_negedge",
        include_str!("sv/c14_offedge_negedge.sv"),
        "c14on",
        Order::Exact,
        &[
            "T|pos|t=5000 branch=0",
            "T|pos|t=15000 branch=0",
            "T|pos|t=25000 branch=0",
            "T|pos|t=35000 branch=0",
        ],
        &[],
    );
}

// §14.16.2: of two drives maturing together, only the last reaches the
// output, so a 1-then-0 pair never wakes the output's waiters. Held,
// `##1`-matured and `#0`-skew drives alike.
#[test]
fn c14_16_2_clocking_last_wins_no_glitch() {
    check(
        "c14_lastwins_glitch",
        include_str!("sv/c14_lastwins_glitch.sv"),
        "c14lg",
        Order::Multiset,
        &["T|end a=0 b=0 c=0 d=0"],
        &[],
    );
}

// §14.16.2: of two select drives of the same bits maturing together, only
// the last reaches the output, so a 1-then-0 pair never wakes the output's
// waiters; the same value twice changes the bits once.
#[test]
fn c14_16_2_clocking_select_last_wins_no_glitch() {
    check(
        "c14_select_lastwins_glitch",
        include_str!("sv/c14_select_lastwins_glitch.sv"),
        "c14slg",
        Order::Exact,
        &["T|g|t=7000 g=0100", "T|end e=0000 f=0000 g=0100 h=0"],
        &[],
    );
}

// §14.16.2: a whole drive replaces a select of the same output issued
// before it in the same cycle, at the clocking event, between events, and
// from a class task.
#[test]
fn c14_16_2_clocking_select_then_whole_drive() {
    check(
        "c14_select_then_whole",
        include_str!("sv/c14_select_then_whole.sv"),
        "c14sw",
        Order::Exact,
        &[
            "T|a|t=7000 a=1010",
            "T|b|t=17000 b=1010",
            "T|c|t=27000 c=1010",
        ],
        &[],
    );
}

// §14.16.2: select and whole drives of one output that mature together take
// effect in issue order, and the output changes once, at a `#0` skew (at
// the clocking event and between events), at a `#2` skew, and for `##1`
// drives.
#[test]
fn c14_16_2_clocking_drive_order_across_skews() {
    check(
        "c14_drive_order_skews",
        include_str!("sv/c14_drive_order_skews.sv"),
        "c14do",
        Order::Multiset,
        &[
            "T|za|t=5000 za=1010",
            "T|zb|t=5000 zb=1011",
            "T|yh|t=7000 yh=0011",
            "T|yg|t=7000 yg=1011",
            "T|zc|t=15000 zc=1010",
            "T|zd|t=15000 zd=1011",
            "T|ye|t=17000 ye=1011",
            "T|yf|t=17000 yf=1010",
        ],
        &[],
    );
}

// §14.4, §14.16: an edge skew applies to a selected output and to an output
// whose net another clockvar names, and edge-plus-delay drives made a cycle
// apart each reach the net.
#[test]
fn c14_4_clocking_edge_skew_select_alias_and_delay() {
    check(
        "c14_edge_select_alias",
        include_str!("sv/c14_edge_select_alias.sv"),
        "c14es",
        Order::Multiset,
        &[
            "T|chg|t=20000 q=1",
            "T|chg|t=20000 sel=01",
            "T|chg|t=25000 t=1",
            "T|chg|t=25000 w=01",
            "T|chg|t=35000 t=0",
        ],
        &[],
    );
}

/// §14.3, §14.13: clockvar names come from the declaration, even when
/// their interface ports connect to differently named signals or selects.
#[test]
fn interface_clockvar_keeps_its_name_when_an_input_port_is_remapped() {
    check(
        "clockvar_name_differs_from_actual",
        r#"
interface sampled(input logic clk, input logic [3:0] a);
    clocking cb @(posedge clk);
        input a;
    endclocking
endinterface
module top;
    logic clk = 0;
    logic [3:0] b = 0;
    logic [7:0] data = 0;
    always #5 clk = ~clk;
    sampled u (.clk(clk), .a(b));
    sampled v (.clk(clk), .a(data[7:4]));
    initial begin
        #12 b = 4'h9;
        data = 8'ha5;
        repeat (2) @(u.cb);
        $display("T|sample=%h %h", u.cb.a, v.cb.a);
        $finish;
    end
endmodule
"#,
        "top",
        Order::Exact,
        &["T|sample=9 a"],
        &[],
    );
}
// §14.16, §7.2: member drives use the bound clockvar storage and skew.
#[test]
fn c14_16_clocking_drive_struct_member() {
    check(
        "14.16_clocking_drive_struct_member",
        include_str!("sv/14.16_clocking_drive_struct_member.sv"),
        "c1416m",
        Order::Exact,
        &[
            "T|14.16|t=6 a=10003 r=10000 c=00000",
            "T|14.16|t=16 c=0c300",
            "T|14.16|t=36 b=15a00 r=18090 c=0c300",
        ],
        &[],
    );
}
