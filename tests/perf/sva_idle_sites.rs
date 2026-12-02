//! §16.5, §16.12 (#1654): at a pass of the assertion edge pass, a
//! concurrent assertion site whose clock has not moved and that has no
//! attempt in flight costs a comparison: no clock event and no `disable iff`
//! guard is evaluated, and a guard of signal reads keeps its result while
//! none of its signals moves. 64 handshake checkers (an assert and a cover
//! each: 128 sites) on four slow clocks, next to a clock no assertion reads
//! that makes every picosecond a time slot; the counts of failed and passed
//! handshakes are the reference simulator's. The `[PROF]` counters
//! (`XEZIM_PROFILE_TIMING=1`) count the sites the pass visited, those whose
//! clock events it evaluated and the guards it evaluated.
use std::process::Command;

const DESIGN: &str = r#"
// Concurrent assertion sites that have nothing to do at most time slots.
//   NSITES  handshake checkers, each an assert and a cover on one of four clocks (2 * NSITES sites)
//   REQS    handshakes per checker (0: no attempt is ever in flight)
//   STOP    run length in ps
//   CK      half period of the first clock in ps; the others toggle every 7/5, 9/5 and 11/5 of it
//   GUARD_FN  define it to make the disable iff condition a function call instead of `rst | !en`
// An unrelated clock toggles every picosecond, so every picosecond is a time slot, and a site has
// a clock event at about one slot in twenty. The assert's else action counts a failed handshake
// and the cover's pass action a good one. Three checkers in four are acknowledged; the fourth
// never is, so each of its handshakes fails.
`timescale 1ps/1ps
`ifndef NSITES
 `define NSITES 64
`endif
`ifndef REQS
 `define REQS 2
`endif
`ifndef STOP
 `define STOP 2000
`endif
`ifndef CK
 `define CK 25
`endif
`ifdef GUARD_FN
 `define GUARD off(rst)
`else
 `define GUARD rst | !en
`endif
module top;
  localparam int N = `NSITES, REQS = `REQS;
  logic [3:0] clk = '0;
  logic quiet = 0, en = 1, rst = 0;
  initial forever #(`CK)        clk[0] = ~clk[0];   // periods 50, 70, 90 and 110 ps
  initial forever #(`CK * 7 / 5)  clk[1] = ~clk[1];
  initial forever #(`CK * 9 / 5)  clk[2] = ~clk[2];
  initial forever #(`CK * 11 / 5) clk[3] = ~clk[3];
  initial forever #1  quiet  = ~quiet;    // no assertion reads it
  int passes = 0, fails = 0;
  function automatic bit off(input logic r);
    return r | !en;
  endfunction

  for (genvar i = 0; i < N; i++) begin : g
    logic req = 0, ack = 0;
    wire ck = clk[i % 4];
    initial begin
      repeat (2 + i % 5) @(posedge ck);
      repeat (REQS) begin
        req <= 1; @(posedge ck); req <= 0;
        repeat (2) @(posedge ck);
        if (i % 4 != 3) ack <= 1;
        @(posedge ck); ack <= 0;
      end
    end
    assert property (@(posedge ck) disable iff (`GUARD) req |-> ##[1:3] ack) else fails++;
    cover property (@(posedge ck) disable iff (`GUARD) req ##[1:3] ack) passes++;
  end

  task automatic check(input string what, input int got, input int want);
    if (got == want) $display("PASS %s (%0d)", what, got);
    else $display("FAIL %s: got %0d, want %0d", what, got, want);
  endtask
  initial begin
    #`STOP;
    check("failed handshakes", fails, (N / 4) * REQS);
    check("passed handshakes", passes, (N - N / 4) * REQS);
    $finish;
  end
endmodule
"#;

#[test]
fn idle_assertion_sites_cost_a_comparison_per_pass() {
    let dir = std::env::temp_dir().join(format!("xezim_sva_idle_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).expect("write design");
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
    assert!(text.contains("PASS failed handshakes (32)"), "{text}");
    assert!(text.contains("PASS passed handshakes (96)"), "{text}");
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
    let guards = count("sva_guard_evals=");
    // Every site is visited at every pass of the 2,000 time slots.
    assert!(visits >= 128 * 2000, "{line}");
    // A clock moves at about one slot in twenty for each site.
    assert!(
        events * 10 <= visits,
        "{events} clock-event evaluations in {visits} visits: a site whose clock has not moved is evaluated again"
    );
    // `rst | !en` never moves: each guard is evaluated about once.
    assert!(
        guards <= 2 * 128,
        "{guards} guard evaluations for 128 sites: a guard whose signals have not moved is evaluated again"
    );
}
