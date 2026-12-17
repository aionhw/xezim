//! IEEE 1800-2023 §38.34, §38.36.1 (#2106): the zero-delay inertial puts
//! made in one cbReadWriteSynch all land before any value-change routine
//! runs, so a routine that registers a callback on another of the batch's
//! signals does not see that signal's change. cocotb applies a time step's
//! writes, its Python `Clock`s among them, this way: a coroutine woken by
//! one clock's edge that waits for another clock's edge waits a full period.
//! Verilator 5.046 reports `b`'s change at 20, as here.

use std::path::{Path, PathBuf};
use std::process::Command;

/// At 10, 20 and 30 a cbReadWriteSynch puts `top.a` and `top.b` 1, 0 and 1
/// with vpiInertialDelay and a zero delay. The first rise of `a` registers a
/// callback on `b`, which prints `b`'s first change after it and its time.
const DRIVER_C: &str = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static vpiHandle a, b, ha, hb;
static int step;
static s_vpi_time simtime = {vpiSimTime, 0, 0, 0.0};
static s_vpi_value intval = {vpiIntVal, {0}};

static void at(PLI_INT32 (*rtn)(p_cb_data), int reason, unsigned delay) {
    s_cb_data cb;
    s_vpi_time t = {vpiSimTime, 0, delay, 0.0};
    memset(&cb, 0, sizeof cb);
    cb.reason = reason;
    cb.cb_rtn = rtn;
    cb.time = &t;
    vpi_register_cb(&cb);
}

static vpiHandle on_change(vpiHandle h, PLI_INT32 (*rtn)(p_cb_data)) {
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbValueChange;
    cb.cb_rtn = rtn;
    cb.obj = h;
    cb.time = &simtime;
    cb.value = &intval;
    return vpi_register_cb(&cb);
}

static PLI_INT32 b_changed(p_cb_data cb) {
    printf("T|b %d at %u\n", cb->value->value.integer, cb->time->low);
    vpi_remove_cb(hb);
    return 0;
}

static PLI_INT32 a_changed(p_cb_data cb) {
    if (cb->value->value.integer != 1)
        return 0;
    vpi_remove_cb(ha);
    hb = on_change(b, b_changed);
    return 0;
}

static PLI_INT32 rw(p_cb_data cb) {
    s_vpi_value v;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    (void)cb;
    v.format = vpiIntVal;
    v.value.integer = step % 2;
    vpi_put_value(a, &v, &t, vpiInertialDelay);
    vpi_put_value(b, &v, &t, vpiInertialDelay);
    return 0;
}

static PLI_INT32 tick(p_cb_data cb) {
    (void)cb;
    at(rw, cbReadWriteSynch, 0);
    if (++step < 3)
        at(tick, cbAfterDelay, 10);
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    (void)cb;
    a = vpi_handle_by_name("top.a", NULL);
    b = vpi_handle_by_name("top.b", NULL);
    ha = on_change(a, a_changed);
    at(tick, cbAfterDelay, 10);
    return 0;
}

static void boot(void) { at(start, cbStartOfSimulation, 0); }

void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

const TOP_SV: &str = "\
module top;
  logic a = 0, b = 0;
  initial #40 $finish;
endmodule
";

/// A scratch directory holding the compiled driver and `top.sv`.
fn setup() -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("xezim_vpi_put_batch_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = dir.join("drv.c");
    let so = dir.join("drv.so");
    std::fs::write(&c, DRIVER_C).unwrap();
    std::fs::write(dir.join("top.sv"), TOP_SV).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let mut cc = Command::new("cc");
    cc.args(["-shared", "-fPIC", "-Wall", "-I"]).arg(&include);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let ok = cc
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
fn zero_delay_puts_of_a_slot_land_before_value_change_routines() {
    let (dir, so) = setup();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .args(["--no-cache", "-s", "top", "top.sv"])
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(lines, ["T|b 0 at 20"], "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
