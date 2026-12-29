//! IEEE 1800 §33.7 (and §21.2.1): `%l`/`%L` print the `library.cell`
//! binding of the module instance containing the display, consuming no
//! argument, and a `vpiModule` answers the string properties
//! `vpiLibrary`, `vpiCell` and `vpiConfig`. `%l` printed literally and
//! `vpi_get_str(vpiLibrary, module)` returned NULL (the shipped
//! `vpi_user.h` had no such define either).

use std::path::{Path, PathBuf};
use std::process::Command;

const SHOW_C: &str = r###"#include <stdio.h>
#include <string.h>
#include "sv_vpi_user.h"
static const char *S(const char *s) { return s ? s : "NULL"; }
static PLI_INT32 show(PLI_BYTE8 *ud) {
    (void)ud;
    const char *names[] = {"top", "top.u", "top.u.r"};
    for (int i = 0; i < 3; i++) {
        vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)names[i], NULL);
        char lib[64], cell[64], cfg[64];
        snprintf(lib, sizeof lib, "%s", h ? S(vpi_get_str(vpiLibrary, h)) : "NULL");
        snprintf(cell, sizeof cell, "%s", h ? S(vpi_get_str(vpiCell, h)) : "NULL");
        snprintf(cfg, sizeof cfg, "%s", h ? S(vpi_get_str(vpiConfig, h)) : "NULL");
        vpi_printf("LB|%s lib=%s cell=%s cfg=[%s]\n", names[i], lib, cell, cfg);
    }
    return 0;
}
static void boot(void) {
    s_vpi_systf_data d;
    memset(&d, 0, sizeof d);
    d.type = vpiSysTask;
    d.tfname = (PLI_BYTE8 *)"$show_binding";
    d.calltf = show;
    vpi_register_systf(&d);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"###;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_lb_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn percent_l_and_vpi_binding_information() {
    let d = scratch("bind");
    std::fs::write(d.join("show.c"), SHOW_C).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let so = d.join("show.so");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-I"])
        .arg(&include)
        .arg(d.join("show.c"))
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed");
    std::fs::write(
        d.join("top.sv"),
        "\
module sub;
  logic r;
  initial $display(\"LB|sub l=[%l] L=[%L] m=[%m]\");
endmodule
module top;
  sub u ();
  initial begin
    #1;
    $display(\"LB|top l=[%l] m=[%m] s=%s\", $sformatf(\"[%l]\"));
    $show_binding;
    $finish;
  end
endmodule
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--no-cache",
            "--vpi-lib",
            so.to_str().unwrap(),
            "-s",
            "top",
            "top.sv",
        ])
        .current_dir(&d)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    let mut got: Vec<&str> = text.lines().filter(|l| l.starts_with("LB|")).collect();
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "LB|sub l=[work.sub] L=[work.sub] m=[top.u]",
            "LB|top l=[work.top] m=[top] s=[work.top]",
            "LB|top lib=work cell=top cfg=[]",
            "LB|top.u lib=work cell=sub cfg=[]",
            // A variable is not a vpiModule: no binding properties.
            "LB|top.u.r lib=NULL cell=NULL cfg=[NULL]",
        ],
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
