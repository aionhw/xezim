//! `$monitor` (LRM §21.2.3) beside a large unpacked array must not make
//! every time slot cost O(design): the slot-end monitor check used to
//! mirror the whole signal table (all 65,536 array elements included)
//! into the name-keyed signal copy whenever anything had been written,
//! so this design ran ~1000x slower with the `$monitor` than without.
//! Argument evaluation reads the signal table directly, so no per-slot
//! mirror sync is needed. Ratio-bounded against the same design without
//! `$monitor` so the guard holds in both debug and release profiles.

use std::time::Instant;
use xezim::simulate;

fn design(monitor: bool) -> String {
    format!(
        r#"
module m;
  bit clk;
  logic [15:0] addr;
  logic [15:0] testmem [65535:0];
  initial begin
    {}
    clk = 0;
    addr = 0;
    repeat (400) begin
      #10 clk = ~clk;
      if (!clk) addr = addr + 1;
    end
    #10;
    $display("DONE addr=%0d mem0=%h", addr, testmem[0]);
    $finish;
  end
  always @(posedge clk) testmem[addr] = 16'h1234;
endmodule
"#,
        if monitor {
            "$monitor(\"addr %h\", addr);"
        } else {
            ""
        }
    )
}

#[test]
fn monitor_beside_large_array_is_not_design_sized_per_slot() {
    let start = Instant::now();
    let plain = simulate(&design(false), 100_000).expect("plain simulate failed");
    let plain_elapsed = start.elapsed();
    assert!(
        plain
            .output
            .iter()
            .any(|o| o.message.contains("DONE addr=200 mem0=1234")),
        "plain design answer wrong: {:?}",
        plain.output.iter().map(|o| &o.message).collect::<Vec<_>>()
    );

    let start = Instant::now();
    let monitored = simulate(&design(true), 100_000).expect("monitored simulate failed");
    let monitored_elapsed = start.elapsed();
    // Arm print + one reprint per addr change (200 increments).
    let lines = monitored
        .output
        .iter()
        .filter(|o| o.message.starts_with("addr "))
        .count();
    assert_eq!(lines, 201, "expected arm + 200 $monitor lines, got {lines}");
    let values: Vec<&str> = monitored
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("addr "))
        .collect();
    assert_eq!(values.first(), Some(&"addr 0000"), "arm print stale: {values:?}");
    assert_eq!(values.last(), Some(&"addr 00c8"), "last print stale: {values:?}");
    assert!(
        monitored
            .output
            .iter()
            .any(|o| o.message.contains("DONE addr=200 mem0=1234")),
        "monitored design answer wrong"
    );
    assert!(
        monitored_elapsed < plain_elapsed * 10 + std::time::Duration::from_secs(2),
        "$monitor made the design design-sized per slot: monitored {monitored_elapsed:?} \
         vs plain {plain_elapsed:?}"
    );
}

/// The slot-end check evaluates arguments against the signal table
/// directly (no per-slot mirror sync), so every argument shape must still
/// see current values: array element, hierarchical reference, function
/// call reading a signal, queue element, whole-array/struct `%p`,
/// package variable, virtual-interface member and generate-scope name.
#[test]
fn monitor_args_read_current_values_without_mirror_sync() {
    let src = r#"
package p; int pv; endpackage
interface iface; int iv; endinterface
module sub; int v; initial v = 1; endmodule
module m;
  sub u();
  iface itf();
  virtual iface vif;
  int a;
  int mem[3];
  int q[$];
  typedef struct { int x; int y; } pair_t;
  pair_t pr;
  generate for (genvar g = 0; g < 1; g++) begin : gen int gv; end endgenerate
  function int geta(); return a; endfunction
  initial begin
    vif = itf;
    a = 0; mem = '{1, 2, 3}; q.push_back(3);
    pr = '{10, 20}; p::pv = 5; itf.iv = 6; gen[0].gv = 7;
    $monitor("a=%0d mem=%p uv=%0d geta=%0d q0=%0d pr=%p pv=%0d iv=%0d gv=%0d",
             a, mem, u.v, geta(), q[0], pr, p::pv, vif.iv, gen[0].gv);
    #10 a = 1; mem[1] = 22; u.v = 2; q[0] = 4;
        pr.y = 21; p::pv = 55; itf.iv = 66; gen[0].gv = 77;
    #10 $finish;
  end
endmodule
"#;
    let sim = simulate(src, 1000).expect("simulate failed");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("a="))
        .collect();
    assert_eq!(
        lines,
        vec![
            "a=0 mem='{1, 2, 3} uv=1 geta=0 q0=3 pr='{x:10, y:20} pv=5 iv=6 gv=7",
            "a=1 mem='{1, 22, 3} uv=2 geta=1 q0=4 pr='{x:10, y:21} pv=55 iv=66 gv=77",
        ],
        "monitor arguments must read current values without the mirror sync"
    );
}
