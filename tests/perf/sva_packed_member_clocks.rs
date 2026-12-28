//! §16.5, §7.2.1: a concurrent assertion clocked by a one-bit member of a
//! packed struct signal (`@(posedge clks.c0)`, or a module clock port bound
//! to `clks.c1`, as an IP's `clk_i` is bound to a clock manager's output
//! bundle) compares the member's bit at each pass of the assertion edge pass,
//! like a one-bit signal: its clock event is evaluated only when the bit moved,
//! and the member is not looked up by name at every pass. 64 checkers of three
//! asserts each (192 sites) on four struct-member clocks, next to a signal no
//! assertion reads that makes every picosecond a time slot. The failure counts
//! are the reference simulator's; the `[PROF]` counters
//! (`XEZIM_PROFILE_TIMING=1`) count the sites the pass visited and those whose
//! clock events it evaluated. The second test declares the struct in a
//! generate block, so the members are `dom[0].clks.c0` and so on.
use std::process::Command;

const DESIGN: &str = r#"
// Concurrent assertion sites clocked by one-bit members of a packed struct.
//   NSITES  checkers, each three asserts on one of four clocks (3 * NSITES sites)
//   STOP    run length in ps
// The four clocks are the members of one packed struct, as a clock manager's output bundle is.
// Half the checkers name the member in their clocking event; the other half are a module whose
// clock port is bound to the member. An unrelated signal toggles every picosecond, so every
// picosecond is a time slot, and a site has a clock event at about one slot in twenty or more.
// `bad` is high from 1000 to 1500 ps, between clock edges. Each site counts its failures: the
// first assert fails at each rising edge in that window, the second at the first rising edge
// in it, and the third at every rising edge.
`timescale 1ps/1ps
`ifndef NSITES
 `define NSITES 64
`endif
`ifndef STOP
 `define STOP 2000
`endif
typedef struct packed {
  logic c3;
  logic c2;
  logic c1;
  logic c0;
} clocks_t;

module edge_check (input logic clk_i, input logic rst, input logic en, input logic bad);
  assert property (@(posedge clk_i) disable iff (rst) !bad) else top.fails++;
  assert property (@(posedge clk_i) !$rose(bad)) else top.rises++;
  assert property (@(posedge clk_i) !en) else top.hits++;
endmodule

`define CHECK(m) \
  assert property (@(posedge clks.m) disable iff (rst) !bad) else fails++; \
  assert property (@(posedge clks.m) !$rose(bad)) else rises++; \
  assert property (@(posedge clks.m) !en) else hits++;

module top;
  localparam int N = `NSITES;
  logic quiet = 0, en = 1, rst = 0, bad = 0;
  int hits = 0, fails = 0, rises = 0;
`ifdef GEN_SCOPE
  for (genvar d = 0; d < 1; d++) begin : dom
`endif
  clocks_t clks = '0;
  initial forever #25 clks.c0 = ~clks.c0;   // rising edges at 25 + 50k, 35 + 70k,
  initial forever #35 clks.c1 = ~clks.c1;   // 45 + 90k and 55 + 110k ps
  initial forever #45 clks.c2 = ~clks.c2;
  initial forever #55 clks.c3 = ~clks.c3;
  initial forever #1  quiet = ~quiet;       // no assertion reads it
  initial begin
    #1000 bad = 1;
    #500  bad = 0;
  end

  for (genvar i = 0; i < N; i++) begin : g
    if (i % 2 == 0) begin : named
      if (i % 4 == 0) begin : k `CHECK(c0) end
      else begin : k `CHECK(c2) end
    end else begin : port
      if (i % 4 == 1) begin : k edge_check u (.clk_i(clks.c1), .rst, .en, .bad); end
      else begin : k edge_check u (.clk_i(clks.c3), .rst, .en, .bad); end
    end
  end
`ifdef GEN_SCOPE
  end
`endif

  initial begin
    #`STOP;
    $display("T| hits=%0d fails=%0d rises=%0d", hits, fails, rises);
    $finish;
  end
endmodule
"#;

#[test]
fn packed_member_clock_sites_cost_a_comparison_per_pass() {
    check_member_clock_sites(DESIGN, "module");
}

#[test]
fn generate_scoped_member_clock_sites_cost_a_comparison_per_pass() {
    check_member_clock_sites(&format!("`define GEN_SCOPE\n{DESIGN}"), "generate");
}

fn check_member_clock_sites(design: &str, tag: &str) {
    let dir =
        std::env::temp_dir().join(format!("xezim_sva_member_clk_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    assert!(text.contains("T| hits=1744 fails=448 rises=64"), "{text}");
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] sva_site_visits="))
        .unwrap_or_else(|| panic!("missing the edge pass counters:\n{text}"));
    let count = |key: &str| -> u64 {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(key))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("missing {key} in {line}"))
    };
    let visits = count("sva_site_visits=");
    let events = count("sva_event_evals=");
    // A member clock moves at one slot in 25 to 55 for each site: of the 192
    // sites' 2,000 time slots, fewer than one in ten has a clock event, and
    // the edge pass visits only the sites whose member bit moved.
    assert!(
        events * 10 <= 192 * 2000,
        "{events} clock-event evaluations for 192 sites in 2,000 slots: a site whose struct-member clock has not moved is evaluated again"
    );
    assert!(
        visits * 10 <= 192 * 2000,
        "{visits} site visits for {events} clock events: sites whose member clocks have not moved are visited"
    );
}
