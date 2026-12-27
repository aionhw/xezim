//! §16.12, §23.3.3: a `disable iff` guard that reads the parent's net through
//! a port connection, pasted into the instance as a rooted parent name
//! (`$root.<parent>.<net>`), counts as a guard of signal reads: while the
//! site is idle it is not evaluated, and it keeps its result while its cells
//! hold. The guard still sees every change of the net, from a hierarchical
//! write, a nonblocking write, `force` and `release`, or a VPI deposit, while
//! idle and with an attempt in flight, and after a checkpoint restore. A
//! guard that calls a function, a rooted name of a net of the top module (no
//! `.` in its path) and a bit of a vector stay evaluated at every pass. The
//! `[PROF]` counters (`XEZIM_PROFILE_TIMING=1`) count the guards evaluated
//! and the guards the edge pass looks at between ticks (`loud_guards`).
//!
//! The counts follow from §16.12 by hand: an attempt fails three ticks after
//! its `b` pulse unless the guard holds at its start or at some time before
//! it ends. the reference simulator does not run these properties (an implication
//! with a sequence consequent); xezim gave the same counts before the guards
//! counted as quiet.
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOTED: &str = r#"
// `disable iff` guards that read the parent's net through a port connection
// the elaborator pastes into the instance as a rooted parent name: `wrap`
// declares a variable named like the actual `rst_q`, so `leaf`'s
// `reset` reads the rooted name `$root.g[i].ui.rst_q`. The guard is the shape of a
// common assertion macro: an exclusion variable declared after the assertion
// (an outer net of the same name is set, so reading it would disable every
// attempt), or the reset. `quiet` toggles every picosecond, so every
// picosecond is a time slot.
//   Two instances: g[0]'s reset is driven from `top` by hierarchical writes,
//   force/release and nonblocking writes, while idle and with an attempt in
//   flight; g[1]'s stays low. Each `b` pulse starts an attempt that fails
//   three ticks later unless the guard cancels it.
//   Sites that stay evaluated at every pass: a guard calling a function, a
//   rooted name of a net of `top` (`$root.r1`, through `wrap1`), and a bit
//   of a vector.
`timescale 1ps/1ps
module leaf (input logic clock, input logic reset, input logic b);
  int fails = 0;
  assert property (@(posedge clock) disable iff ((skip !== 1'b0) || (reset !== 1'b0)) b |-> ##3 1'b0)
    else fails++;
  logic skip = 1'b0;
endmodule

module wrap (input logic clk, input logic reset, input logic b);
  logic rst_q = 1'b0;
  leaf u (.clock(clk), .reset(reset), .b(b));
endmodule

module unit (input logic clk, input logic b);
  logic rst_q = 1'b1;
  wrap m (.clk(clk), .reset(rst_q), .b(b));
endmodule

module wrap1 (input logic clk, input logic reset, input logic b);
  logic r1 = 1'b0;
  leaf u (.clock(clk), .reset(reset), .b(b));
endmodule

module top;
  logic clk = 0, b = 0, quiet = 0;
  logic skip = 1'b1;
  logic r1 = 1'b1;
  logic [1:0] rv = 2'b11;
  int ffails = 0, sfails = 0;
  initial forever #5 clk = ~clk;
  initial forever #1 quiet = ~quiet;
  for (genvar i = 0; i < 2; i++) begin : g
    unit ui (.clk(clk), .b(b));
  end
  wrap1 m1 (.clk(clk), .reset(r1), .b(b));
  function automatic bit off(input logic r);
    return r !== 1'b0;
  endfunction
  assert property (@(posedge clk) disable iff (off(g[0].ui.rst_q)) b |-> ##3 1'b0) else ffails++;
  assert property (@(posedge clk) disable iff (rv[1] !== 1'b0) b |-> ##3 1'b0) else sfails++;
  // One `b` pulse around the tick at `t`.
  task automatic pulse_b(input int t);
    #(t - 3 - $time) b = 1;
    #6 b = 0;
  endtask
  initial begin
    #12 g[0].ui.rst_q = 0; g[1].ui.rst_q = 0; r1 = 0; rv = 0;
    pulse_b(25);                                     // fails at 55
    #(60 - $time) g[0].ui.rst_q = 1;            // idle: the attempt at 75 starts disabled
    pulse_b(75);
    #(90 - $time) g[0].ui.rst_q = 0;
    pulse_b(115);                                    // in flight: a pulse from 121 to 124 cancels it
    #(121 - $time) g[0].ui.rst_q = 1;
    #3 g[0].ui.rst_q = 0;
    #(230 - $time) force g[0].ui.rst_q = 1;     // idle force
    pulse_b(245);
    #(260 - $time) release g[0].ui.rst_q;
    g[0].ui.rst_q = 0;
    pulse_b(285);                                    // in flight: force from 291 to 294
    #(291 - $time) force g[0].ui.rst_q = 1;
    #3 release g[0].ui.rst_q;
    g[0].ui.rst_q = 0;
    pulse_b(325);                                    // in flight: nonblocking writes at 331 and 334
    #(331 - $time) g[0].ui.rst_q <= 1;
    #3 g[0].ui.rst_q <= 0;
    #(340 - $time) g[0].ui.rst_q <= 1;          // idle nonblocking write
    pulse_b(355);
    #(370 - $time) g[0].ui.rst_q <= 0;
    pulse_b(395);                                    // fails at 425
    #(440 - $time);
    $display("T fails %0d %0d one=%0d fn=%0d bit=%0d", g[0].ui.m.u.fails, g[1].ui.m.u.fails, m1.u.fails, ffails, sfails);
    $finish;
  end
endmodule
"#;

const BARE: &str = r#"
// A `disable iff` guard on a net of the top module that the elaborator
// pastes into the instance as a bare rooted name: `wrap1` declares a
// variable named like the actual `r1`, so `leaf`'s `reset` reads `$root.r1`.
// The guard is evaluated at every pass, as before. `quiet` toggles every
// picosecond, so every picosecond is a time slot. Each `b` pulse starts an
// attempt that fails three ticks later unless the guard cancels it.
`timescale 1ps/1ps
module leaf (input logic clock, input logic reset, input logic b);
  int fails = 0;
  assert property (@(posedge clock) disable iff (reset !== 1'b0) b |-> ##3 1'b0) else fails++;
endmodule

module wrap1 (input logic clk, input logic reset, input logic b);
  logic r1 = 1'b0;
  leaf u (.clock(clk), .reset(reset), .b(b));
endmodule

module top;
  logic clk = 0, b = 0, quiet = 0, r1 = 1'b1;
  initial forever #5 clk = ~clk;
  initial forever #1 quiet = ~quiet;
  wrap1 m1 (.clk(clk), .reset(r1), .b(b));
  // One `b` pulse around the tick at `t`.
  task automatic pulse_b(input int t);
    #(t - 3 - $time) b = 1;
    #6 b = 0;
  endtask
  initial begin
    #12 r1 = 0;
    pulse_b(25);                // fails at 55
    #(60 - $time) r1 = 1;       // idle: the attempt at 75 starts disabled
    pulse_b(75);
    #(90 - $time) r1 = 0;
    pulse_b(115);               // in flight: a pulse from 121 to 124 cancels it
    #(121 - $time) r1 = 1;
    #3 r1 = 0;
    pulse_b(155);               // fails at 185
    #(200 - $time);
    $display("T fails %0d", m1.u.fails);
    $finish;
  end
endmodule
"#;

const VPI_SV: &str = r#"
// The guards of `rooted.sv`, with g[0]'s reset deposited through VPI from
// a DPI function, while idle and with an attempt in flight.
`timescale 1ps/1ps
module leaf (input logic clock, input logic reset, input logic b);
  int fails = 0;
  assert property (@(posedge clock) disable iff ((skip !== 1'b0) || (reset !== 1'b0)) b |-> ##3 1'b0)
    else fails++;
  logic skip = 1'b0;
endmodule

module wrap (input logic clk, input logic reset, input logic b);
  logic rst_q = 1'b0;
  leaf u (.clock(clk), .reset(reset), .b(b));
endmodule

module unit (input logic clk, input logic b);
  logic rst_q = 1'b1;
  wrap m (.clk(clk), .reset(rst_q), .b(b));
endmodule

module top;
  logic clk = 0, b = 0, quiet = 0;
  initial forever #5 clk = ~clk;
  initial forever #1 quiet = ~quiet;
  for (genvar i = 0; i < 2; i++) begin : g
    unit ui (.clk(clk), .b(b));
  end
  import "DPI-C" function void vpi_reset(input int which, input int value);
  task automatic pulse_b(input int t);
    #(t - 3 - $time) b = 1;
    #6 b = 0;
  endtask
  initial begin
    #12 vpi_reset(0, 0); vpi_reset(1, 0);
    pulse_b(25);                                     // fails at 55
    #(60 - $time) vpi_reset(0, 1);                   // idle: the attempt at 75 starts disabled
    pulse_b(75);
    #(90 - $time) vpi_reset(0, 0);
    pulse_b(115);                                    // in flight: deposits at 121 and 124 cancel it
    #(121 - $time) vpi_reset(0, 1);
    #3 vpi_reset(0, 0);
    pulse_b(155);                                    // fails at 185
    #(200 - $time);
    $display("T fails %0d %0d", g[0].ui.m.u.fails, g[1].ui.m.u.fails);
    $finish;
  end
endmodule
"#;

const VPI_C: &str = r#"
#include <stdio.h>
#include "vpi_user.h"

void vpi_reset(int which, int value) {
    char name[64];
    snprintf(name, sizeof name, "top.g[%d].ui.rst_q", which);
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return;
    }
    s_vpi_value v = { .format = vpiIntVal, .value.integer = value };
    vpi_put_value(h, &v, NULL, vpiNoDelay);
    vpi_free_object(h);
}
"#;

/// The modes every expected value holds in.
const MODES: [(&str, &str); 4] = [
    ("XEZIM_PROFILE_TIMING", "1"),
    ("XEZIM_COMPILE_METHODS", "0"),
    ("XEZIM_TWO_STATE", "0"),
    ("XEZIM_JIT", "1"),
];

const ROOTED_EXPECTED: &str = "T fails 2 8 one=8 fn=2 bit=8";

/// A fresh directory for one run.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_sva_rooted_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    dir
}

/// Simulate `design.sv` in `dir` with `env` set and `args` added; its stdout
/// and stderr.
fn run_in(dir: &Path, env: (&str, &str), args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .args([
            "--simulate",
            "-s",
            "top",
            "design.sv",
            "--no-cache",
            "--relax-use-before-decl",
        ])
        .args(args)
        .env("XEZIM_PROFILE_TIMING", "1")
        .env(env.0, env.1)
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// Simulate `design` once.
fn run(design: &str, tag: &str, env: (&str, &str), args: &[&str]) -> String {
    let dir = scratch(tag);
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    let text = run_in(&dir, env, args);
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// The `T` lines of `text`.
fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// The counter `key` of the `[PROF]` line that starts with `line`.
fn counter(text: &str, line: &str, key: &str) -> u64 {
    let l = text
        .lines()
        .find(|l| l.starts_with(line))
        .unwrap_or_else(|| panic!("missing {line}:\n{text}"));
    l.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("missing {key} in {l}"))
}

/// The two rooted guards, whose paths hold a generate index
/// (`$root.g[0].ui.rst_q`), are quiet: of the five sites only the three that
/// must stay are evaluated at every pass. Before, all five were, at each of
/// the 440 picosecond slots (2,200 guard evaluations).
#[test]
fn a_rooted_parent_net_in_a_guard_keeps_it_quiet() {
    for env in MODES {
        let text = run(ROOTED, "quiet", env, &[]);
        assert_eq!(t_lines(&text), [ROOTED_EXPECTED], "{env:?}:\n{text}");
        let loud = counter(&text, "[PROF] sva_scan ", "loud_guards=");
        assert_eq!(
            loud, 3,
            "{env:?}: the rooted guards are evaluated at every pass:\n{text}"
        );
        let guards = counter(&text, "[PROF] sva_site_visits=", "sva_guard_evals=");
        assert!(
            guards <= 3 * 440 + 100,
            "{env:?}: {guards} guard evaluations: a rooted guard is evaluated while its cells hold"
        );
    }
}

/// Saved at 117 ps, with the attempts of the tick at 115 ps in flight: the
/// restored guards read the same nets, so the reset pulse from 121 to 124 ps
/// still cancels g[0]'s attempt, and the later writes still reach them.
#[test]
fn a_restored_rooted_guard_still_cancels() {
    let dir = scratch("ckpt");
    std::fs::write(dir.join("design.sv"), ROOTED).expect("write design");
    let saved = run_in(&dir, MODES[0], &["--save-at", "117ps,rooted.ckpt"]);
    assert_eq!(t_lines(&saved), [ROOTED_EXPECTED], "{saved}");
    let restored = run_in(&dir, MODES[0], &["--restore", "rooted.ckpt"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(t_lines(&restored), [ROOTED_EXPECTED], "{restored}");
}

/// §38.34: a VPI deposit to the parent's net (`vpiNoDelay`, from a DPI
/// function) disables the attempt that starts while it holds and cancels
/// the one in flight when it pulses.
#[test]
fn a_vpi_deposit_reaches_a_rooted_guard() {
    let dir = scratch("vpi");
    std::fs::write(dir.join("design.sv"), VPI_SV).expect("write design");
    std::fs::write(dir.join("reset.c"), VPI_C).expect("write C");
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["reset.c", "-o", "reset.so"])
        .current_dir(&dir)
        .output()
        .expect("launch the C compiler");
    assert!(built.status.success(), "{built:?}");
    for env in MODES {
        let text = run_in(&dir, env, &["--dpi-lib", "./reset.so"]);
        assert!(!text.contains("VPI FAIL:"), "{env:?}:\n{text}");
        assert_eq!(t_lines(&text), ["T fails 2 4"], "{env:?}:\n{text}");
        let loud = counter(&text, "[PROF] sva_scan ", "loud_guards=");
        assert_eq!(loud, 0, "{env:?}:\n{text}");
        // Evaluated at each of the 200 slots, the two guards were 400.
        let guards = counter(&text, "[PROF] sva_site_visits=", "sva_guard_evals=");
        assert!(guards <= 40, "{env:?}: {guards} guard evaluations:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A bare rooted name (`$root.r1`) may resolve through the running frame, so
/// its guard stays a name and is evaluated at each of the 200 slots.
#[test]
fn a_bare_rooted_name_stays_evaluated() {
    for env in MODES {
        let text = run(BARE, "bare", env, &[]);
        assert_eq!(t_lines(&text), ["T fails 2"], "{env:?}:\n{text}");
        let loud = counter(&text, "[PROF] sva_scan ", "loud_guards=");
        assert_eq!(loud, 1, "{env:?}:\n{text}");
        let guards = counter(&text, "[PROF] sva_site_visits=", "sva_guard_evals=");
        assert_eq!(guards, 200, "{env:?}:\n{text}");
    }
}
