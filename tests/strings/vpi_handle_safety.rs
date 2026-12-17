//! Regression test for VPI handle lifetime tracking and double-free safety (#1932).

use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join(format!("xezim_{tag}.XXXXXX")))
        .output()
        .expect("failed to launch mktemp");
    assert!(made.status.success(), "{made:?}");
    PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end())
}

fn shared_lib(dir: &Path, stem: &str, src: &str) -> PathBuf {
    let c = dir.join(format!("{stem}.c"));
    let so = dir.join(format!("{stem}.so"));
    std::fs::write(&c, src).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "gcc".into()))
        .args(["-shared", "-fPIC", "-Wall", "-Werror", "-I"])
        .arg(&include)
        .arg(&c)
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for {}", c.display());
    so
}

#[test]
fn vpi_double_free_and_stale_handle_are_rejected() {
    let dir = scratch("vpi_handle_safety");
    let c_src = r#"
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static PLI_INT32 cb_start(p_cb_data cb_data) {
    (void)cb_data;
    vpiHandle h = vpi_handle_by_name("top.sig", NULL);
    if (!h) {
        printf("FAIL: handle_by_name returned NULL\n");
        return 0;
    }
    PLI_INT32 first = vpi_free_object(h);
    PLI_INT32 second = vpi_free_object(h);
    PLI_INT32 stale_type = vpi_get(vpiType, h);

    vpiHandle it = vpi_iterate(vpiModule, NULL);
    PLI_INT32 iter_free = vpi_free_object(it);
    vpiHandle stale_scan = vpi_scan(it);

    printf("CHK|first=%d|second=%d|stale_type=%d|iter_free=%d|stale_scan=%d\n",
           first, second, stale_type, iter_free, stale_scan == NULL ? 1 : 0);
    return 0;
}

static void register_cbs(void) {
    s_cb_data cb;
    memset(&cb, 0, sizeof(cb));
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = cb_start;
    vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = { register_cbs, NULL };
"#;
    let so = shared_lib(&dir, "vpi_handle_safety", c_src);
    let sv_path = dir.join("top.sv");
    std::fs::write(
        &sv_path,
        "module top; logic sig; initial sig = 1'b1; endmodule\n",
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .arg(&sv_path)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("CHK|first=1|second=0|stale_type=-1|iter_free=1|stale_scan=1"),
        "unexpected output:\n{stdout}\nstderr:\n{stderr}"
    );
}
