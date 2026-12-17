//! `--vpi-start-sampled-defaults`, IEEE 1800-2023 §16.5.1: the sampled value
//! of a variable in time slot 0 is its default sampled value, the value of
//! its declaration initializer, else its type's default. A value a VPI client
//! writes from cbStartOfSimulation, as cocotb does with an `Immediate` write,
//! is in place before the time-0 slot begins, as a declaration initializer
//! is. With the option it is the default sampled value of what it wrote, for
//! the concurrent assertions and for `$past` at the first tick (§16.9.3);
//! without it, as before, it is not. A write from the time-0
//! cbReadWriteSynch, as cocotb's ordinary write and its Python `Clock` make,
//! comes after the slot's Preponed region and is not one either way.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Raises `top.clk` at time 0 and toggles it every 5 ns after, and sets
/// `top.a_in` to 1 at time 0. `T0_CLK` and `T0_IN` pick the routine that
/// makes each time-0 write: `start` (cbStartOfSimulation) or `rw` (a
/// cbReadWriteSynch at time 0). With `T0_G=start`, cbStartOfSimulation also
/// writes `top.g` the value its `always_comb` gives it, 1 to `top.pd`, which
/// only a procedural `$past` reads, and 1 to bit 0 of `top.v2`, whose
/// `always_comb` drives both bits.
const DRIVER_C: &str = r#"
#include <stdlib.h>
#include <string.h>
#include "vpi_user.h"

static vpiHandle clk, in, g, pd, v2;
static int level = 1;

static const char *env(const char *n, const char *dflt) {
    const char *v = getenv(n);
    return v && *v ? v : dflt;
}

static void put(vpiHandle h, int v) {
    s_vpi_value val;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    val.format = vpiIntVal;
    val.value.integer = v;
    vpi_put_value(h, &val, &t, vpiNoDelay);
}

static void at(PLI_INT32 (*rtn)(p_cb_data), int reason, unsigned delay) {
    s_cb_data cb;
    s_vpi_time t = {vpiSimTime, 0, delay, 0.0};
    memset(&cb, 0, sizeof cb);
    cb.reason = reason;
    cb.cb_rtn = rtn;
    cb.time = &t;
    vpi_register_cb(&cb);
}

static PLI_INT32 timer(p_cb_data cb) {
    (void)cb;
    level = !level;
    put(clk, level);
    at(timer, cbAfterDelay, 5);
    return 0;
}

static PLI_INT32 rw(p_cb_data cb) {
    (void)cb;
    if (!strcmp(env("T0_IN", "rw"), "rw"))
        put(in, 1);
    if (!strcmp(env("T0_CLK", "rw"), "rw"))
        put(clk, 1);
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    (void)cb;
    clk = vpi_handle_by_name("top.clk", NULL);
    in = vpi_handle_by_name("top.a_in", NULL);
    g = vpi_handle_by_name("top.g", NULL);
    pd = vpi_handle_by_name("top.pd", NULL);
    v2 = vpi_handle_by_index(vpi_handle_by_name("top.v2", NULL), 0);
    if (!strcmp(env("T0_G", "none"), "start")) {
        put(g, 1);
        put(pd, 1);
        put(v2, 1);
    }
    if (!strcmp(env("T0_IN", "rw"), "start"))
        put(in, 1);
    if (!strcmp(env("T0_CLK", "rw"), "start"))
        put(clk, 1);
    at(rw, cbReadWriteSynch, 0);
    at(timer, cbAfterDelay, 5);
    return 0;
}

static void boot(void) { at(start, cbStartOfSimulation, 0); }

void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

