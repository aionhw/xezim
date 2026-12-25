//! §38.36.3 cbStartOfSave, cbEndOfSave, cbStartOfRestart and cbEndOfRestart,
//! with `vpi_put_data` (§38.31) and `vpi_get_data` (§38.9).

use super::vpi_callbacks::{lines_with, scratch, shared_lib};
use std::path::Path;
use std::process::Command;

const SAVE_C: &str = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static PLI_INT32 on_restart(p_cb_data cb) {
    char buf[12];
    int id = (int)(long)cb->user_data;
    int n, warn, put;
    memset(buf, '#', sizeof buf);
    n = vpi_get_data(id, buf, 2);
    vpi_printf("SR %s id=%d t=%u n=%d %.2s", cb->reason == cbStartOfRestart ? "restart" : "restarted",
               id, cb->time->low, n, buf);
    n = vpi_get_data(id, buf, 8);
    warn = vpi_chk_error(NULL) == vpiWarning;
    put = vpi_put_data(id, buf, 1);
    vpi_printf(" n=%d %s pad=%d warn=%d put=%d at=%s\n", n, buf, buf[7] == 0, warn, put,
               vpi_get_str(vpiSaveRestartLocation, NULL));
    return 0;
}

static PLI_INT32 on_save(p_cb_data cb) {
    s_cb_data r;
    int start = cb->reason == cbStartOfSave;
    int id = vpi_get(vpiSaveRestartID, NULL);
    int n = vpi_put_data(id, start ? "abc" : "xyz", 3);
    n += vpi_put_data(id, start ? "de" : "uv", 2);
    vpi_printf("SR %s id=%d n=%d bad=%d get=%d\n", start ? "save" : "saved", id, n,
               (int)vpi_put_data(99, "a", 1), (int)vpi_get_data(id, (char *)&r, 1));
    memset(&r, 0, sizeof r);
    r.reason = start ? cbStartOfRestart : cbEndOfRestart;
    r.cb_rtn = on_restart;
    r.user_data = (PLI_BYTE8 *)(long)id;
    vpi_register_cb(&r);
    return 0;
}

static PLI_INT32 on_end(p_cb_data cb) {
    vpi_printf("SR end t=%u\n", cb->time->low);
    return 0;
}

static void boot(void) {
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbEndOfSimulation;
    cb.cb_rtn = on_end;
    vpi_register_cb(&cb);
    cb.cb_rtn = on_save;
    cb.reason = cbStartOfSave;
    vpi_register_cb(&cb);
    cb.reason = cbEndOfSave;
    vpi_register_cb(&cb);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

fn xezim(dir: &Path, so: &Path, extra: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(so)
        .args(["--no-cache", "-s", "top"])
        .args(extra)
        .arg("top.sv")
        .current_dir(dir)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

const RESTART: [&str; 2] = [
    "SR restart id=1 t=5 n=2 ab n=3 cde pad=1 warn=1 put=0 at=c.ckpt",
    "SR restarted id=2 t=5 n=2 xy n=3 zuv pad=1 warn=1 put=0 at=c.ckpt",
];

/// The data and the restart callbacks reach another process, where the
/// callbacks of the start-up routines are gone after the restart.
#[test]
fn a_restore_runs_the_saved_restart_callbacks() {
    let dir = scratch("saverestore");
    let so = shared_lib(&dir, SAVE_C);
    std::fs::write(
        dir.join("top.sv"),
        "module top; initial begin #5 $save(\"c.ckpt\"); #5 $finish; end endmodule\n",
    )
    .unwrap();
    let first = xezim(&dir, &so, &[]);
    assert_eq!(
        lines_with(&first, &["SR "]),
        ["SR save id=1 n=5 bad=0 get=0", "SR saved id=2 n=5 bad=0 get=0", "SR end t=10"],
        "{first}"
    );
    let second = xezim(&dir, &so, &["--restore", "c.ckpt"]);
    // The routine starts before the state is replaced, at this run's time 0.
    let start = RESTART[0].replace("t=5", "t=0");
    assert_eq!(
        lines_with(&second, &["SR "]),
        [start.as_str(), RESTART[1]],
        "{second}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `$restart` in the run that saved: each restart callback runs once.
#[test]
fn a_restart_in_the_same_run_runs_them_once() {
    let dir = scratch("saverestart");
    let so = shared_lib(&dir, SAVE_C);
    std::fs::write(
        dir.join("top.sv"),
        r#"module top;
  integer f;
  initial begin
    #5 $save("c.ckpt");
    #5;
    f = $fopen("again", "r");
    if (f == 0) begin
      f = $fopen("again", "w");
      $fclose(f);
      $restart("c.ckpt");
      #1;
    end
    #5 $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let out = xezim(&dir, &so, &[]);
    let start = RESTART[0].replace("t=5", "t=10");
    assert_eq!(
        lines_with(&out, &["SR "]),
        [
            "SR save id=1 n=5 bad=0 get=0",
            "SR saved id=2 n=5 bad=0 get=0",
            start.as_str(),
            RESTART[1],
        ],
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
