//! IEEE 1800-2023 §9.4.2, §38.34: an event control sees every change made
//! while its process waits on it. No process makes the change of a
//! `vpi_put_value`, so it wakes each block waiting on the signal, the first
//! process of the design included. cocotb writes its queued values this way:
//! inertial puts from a cbReadWriteSynch.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Sets `top.d` to 1 at time 0 and toggles `top.clk` every 5 ticks.
const DRIVER_C: &str = r#"
#include <string.h>
#include "vpi_user.h"

static int level;

static void put(const char *n, int v) {
    s_vpi_value val;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    val.format = vpiIntVal;
    val.value.integer = v;
    vpi_put_value(vpi_handle_by_name((PLI_BYTE8 *)n, NULL), &val, &t, vpiInertialDelay);
}

static void at(PLI_INT32 (*rtn)(p_cb_data), int reason, unsigned delay) {
    s_cb_data cb;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    t.low = delay;
    memset(&cb, 0, sizeof cb);
    cb.reason = reason;
    cb.cb_rtn = rtn;
    cb.time = &t;
    vpi_register_cb(&cb);
}

static PLI_INT32 write_clk(p_cb_data cb) {
    (void)cb;
    put("top.clk", level);
    return 0;
}

static PLI_INT32 timer(p_cb_data cb) {
    (void)cb;
    level = !level;
    at(write_clk, cbReadWriteSynch, 0);
    at(timer, cbAfterDelay, 5);
    return 0;
}

static PLI_INT32 time0(p_cb_data cb) {
    (void)cb;
    put("top.clk", 0);
    put("top.d", 1);
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    (void)cb;
    at(time0, cbReadWriteSynch, 0);
    at(timer, cbAfterDelay, 5);
    return 0;
}

static void boot(void) { at(start, cbStartOfSimulation, 0); }

void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

/// No `initial` block: the `q1` block is the first process.
const TOP_SV: &str = r#"
module top;
  logic clk, d;
  logic q1, q2, q3;
  always @(posedge clk) q1 <= d;
  always @(posedge clk or negedge d) q2 <= d;
  always_ff @(posedge clk) q3 <= q1;
  always @(negedge clk) begin
    $display("T|%0t|%b%b%b", $time, q1, q2, q3);
    if ($time > 15) $finish;
  end
endmodule
"#;

/// A scratch directory holding the compiled driver and `top.sv`.
fn setup() -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vpi_put_wakes_first_process");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (c, so) = (dir.join("drv.c"), dir.join("drv.so"));
    std::fs::write(&c, DRIVER_C).unwrap();
    std::fs::write(dir.join("top.sv"), TOP_SV).unwrap();
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let ok = cc
        .args(["-shared", "-fPIC", "-Wall", "-I"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .arg(&c)
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for {}", c.display());
    (dir, so)
}

#[test]
fn inertial_put_wakes_the_first_process() {
    let (dir, so) = setup();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .args(["--no-cache", "-s", "top", "top.sv"])
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(lines, ["T|0|xxx", "T|10|11x", "T|20|111"], "{text}");
}
