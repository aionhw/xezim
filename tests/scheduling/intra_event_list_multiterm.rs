//! §9.4.5 / §9.4.2 — intra-assignment EVENT control, generalized form
//! (issue #1872 Part 1 item 3).
//!
//! The pre-parse rewriter (`intra_delay.rs`) used to drop intra-assignment
//! event controls that are a multi-term event list, use the `edge` (any
//! transition) keyword, or carry an `iff` guard — they kept the parser's
//! discard behavior, so the assignment never happened. They are now
//! canonicalized to a generalized list marker
//! `$__xz_intra_evl(n, rhs, N, e0,s0,i0, …)` the simulator expands into one
//! `TimingControl::Event` waiting on any of the N terms, each with its own
//! edge kind and `iff` guard.
//!
//! All expectations byte-identical to a reference simulator.

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("top.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap_or_else(|| panic!("{} not u64-able (x/z?)", n))
}

/// A multi-term event list waits on ANY of its events: here the process
/// unblocks on the first `posedge clk`, even though a second `posedge rst`
/// term is present and never fires.
#[test]
fn multiterm_list_fires_on_first_term() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic rst = 0;
  logic [7:0] a = 0;
  int fired_t;
  always #5 clk = ~clk;
  initial begin
    a = @(posedge clk or posedge rst) 8'h11;
    fired_t = $time;
    #1 $finish;
  end
endmodule
"#;
    let sim = simulate(src, 200).expect("simulate failed");
    assert_eq!(u(&sim, "a"), 0x11, "assigned from the list event");
    assert_eq!(u(&sim, "fired_t"), 5, "fires on the first posedge clk (t=5)");
}

/// `edge sig` (any transition) fires on BOTH rising and falling edges of the
/// LSB — the distinct `EdgeKind::LsbEdge` behaviour, not a level change.
#[test]
fn edge_keyword_fires_on_any_transition() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic [7:0] b = 0;
  int fired_t;
  always #3 clk = ~clk;
  initial begin
    b = @(edge clk) 8'h22;
    fired_t = $time;
    #1 $finish;
  end
endmodule
"#;
    let sim = simulate(src, 200).expect("simulate failed");
    assert_eq!(u(&sim, "b"), 0x22, "assigned on the first transition");
    // clk toggles at t=3 (0->1): that is the first edge.
    assert_eq!(u(&sim, "fired_t"), 3, "edge fires at the first transition");
}

/// A term's `iff` guard gates only that term: a posedge clk that arrives
/// while the guard is low is skipped, and the assignment lands on the edge
/// at which the guard is high.
#[test]
fn iff_guard_blocks_until_high() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic en = 0;
  logic [7:0] c = 0;
  int fired_t;
  always #3 clk = ~clk;
  initial begin
    c = @(posedge clk iff en) 8'h33;
    fired_t = $time;
    #1 $finish;
  end
  initial #4 en = 1;
endmodule
"#;
    let sim = simulate(src, 200).expect("simulate failed");
    assert_eq!(u(&sim, "c"), 0x33, "assigned once the guard is up");
    // posedge clk at t=3 came with en=0 -> skipped; t=9 posedge (en=1) fires.
    assert_eq!(u(&sim, "fired_t"), 9, "guarded edge skipped at t=3, fired at t=9");
}

/// Guarded multi-term list over a NONBLOCKING intra-assignment event: the
/// NBA captures the RHS now and updates at the guarded event, while the
/// issuing process does not block.
#[test]
fn nba_multiterm_iff_updates_at_event() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic we = 0;
  logic [7:0] d = 0;
  int not_blocked_t, post;
  always #5 clk = ~clk;
  initial begin
    d <= @(posedge clk iff we or posedge we) 8'h44;
    not_blocked_t = $time;      // t=0: the NBA must not block
    #9 post = d;
    #1 $finish;
  end
  initial #3 we = 1;            // posedge we at t=3 -> the NBA term fires
endmodule
"#;
    let sim = simulate(src, 200).expect("simulate failed");
    assert_eq!(u(&sim, "not_blocked_t"), 0, "an NBA never blocks");
    // The `posedge we` term (unguarded) fires at t=3; by t=9 d is updated.
    assert_eq!(u(&sim, "post"), 0x44, "updated at the firing event");
}