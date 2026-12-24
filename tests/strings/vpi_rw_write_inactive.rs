//! IEEE 1800-2023 §4.4.2.3: a process that a cbReadWriteSynch write wakes and
//! that then executes `#0` resumes in the same time slot. It used to stay
//! parked until the next slot, or for good when nothing else was scheduled,
//! which stalled UVM phases under cocotb.

use std::path::Path;
use std::process::Command;

/// Each round registers a cbReadWriteSynch from a value change of `top.b`,
/// the way cocotb writes in answer to a `ValueChange`.
const DRIVER_C: &str = r#"
#include <string.h>
#include "vpi_user.h"

static int round_no = 0;

static PLI_INT32 rw(p_cb_data cb) {
    (void)cb;
    s_vpi_value val;
    val.format = vpiIntVal;
    val.value.integer = ++round_no;
    vpi_put_value(vpi_handle_by_name((PLI_BYTE8 *)"top.a", NULL), &val, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 arm(p_cb_data unused) {
    (void)unused;
    s_cb_data cb;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    if (round_no == 3) return 0;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbReadWriteSynch;
    cb.cb_rtn = rw;
    cb.time = &t;
    vpi_register_cb(&cb);
    return 0;
}

static PLI_INT32 start(p_cb_data unused) {
    s_cb_data cb;
    s_vpi_time t = {vpiSuppressTime, 0, 0, 0.0};
    s_vpi_value v;
    v.format = vpiSuppressVal;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbValueChange;
    cb.cb_rtn = arm;
    cb.time = &t;
    cb.value = &v;
    cb.obj = vpi_handle_by_name((PLI_BYTE8 *)"top.b", NULL);
    vpi_register_cb(&cb);
    return arm(unused);
}

static void boot(void) {
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = start;
    vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

/// `LATER` is work in a later slot, or nothing.
const TOP_SV: &str = r#"
module top;
  int a = 0, b = 0;
  initial for (int k = 1; k < 4; k++) begin
    wait (a >= k);
    #0;
    $display("T|%0d|%0t", k, $time);
    b = k;
  end
  LATER
endmodule
"#;

#[test]
fn zero_delay_after_a_read_write_synch_write_stays_in_the_slot() {
    let dir = std::env::temp_dir().join(format!("xezim_vpi_rw_inactive_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("drv.c"), DRIVER_C).unwrap();
    let ok = Command::new("cc")
        .args(["-shared", "-fPIC", "-Wall", "-I"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["drv.c", "-o", "drv.so"])
        .current_dir(&dir)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed");
    for later in ["", "initial #50 $display(\"later\");"] {
        std::fs::write(dir.join("top.sv"), TOP_SV.replace("LATER", later)).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--vpi-lib", "./drv.so", "--no-cache", "-s", "top", "top.sv"])
            .current_dir(&dir)
            .output()
            .expect("failed to launch xezim");
        let text = String::from_utf8_lossy(&out.stdout);
        let got: Vec<_> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(
            got,
            ["T|1|0", "T|2|0", "T|3|0"],
            "later = {later:?}\n{text}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
