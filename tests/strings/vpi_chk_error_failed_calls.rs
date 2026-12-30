//! IEEE 1800-2023 §36.10.1, §38.2: `vpi_chk_error` returns a nonzero
//! severity when the previous VPI routine call resulted in an error.
//! A `vpi_handle_by_name` for a name that does not exist and a
//! `vpi_get` on a NULL handle both failed silently: NULL / vpiUndefined
//! with `vpi_chk_error` answering 0.

use std::path::{Path, PathBuf};
use std::process::Command;

const C_SRC: &str = r#"
#include <stdio.h>
#include "vpi_user.h"
static PLI_INT32 cb(p_cb_data d) {
    (void)d;
    s_vpi_error_info ei;
    vpiHandle h = vpi_handle_by_name("top.nonexistent_xyz", NULL);
    PLI_INT32 e1 = vpi_chk_error(&ei);
    printf("CHK|hnull=%d e1=%d msg=%s\n", h == NULL, (int)e1, e1 ? ei.message : "");
    PLI_INT32 bad = vpi_get(vpiSize, NULL);
    PLI_INT32 e2 = vpi_chk_error(&ei);
    printf("CHK|bad=%d e2=%d msg=%s\n", (int)bad, (int)e2, e2 ? ei.message : "");
    vpiHandle w = vpi_handle_by_name("top.w", NULL);
    printf("CHK|wnull=%d size=%d e3=%d\n", w == NULL,
           (int)vpi_get(vpiSize, w), (int)vpi_chk_error(NULL));
    return 0;
}
static void reg(void) {
    s_cb_data c = {0};
    c.reason = cbEndOfSimulation;
    c.cb_rtn = cb;
    vpi_register_cb(&c);
}
void (*vlog_startup_routines[])(void) = {reg, 0};
"#;

#[test]
fn failed_vpi_calls_are_reported_by_vpi_chk_error() {
    let dir: PathBuf = {
        let made = Command::new("mktemp")
            .arg("-d")
            .arg(std::env::temp_dir().join("xezim_vpi_chk_error.XXXXXX"))
            .output()
            .expect("mktemp");
        PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end())
    };
    let c = dir.join("chk.c");
    let so = dir.join("chk.so");
    std::fs::write(&c, C_SRC).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-Wall", "-Werror", "-I"])
        .arg(&include)
        .arg(&c)
        .arg("-o")
        .arg(&so)
        .status()
        .expect("cc")
        .success();
    assert!(ok, "cc failed");
    std::fs::write(
        dir.join("top.sv"),
        "module top; logic [7:0] w = 8'h5A; \
         initial begin #10; $finish; end endmodule\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .arg("--vpi-lib")
        .arg(&so)
        .args(["--no-cache", "-s", "top", "top.sv"])
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // vpiError is 3; the message names the failed call.
    assert!(text.contains("CHK|hnull=1 e1=3"), "{text}");
    assert!(text.contains("no object named 'top.nonexistent_xyz'"), "{text}");
    assert!(text.contains("CHK|bad=-1 e2=3"), "{text}");
    assert!(text.contains("CHK|wnull=0 size=8 e3=0"), "{text}");
}
