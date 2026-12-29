//! §10.4.2 (IEEE 1800-2017): a nonblocking assignment (NBA) carries a
//! partial bit-mask so that §10.4.2 "last NBA of the time step / commit in
//! the NBA region" holds for every shape:
//!
//! * a same-region blocking write AFTER an NBA does not clobber it (#1872
//!   P1 item 5, bug 1 — schedule-time elision removed);
//! * a partial NBA merged into a pending whole value does not read stale
//!   signal-table bits for the bits it does not write (bug 2 — snapshot);
//! * parallel partitions each NBA-ing a slice of the same vector coalesce
//!   without overwriting one another (bug 3);
//! * a whole-struct NBA following a partial member NBA wins for every bit
//!   (§10.4.2 last-write-wins — the whole-value merge must clear the mask);
//! * an indexed-member NBA into a looped array accumulates every member's
//!   bits in one pending entry.
//!
//! The expected lines were validated byte-for-byte against the reference
//! simulator.

use super::assignment_runner::run;

#[test]
fn nba_wins_over_same_region_blocking_write() {
    // q <= 00 then q = FF in the SAME always block. The NBA commits last
    // (§10.4.2), so q must be 00 despite the later blocking FF.
    let src = r#"
module top;
  reg clk = 0;
  always #5 clk = ~clk;
  logic [7:0] q;
  initial q = 8'h00;
  always @(posedge clk) begin
    q <= 8'h00;
    q = 8'hFF;
  end
  initial begin
    #12 $display("R| after=%h", q);
    #10 $finish;
  end
endmodule
"#;
    assert_eq!(run("elide", src), vec!["after=00"]);
}

#[test]
fn partial_nba_snapshot_keeps_other_bits() {
    // A partial NBA (v[0]) then a blocking write to OTHER bits (v[7:4]).
    // The NBA holds the pre-region bits for the bits it does not write, and
    // the blocking write lands too: v = f1, not f0 or x1.
    let src = r#"
module top;
  reg clk = 0;
  always #5 clk = ~clk;
  logic [7:0] v;
  always @(posedge clk) begin
    v[0] <= 1'b1;
    v[7:4] = 4'hF;
  end
  initial begin
    v = 8'h00;
    #12 $display("R| v=%h", v);
    #10 $finish;
  end
endmodule
"#;
    assert_eq!(run("snap", src), vec!["v=f1"]);
}

#[test]
fn parallel_partitions_nba_distinct_slices() {
    // Two parallel partitions each NBA a different slice, plus a blocking
    // write to a third slice in the same timestep. All three commit.
    let src = r#"
module top;
  reg clk = 0;
  always #5 clk = ~clk;
  logic [15:0] v;
  initial v = 16'h0000;
  always @(posedge clk) v[3:0] <= 4'hA;
  always @(posedge clk) v[7:4] <= 4'hB;
  always @(posedge clk) v[15:12] = 4'hF;
  initial begin
    #12 $display("R| v=%h", v);
    #10 $finish;
  end
endmodule
"#;
    assert_eq!(run("par", src), vec!["v=f0ba"]);
}

#[test]
fn whole_struct_nba_beats_prior_partial_member() {
    // A partial member NBA (.vld) then a whole-struct NBA in the same block:
    // §10.4.2 last-write-wins means the whole write determines EVERY bit.
    let src = r#"
module top;
  reg clk = 0;
  always #5 clk = ~clk;
  typedef struct packed {
    logic vld; logic wr; logic [39:0] addr; logic [3:0] tag;
    logic [7:0] sz; logic [5:0] len; logic [1:0] attr; logic [1:0] mode; logic hold;
  } pkt_t;
  pkt_t q;
  pkt_t PKT;
  initial begin
    PKT = 'h0;
    PKT.vld = 1'b1; PKT.wr = 1'b1; PKT.addr = 40'h000000c0de;
    PKT.tag = 4'd2; PKT.sz = 8'd2; PKT.len = 6'd0;
    PKT.attr = 2'd0; PKT.mode = 2'b01; PKT.hold = 1'b0;
  end
  always @(posedge clk) begin
    q.vld <= 1'b0;
    q <= PKT;
  end
  initial begin
    #6 $display("R| vld=%0d wr=%0d addr=%h tag=%0d", q.vld, q.wr, q.addr, q.tag);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("whole", src), vec!["vld=1 wr=1 addr=000000c0de tag=2"]);
}

#[test]
fn looped_indexed_member_nba_accumulates_all_members() {
    // index/member NBAs into a looped array must each union their bit into
    // the one pending entry for the element, so all three members land.
    let src = r#"
module top;
  reg clk = 0;
  always #5 clk = ~clk;
  typedef struct packed { logic v; logic [7:0] id; logic [31:0] d; } e_t;
  e_t arr [4];
  int unsigned cyc = 0;
  integer i;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    for (i = 0; i < 4; i++) begin
      arr[i].v  <= 1'b1;
      arr[i].id <= cyc[7:0] + i[7:0];
      arr[i].d  <= cyc * 32'd7 + i;
    end
  end
  initial begin
    repeat (10) @(posedge clk); #1;
    $display("R| O0=%08x O3=%08x ID3=%02x", arr[0].d, arr[3].d, arr[3].id);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("member_loop", src), vec!["O0=0000003f O3=00000042 ID3=0c"]);
}

/// §10.4.2. Overlapping writes cross a 64-bit boundary, replace both
/// four-state planes, and leave blocking writes outside the mask intact.
#[test]
fn partial_nba_cross_word_four_state() {
    let src = r#"
module top;
  reg clk = 0;
  logic [191:0] wide = '0;
  logic [63:0] narrow = '0;
  always @(posedge clk) begin
    wide[135:56] <= 80'h1234_5678_9abc_def0_0123;
    wide[67:60] <= 8'hxz;
    wide[191:184] <= 8'ha5;
    wide[183:136] = 48'hface_cafe_f00d;
    wide[55:0] = '1;
    narrow[63:60] <= 4'hz;
    narrow[7:0] <= 8'hx3;
    narrow[59:8] = '1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("R|%h %h", wide, narrow);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run("cross_word", src),
        vec!["a5facecafef00d123456789abcdef00xz3ffffffffffffff zfffffffffffffx3"]
    );
}