/// Each assertion passes at time 0 when its operand's sampled value is the
/// one the driver's first write gives it. At 10 ns, `$past` reads the time-0
/// samples.
const TOP_SV: &str = r#"
module top;
  logic clk, a_in;
  logic ri = 1'b1;                 // declaration initializer
  logic c; assign c = ri;          // continuous assignment
  logic g; always_comb g = ri;     // always_comb, written by the driver too
  // A procedural $past at the first tick: the default of `a_in & pb`, from
  // both operands' defaults (pb is x before the time-0 settle drives it).
  logic pb; always_comb pb = ri;
  always @(posedge clk) if ($time == 0) $display("T|ppast0|%b", $past(a_in & pb));
  logic pd;                        // written only by the driver
  always @(posedge clk) if ($time == 0) $display("T|pdpast0|%b", $past(pd));
  logic [1:0] v2; always_comb v2 = {ri, ri};  // the driver writes bit 0
  a_ri: assert property (@(posedge clk) ri === 1'b1) $display("T|ri|pass|%0t", $time); else $display("T|ri|fail|%0t", $time);
  a_c:  assert property (@(posedge clk) c === 1'b1) $display("T|c|pass|%0t", $time); else $display("T|c|fail|%0t", $time);
  a_g:  assert property (@(posedge clk) g === 1'b1) $display("T|g|pass|%0t", $time); else $display("T|g|fail|%0t", $time);
  a_in_a: assert property (@(posedge clk) a_in === 1'b1) $display("T|in|pass|%0t", $time); else $display("T|in|fail|%0t", $time);
  a_p:  assert property (@(posedge clk) $time != 10 || 0)
          else $display("T|past|%0t|%b%b%b", $time, $past(a_in), $past(c), $past(ri));
  // At the first tick, $past reads default sampled values, of an
  // expression's operands too.
  a_p0: assert property (@(posedge clk) $time != 0 || 0)
          else $display("T|past0|%b%b", $past(a_in), $past(a_in | 1'b0));
  a_v2: assert property (@(posedge clk) $time != 0 || v2 === 2'bx1)
          begin if ($time == 0) $display("T|v2|pass|0"); end
          else $display("T|v2|fail|%0t", $time);
  initial #12 $finish;
endmodule
"#;

/// The time-0 writes of each run: (`T0_CLK`, `T0_IN`, `T0_G`).
const RUNS: [(&str, &str, &str); 4] = [
    ("rw", "rw", "none"),
    ("rw", "start", "none"),
    ("start", "rw", "start"),
    ("start", "start", "start"),
];

/// A scratch directory holding the compiled driver and `top.sv`.
fn setup(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("xezim_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = dir.join("drv.c");
    let so = dir.join("drv.so");
    std::fs::write(&c, DRIVER_C).unwrap();
    std::fs::write(dir.join("top.sv"), TOP_SV).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-Wall", "-I"])
        .arg(&include)
        .arg(&c)
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for {}", c.display());
    (dir, so)
}

/// The sorted `T|` lines of one run with the time-0 writes `run`, the extra
/// command-line `flags` and the extra environment `env`.
fn run_lines(
    dir: &Path,
    so: &Path,
    run: (&str, &str, &str),
    flags: &[&str],
    env: &[(&str, &str)],
) -> Vec<String> {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(so)
        .args(["--no-cache", "-s", "top", "top.sv"])
        .args(flags)
        .env("T0_CLK", run.0)
        .env("T0_IN", run.1)
        .env("T0_G", run.2)
        .envs(env.iter().copied())
        .current_dir(dir)
        .output()
        .expect("failed to run xezim");
    let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    lines.sort();
    lines
}

/// The sorted lines of a run in which the cbStartOfSimulation write to
/// `a_in` (`input`) and the ones to `g`, `pd` and bit 0 of `v2` (`others`)
/// are default sampled values.
fn want(input: bool, others: bool) -> Vec<String> {
    let pass = |early: bool| if early { "pass" } else { "fail" };
    let bit = |early: bool| if early { "1" } else { "x" };
    let mut want = vec![
        "T|c|fail|0".to_string(),
        "T|c|pass|10".to_string(),
        format!("T|g|{}|0", pass(others)),
        "T|g|pass|10".to_string(),
        format!("T|in|{}|0", pass(input)),
        "T|in|pass|10".to_string(),
        format!("T|past0|{0}{0}", bit(input)),
        format!("T|past|10|{}x1", bit(input)),
        format!("T|pdpast0|{}", bit(others)),
        "T|ppast0|x".to_string(),
        "T|ri|pass|0".to_string(),
        "T|ri|pass|10".to_string(),
        format!("T|v2|{}|0", pass(others)),
    ];
    want.sort();
    want
}

/// With the option, only the cbStartOfSimulation writes are default sampled
/// values, even one of the value the slot's `always_comb` writes again, and
/// a write to bit 0 of `v2` sets that bit's default only (`v2` samples x1).
/// `XEZIM_VPI_START_SAMPLED_DEFAULTS=1` does the same.
#[test]
fn start_of_simulation_writes_are_default_sampled_values_with_the_option() {
    let (dir, so) = setup("vpi_start_defaults_on");
    let mut bad = Vec::new();
    for run in RUNS {
        let want = want(run.1 == "start", run.2 == "start");
        let flag = run_lines(&dir, &so, run, &["--vpi-start-sampled-defaults"], &[]);
        let env = run_lines(&dir, &so, run, &[], &[("XEZIM_VPI_START_SAMPLED_DEFAULTS", "1")]);
        for (how, got) in [("flag", flag), ("env", env)] {
            if got != want {
                bad.push(format!("{run:?} ({how}):\n got {got:?}\nwant {want:?}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Without the option no VPI write is a default sampled value: every run
/// prints what the cbReadWriteSynch-only run prints.
#[test]
fn start_of_simulation_writes_are_not_default_sampled_values_by_default() {
    let (dir, so) = setup("vpi_start_defaults_off");
    let want = want(false, false);
    let mut bad = Vec::new();
    for run in RUNS {
        let got = run_lines(&dir, &so, run, &[], &[]);
        if got != want {
            bad.push(format!("{run:?}:\n got {got:?}\nwant {want:?}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
