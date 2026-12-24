//! IEEE 1800-2023 §9.4.2, §10.3: a VPI put that reaches an `always @(*)`
//! through continuous assignments wakes it. An assignment's write belongs to
//! no process, so it is not the block's own write even when that block was
//! the last process to run. cocotb writes its inputs this way.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Toggles `top.clk` every 5 ns. Each rise asks for a cbReadWriteSynch,
/// which puts that cycle's `rst` and `incr` with vpiInertialDelay and no
/// delay: five cycles of reset, then `incr` for four cycles.
const DRIVER_C: &str = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static vpiHandle clk, rst, incr, q;
static int half, cycle;

static void at(PLI_INT32 (*rtn)(p_cb_data), int reason, unsigned delay) {
    s_cb_data cb;
    s_vpi_time t = {vpiSimTime, 0, delay, 0.0};
    memset(&cb, 0, sizeof cb);
    cb.reason = reason;
    cb.cb_rtn = rtn;
    cb.time = &t;
    vpi_register_cb(&cb);
}

static void put(vpiHandle h, int value) {
    s_vpi_value v;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    v.format = vpiIntVal;
    v.value.integer = value;
    vpi_put_value(h, &v, &t, vpiInertialDelay);
}

static PLI_INT32 drive(p_cb_data cb) {
    (void)cb;
    if (cycle == 5)
        put(rst, 0);
    if (cycle == 25)
        put(incr, 1);
    if (cycle == 29)
        put(incr, 0);
    return 0;
}

static PLI_INT32 clk_changed(p_cb_data cb) {
    if (cb->value->value.integer == 1) {
        cycle++;
        at(drive, cbReadWriteSynch, 0);
    }
    return 0;
}

static PLI_INT32 tick(p_cb_data cb) {
    (void)cb;
    if (half == 64) {
        s_vpi_value v;
        v.format = vpiIntVal;
        vpi_get_value(q, &v);
        printf("T|q %d\n", v.value.integer);
        vpi_control(vpiFinish, 0);
        return 0;
    }
    put(clk, ++half % 2);
    at(tick, cbAfterDelay, 5);
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    static s_vpi_time simtime = {vpiSimTime, 0, 0, 0.0};
    static s_vpi_value intval = {vpiIntVal, {0}};
    s_cb_data change;
    (void)cb;
    clk = vpi_handle_by_name("top.clk", NULL);
    rst = vpi_handle_by_name("top.rst", NULL);
    incr = vpi_handle_by_name("top.incr", NULL);
    q = vpi_handle_by_name("top.q", NULL);
    memset(&change, 0, sizeof change);
    change.reason = cbValueChange;
    change.cb_rtn = clk_changed;
    change.obj = clk;
    change.time = &simtime;
    change.value = &intval;
    vpi_register_cb(&change);
    put(clk, 0);
    put(rst, 1);
    put(incr, 0);
    at(tick, cbAfterDelay, 5);
    return 0;
}

static void boot(void) { at(start, cbStartOfSimulation, 0); }

void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

/// A counter that `incr` reaches directly (`+define+DIRECT`) or through two
/// continuous assignments and a packed struct port.
const TOP_SV: &str = "\
package p;
  typedef struct packed {logic a; logic b;} in_t;
endpackage
module core(input wire clk, input wire rst, input wire incr, output logic [3:0] q);
  logic [3:0] nxt;
  logic ld;
  always @(*) begin
    logic [3:0] n;
    logic l;
    n = q;
    l = '0;
    if (incr) begin
      n = n + 4'h1;
      l = '1;
    end
    nxt = n;
    ld = l;
  end
  always_ff @(posedge clk)
    if (rst) q <= 4'hd;
    else if (ld) q <= nxt;
endmodule
module mid(input wire clk, input wire rst, input p::in_t h, output logic [3:0] q);
  logic incr;
  assign incr = h.b;
  core u(.*);
endmodule
module top(input wire clk, input wire rst, input logic incr, output logic [3:0] q);
`ifdef DIRECT
  core u(.*);
`else
  p::in_t h;
  assign h.a = 1'b0;
  assign h.b = incr;
  mid m(.clk, .rst, .h, .q);
`endif
endmodule
";

/// A scratch directory holding the compiled driver and `top.sv`.
fn setup(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "xezim_vpi_put_assign_{tag}_{}",
        std::process::id()
    ));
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

/// `q` starts at `d` and counts the four cycles of `incr`.
fn check(tag: &str, args: &[&str]) {
    let (dir, so) = setup(tag);
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .args(["--no-cache", "-s", "top", "top.sv"])
        .args(args)
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(lines, ["T|q 1"], "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_put_through_continuous_assignments_wakes_a_combinational_block() {
    check("nets", &[]);
}

#[test]
fn a_put_straight_to_a_combinational_block_wakes_it() {
    check("direct", &["-D", "DIRECT"]);
}
