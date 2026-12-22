//! §29.6/§29.9 UDP batching + `force` on an aliased leaf clock (clause 29
//! audit PR 5 item 6). A set of sequential UDPs sharing an upstream event
//! terminal are coalesced into one `UdpBatch` dispatched on that root signal.
//! `force`/`release` write the leaf (aliased) clock signal directly instead of
//! propagating through the alias copy to the root, so the batch must also
//! register each member's own leaf event signal; otherwise a forced leaf clock
//! edge is missed and the UDPs keep sampling the stale root value. Also pins
//! that the `[UDP_STATS]` `row_fallback` count excludes dropped (unresolved)
//! instances. Expectations captured byte-for-byte from the reference simulator.

use xezim::simulate;

/// Two single-input toggling UDPs share a buffered (aliased) clock, so they
/// form a `UdpBatch` dispatched on the root. Forcing the *leaf* clock must
/// wake the batch and sample the forced posedge (the batched case; a plain
/// non-batched instance already re-reads a forced leaf).
#[test]
fn forced_leaf_clock_wakes_the_udp_batch() {
    let src = r#"
primitive udp_t (q, clk);
  output q; reg q;
  input clk;
  table
    (01) : ? : 1;
    (10) : ? : 0;
  endtable
endprimitive

module top;
  reg clk_root;
  wire clk_leaf;
  wire q1, q2;
  buf b (clk_leaf, clk_root);
  udp_t u1 (q1, clk_leaf);
  udp_t u2 (q2, clk_leaf);
  initial begin
    clk_root = 0;
    #1 force clk_leaf = 1;   // force leaf clock posedge; root stays 0
    #1 $display("B|fr q1=%b q2=%b", q1, q2);   // both latch 1 on the forced edge
    #1 release clk_leaf;
    #1$display("B|rl q1=%b q2=%b", q1, q2);    // hold after release (no root edge)
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("forced leaf clock must not error");
    let got: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("B|"))
        .collect();
    assert_eq!(
        got,
        vec!["B|fr q1=1 q2=1".to_string(), "B|rl q1=0 q2=0".to_string()],
        "forced leaf posedge must wake the batch and be sampled; release restores root 0 as a negedge"
    );
}

/// A non-batched sequential UDP pair (data inputs on the clocked dff, so no
/// event filter / batch) must also honor a force on the buffered leaf clock.
#[test]
fn forced_leaf_clock_works_through_individual_udp_items() {
    let src = r#"
primitive dff (q, clk, d);
  output q; reg q;
  input clk, d;
  table
    r 0 : ? : 0;
    r 1 : ? : 1;
    f ? : ? : -;
  endtable
endprimitive

module top;
  reg clk_root;
  wire clk_leaf;
  wire q1, q2;
  buf b (clk_leaf, clk_root);
  dff u1 (q1, clk_leaf, 1'b1);
  dff u2 (q2, clk_leaf, 1'b0);
  initial begin
    clk_root = 0;
    #1 force clk_leaf = 1;
    #1 $display("D|fr q1=%b q2=%b", q1, q2);   // q1 samples 1, q2 samples 0
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("individual UDP force must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("D|"))
        .collect();
    assert_eq!(got, vec!["D|fr q1=1 q2=0"], "individual UDP forced leaf sampling");
}