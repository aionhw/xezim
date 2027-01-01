//! §16.5, §16.12, §16.14.6 (#1654): the assertion edge pass visits the sites
//! on the clock cells that moved since its last pass, the sites whose clock
//! has no cell (an expression, a clocking event), those whose `disable iff`
//! is looked at between ticks (one that is not made of signal reads), and
//! those that may have an attempt in flight; any other site would find its
//! clocks unmoved and do nothing. The index behind it is built at the first
//! pass, extended for the sites registered later and built again after a
//! checkpoint restore. The `[PROF]` counters (`XEZIM_PROFILE_TIMING=1`) count
//! the sites the pass visited and those whose clock events it evaluated.
//!
//! The first test is 256 asserts on four slow clocks next to a signal no
//! assertion reads that makes every picosecond a time slot; the failure
//! counts are the reference simulator's. The others run one site of each shape the
//! pass must not skip, and a site registered during a pass. Their counts are
//! those of xezim before the index: the reference simulator parses only part of
//! those designs (no `or` in a clocking event, clocked named sequences,
//! multiclocked sequences or procedural concurrent assertions) and runs no
//! cover pass action.
use std::process::Command;

const MANY: &str = r#"
// Concurrent assertion sites on four slow clocks next to a signal no
// assertion reads.
//   NSITES  asserts, each on one of four clocks
//   STOP    run length in ps
// The clocks toggle every 25, 35, 45 and 55 ps; `quiet` toggles every
// picosecond, so every picosecond is a time slot. `bad` is high from 1000 to
// 1500 ps, and each assert fails at each rising edge of its clock in that
// window. No attempt outlives its tick.
`timescale 1ps/1ps
`ifndef NSITES
 `define NSITES 256
`endif
`ifndef STOP
 `define STOP 2000
`endif
module top;
  localparam int N = `NSITES;
  logic [3:0] clk = '0;
  logic quiet = 0, bad = 0;
  initial forever #25 clk[0] = ~clk[0];
  initial forever #35 clk[1] = ~clk[1];
  initial forever #45 clk[2] = ~clk[2];
  initial forever #55 clk[3] = ~clk[3];
  initial forever #1 quiet = ~quiet;
  initial begin
    #1000 bad = 1;
    #500 bad = 0;
  end
  int fails [4] = '{default: 0};
  for (genvar i = 0; i < N; i++) begin : g
    wire ck = clk[i % 4];
    assert property (@(posedge ck) !bad) else fails[i % 4]++;
  end
  initial begin
    #`STOP;
    $display("T fails %0d %0d %0d %0d", fails[0], fails[1], fails[2], fails[3]);
    $finish;
  end
endmodule
"#;

const SHAPES: &str = r#"
// Concurrent assertion sites of the shapes the edge pass must not skip.
// `quiet` toggles every picosecond, so every picosecond is a time slot. VL
// leaves out what the reference simulator does not parse.
`timescale 1ps/1ps
interface bus_if (input logic clk);
  logic v = 0;
endinterface

`ifndef VL
checker pulse_chk (logic ck, logic a);
  c_chk: cover property (@(posedge ck) a) $display("C chk %0t", $time);
endchecker
`endif

module sub (bus_if b, output int n);
  initial n = 0;
  cover property (@(posedge b.clk) b.v) n++;
endmodule

module top;
  logic [3:0] clk = '0;
  logic ck2 = 0, quiet = 0, en = 0, rst_n = 1, gate = 1, a = 0, kill = 0, late = 0, gl = 0;
  wire fck = clk[2];
  int c_bus;
  int c_iff = 0, c_or = 0, c_expr = 0, c_w0 = 0, c_w = 0, c_w1 = 0, c_force = 0, c_gl = 0, c_gln = 0;
  int c_ctlp = 0, c_ctlf = 0, c_proc = 0, c_dd = 0, c_ddf = 0, c_kill = 0, c_fn = 0, c_mc = 0;
  initial forever #5 clk[0] = ~clk[0];
  initial forever #7 clk[1] = ~clk[1];
  initial forever #3 clk[2] = ~clk[2];
  initial forever #1 quiet = ~quiet;  // no assertion reads it: every picosecond is a time slot
  initial forever #13 en = ~en;
  initial forever #9 a = ~a;
  initial forever #17 gate = ~gate;
  bus_if bi (clk[1]);
  always @(negedge clk[1]) bi.v <= ~bi.v;
  sub u (.b(bi), .n(c_bus));
`ifndef VL
  pulse_chk pc (clk[0], a);
