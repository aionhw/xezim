//! §4.6 / §10.4.2 (IEEE 1800-2017): nonblocking updates to one variable
//! commit in the order the scheduling statements executed. A partial NBA
//! (bit/range select) and a whole NBA to the SAME signal mature in separate
//! queues (`delayed_nba` / `delayed_nba_queue` for future-time, `nba_fast` /
//! `nba_queue` for the current slot), so the NBA region must restore the
//! schedule order when both surface in the same pass (#1872 P1 item 6).
//!
//! * a whole NBA scheduled AFTER a partial NBA wins (whole later);
//! * a partial NBA scheduled AFTER a whole NBA wins for its bit;
//! * a future-time (delayed) partial and a future-time whole maturing the
//!   same instant commit in schedule order;
//! * a matured delayed partial scheduled in an earlier slot precedes this
//!   slot's freshly-scheduled whole.
//!
//! Expected lines validated byte-for-byte against the reference simulator.

use super::assignment_runner::run;

#[test]
fn future_partial_then_whole_in_order() {
    // a[0] <= #8 1 (scheduled t=8, due t=16) then a <= #4 0 (scheduled t=12,
    // due t=16): both mature at t=16 and the later-scheduled whole wins -> a=0.
    let src = r#"
module top;
  logic [3:0] a;
  initial begin
    #8 a[0] <= #8 1'b1;
    #4 a    <= #4 4'h0;
    #16 $display("R| a=%h", a);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo1", src), vec!["a=0"]);
}

#[test]
fn whole_then_partial_in_order() {
    // a[0] <= #4 1 then a <= #4 0: the whole (scheduled first) applies, then
    // the partial merges its bit -> a=1.
    let src = r#"
module top;
  logic [3:0] a;
  initial begin
    a    <= #4 4'h0;
    a[0] <= #4 1'b1;
    #16 $display("R| a=%h", a);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo4", src), vec!["a=1"]);
}

#[test]
fn matured_delayed_partial_precedes_current_whole() {
    // b[0] <= #4 1 (scheduled t=0) and, later, #4 b <= 0 (scheduled t=4).
    // At t=4 the matured partial precedes the freshly-scheduled whole -> b=0.
    let src = r#"
module top;
  logic [3:0] b;
  initial begin
    b[0] <= #4 1'b1;
    #4 b    <= 4'h0;
    #8 $display("R| b=%h", b);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo2", src), vec!["b=0"]);
}

#[test]
fn same_slot_partial_then_whole_in_order() {
    // e[0] <= 1 then e <= 0 in the same slot: the partial goes to the queue,
    // the whole queues behind it -> e=0.
    let src = r#"
module top;
  logic [3:0] e;
  initial begin
    e[0] <= 1'b1;
    e    <= 4'h0;
    #5 $display("R| e=%h", e);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo5", src), vec!["e=0"]);
}
/// IEEE 1800-2023 §4.6 and §10.4.2. Exercise both range directions,
/// overlapping updates and X/Z bits in the same delayed NBA region.
#[test]
fn delayed_overlaps_preserve_four_state_bits_in_both_directions() {
    let src = r#"
module top;
  logic [7:0] down;
  logic [0:7] up;
  initial begin
    down <= #2 8'hff;
    up <= #2 8'hff;
    down[5:2] <= #2 4'bx0z1;
    up[2:5] <= #2 4'bx0z1;
    down[3:1] <= #2 3'b01z;
    up[4:6] <= #2 3'b01z;
    #3 $display("R| %b %b", down, up);
    down[5:2] <= #1 4'b0000;
    up[2:5] <= #1 4'b0000;
    down <= #1 8'b1z00x101;
    up <= #1 8'b1z00x101;
    #2 $display("R| %b %b", down, up);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run("delayed overlaps", src),
        ["11x001z1 11x001z1", "1z00x101 1z00x101"]
    );
}