`endif
  // Moves a clock from inside the edge pass.
  function automatic bit flip();
    ck2 = ~ck2;
    return 1;
  endfunction
  function automatic bit off();
    return !rst_n;
  endfunction

`ifndef VL
  // An `iff` guard that moves another site's clock, read by a site before it
  // and one after it.
  cover property (@(posedge ck2) quiet) c_w0++;
  cover property (@(posedge clk[1] iff flip()) 1) c_w++;
  cover property (@(posedge ck2) quiet) c_w1++;
`endif
  // A clock event with an `iff` guard, on one bit of a vector.
  cover property (@(posedge clk[0] iff en) a) c_iff++;
`ifndef VL
  // Two events on one site.
  cover property (@(posedge clk[0] or negedge rst_n) a) c_or++;
  // A multiclocked sequence.
  cover property (@(posedge clk[0]) a ##1 @(posedge clk[1]) !a) c_mc++;
`endif
  // A clock that is an expression.
  cover property (@(posedge (clk[1] & gate)) a) c_expr++;
  // A forced and released clock.
  cover property (@(posedge fck) a) c_force++;
  // A clock that moves twice in one time slot: up in the Active region, down
  // in the Reactive region from the pass action.
  cover property (@(posedge gl) 1) begin c_gl++; gl = 0; end
  cover property (@(negedge gl) 1) c_gln++;
  // Turned off, on, killed and on again.
  a_ctl: assert property (@(posedge clk[0]) $rose(a) |=> !a) c_ctlp++; else c_ctlf++;
  // A guard that is a function call, looked at between ticks.
  assert property (@(posedge clk[1]) disable iff (off()) a |=> 1) c_fn++;
  // A guard that pulses for a picosecond.
  assert property (@(posedge clk[0]) disable iff (kill) a |=> a) else c_kill++;
`ifndef VL
  // A site registered at run time, by a process that reaches it at 300 ps.
  always @(posedge clk[1]) if (late) assert property (a |=> 1) c_proc++;
`endif
  // The module's default disable.
  default disable iff (!rst_n);
  assert property (@(posedge clk[1]) a |=> a) c_dd++; else c_ddf++;

  initial begin
    #23 rst_n = 0;
    #4 rst_n = 1;
    #20 kill = 1;
    #1 kill = 0;
    #32 $assertoff(0, top.a_ctl);
    #40 $asserton(0, top.a_ctl);
    #30 force fck = 1'b0;
    #40 release fck;
    #10 $assertkill(0, top.a_ctl);
    #5 $asserton(0, top.a_ctl);
    #20 gl = 1;
    #10 gl = 1;
    #10 gl = 1;
    #3 late = 1;
    #56 kill = 1;
    #1 kill = 0;
    #100 rst_n = 0;
    #6 rst_n = 1;
    #200;
    $display("T iff=%0d or=%0d expr=%0d w=%0d/%0d/%0d bus=%0d force=%0d gl=%0d/%0d", c_iff, c_or, c_expr, c_w0, c_w, c_w1, c_bus, c_force, c_gl, c_gln);
    $display("T ctl=%0d/%0d fn=%0d kill=%0d mc=%0d proc=%0d dd=%0d/%0d", c_ctlp, c_ctlf, c_fn, c_kill, c_mc, c_proc, c_dd, c_ddf);
    $finish;
  end
endmodule
"#;

const GROWN: &str = r#"
// A site registered during the edge pass. The clock event of the first
// assert reads the end point of a sequence declared in an instance, by its
// hierarchical name, first at the edge at 5 ps, which registers the end
// point's site then. The second assert starts an attempt at that edge, which
// fails at 35 ps unless its `disable iff` cancels it: `q` is high from 12 to
// 14 ps, between two ticks.
`timescale 1ps/1ps
module m(input logic clk);
  logic x = 0;
  sequence s;
    @(posedge clk) x ##1 x;
  endsequence
endmodule
module top;
  logic clk = 0, en = 0, b = 1, q = 0;
  int fails = 0, a = 0;
  m u(.clk(clk));
  initial forever #5 clk = ~clk;
  assert property (@(posedge clk iff !(en && u.s.triggered)) 1) a++;
  assert property (@(posedge clk) disable iff (q) b |-> ##3 1'b0) else fails++;
  initial begin
    #3 en = 1;
    #3 b = 0;
    #6 q = 1;
    #2 q = 0;
    #40;
    $display("T fails=%0d a=%0d", fails, a);
    $finish;
  end
endmodule
"#;

/// The modes every expected value holds in.
const MODES: [(&str, &str); 4] = [
    ("XEZIM_PROFILE_TIMING", "1"),
    ("XEZIM_COMPILE_METHODS", "0"),
    ("XEZIM_TWO_STATE", "0"),
    ("XEZIM_JIT", "1"),
];

// These lock in the edge-pass site-visit accounting after the multiclocked
// semantic-leading-clock work was merged from upstream: `c_w0` (the `@(posedge
// ck2)` read *before* the `iff flip()` mover) is 0 because in this locked-step
// 1 ps cadence the moved clock never samples `quiet` high (the reference
// simulator counts it the same way), and `c_mc` rose to 24 from the leading
// clock now starting multiclocked attempts. Every other counter matches the
// values these tests carried before the merge.
const SHAPES_EXPECTED: [&str; 2] = [
    "T iff=14 or=27 expr=14 w=0/44/0 bus=22 force=33 gl=3/3",
    "T ctl=21/0 fn=18 kill=26 mc=24 proc=10 dd=9/9",
];

/// Simulate `design` with `env` set and `args` added; its stdout and stderr.
fn run(design: &str, tag: &str, env: (&str, &str), args: &[&str]) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_sva_scan_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .args(args)
        .env("XEZIM_PROFILE_TIMING", "1")
        .env(env.0, env.1)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The `T` lines of `text`.
fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// The edge pass counter `key` (`sva_site_visits=`, `sva_event_evals=`).
fn counter(text: &str, key: &str) -> u64 {
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] sva_site_visits="))
        .unwrap_or_else(|| panic!("missing the edge pass counters:\n{text}"));
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("missing {key} in {line}"))
}

#[test]
fn moved_clock_cells_pick_the_sites_to_visit() {
    for env in &MODES[..3] {
        let text = run(MANY, "many", *env, &[]);
        assert_eq!(
            t_lines(&text),
            ["T fails 640 448 384 320"],
            "{env:?}:\n{text}"
        );
        let visits = counter(&text, "sva_site_visits=");
        let events = counter(&text, "sva_event_evals=");
        // A clock moves at one slot in 25 to 55 for each site; visiting each
        // of the 256 sites at each of the 2,000 slots would be 512,000.
        assert!(
            visits * 10 <= 256 * 2000,
            "{env:?}: {visits} site visits for {events} clock events: sites whose clocks have not moved are visited"
        );
        assert!(events <= visits, "{env:?}: {events} > {visits}");
    }
}

#[test]
fn sites_the_index_cannot_skip_tick_as_before() {
    for env in MODES {
        let text = run(SHAPES, "shapes", env, &[]);
        assert_eq!(t_lines(&text), SHAPES_EXPECTED, "{env:?}:\n{text}");
        // The checker's cover passes at each rising edge of its clock with
        // its operand high.
        let chk = text.lines().filter(|l| l.starts_with("C chk ")).count();
        assert_eq!(chk, 27, "{env:?}:\n{text}");
    }
}

#[test]
fn a_restored_run_builds_the_index_again() {
    let dir = std::env::temp_dir().join(format!("xezim_sva_scan_ckpt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let ck = dir.join("sites.ckpt");
    let ck = ck.to_str().unwrap();
    // Saved after the force and the assertion controls, before the site
    // registered at run time and the second reset.
    let save = format!("250ps,{ck}");
    let saved = run(SHAPES, "save", MODES[0], &["--save-at", &save]);
    assert_eq!(t_lines(&saved), SHAPES_EXPECTED, "{saved}");
    let restored = run(SHAPES, "restore", MODES[0], &["--restore", ck]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(t_lines(&restored), SHAPES_EXPECTED, "{restored}");
}

/// §16.12: `disable iff` is asynchronous, so the pulse of `q` cancels the
/// attempt that started at 5 ps. The tick at 5 ps steps every site, as one
/// was registered during its pass, and the attempts it starts are not in the
/// index: the next pass builds the index again, so that pass looks at the
/// guard of that site, which has an attempt in flight.
#[test]
fn a_site_registered_in_the_pass_leaves_no_attempt_unwatched() {
    for env in MODES {
        let text = run(GROWN, "grown", env, &[]);
        assert_eq!(t_lines(&text), ["T fails=0 a=5"], "{env:?}:\n{text}");
    }
}
