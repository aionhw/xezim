//! IEEE 1800-2017 Clause 40.5.3: coverage operations and status queries.
//! Start/stop/reset/check use a module or assertion handle, or NULL;
//! merge/save use a database name; `vpi_get` reads covered/max/count on a
//! module/instance handle or the global NULL handle.

use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn vpi_coverage_controls_round_trip() {
    let c = r#"
#include <string.h>
#include "vpi_user.h"
#include "sv_vpi_user.h"

static int errors = 0;
static vpiHandle instance;
static vpiHandle assertion;

#define CHECK(cond, msg)                                                    \
    do {                                                                    \
        if (!(cond)) {                                                      \
            vpi_printf("FAIL: %s\n", (msg));                                \
            errors++;                                                       \
        }                                                                   \
    } while (0)

static PLI_INT32 on_end(p_cb_data d) {
    (void)d;
    PLI_INT32 covered = vpi_get(vpiCovered, instance);
    PLI_INT32 covered_max = vpi_get(vpiCoveredMax, instance);
    PLI_INT32 covered_count = vpi_get(vpiCoveredCount, instance);
    PLI_INT32 global_covered = vpi_get(vpiCovered, NULL);
    CHECK(covered >= 0 && covered_max >= covered && covered_count >= covered, "instance coverage query");
    CHECK(global_covered >= covered, "global coverage query");

    PLI_INT32 start = vpi_control(vpiCoverageStart, vpiStatementCoverage, instance);
    vpi_control(vpiCoverageStart, vpiAssertCoverage, assertion);
    PLI_INT32 reset = vpi_control(vpiCoverageReset, vpiStatementCoverage, NULL);
    PLI_INT32 stop = vpi_control(vpiCoverageStop, vpiStatementCoverage, NULL);
    PLI_INT32 check = vpi_control(vpiCoverageCheck, vpiStatementCoverage, NULL);
    PLI_INT32 save = vpi_control(vpiCoverageSave, vpiStatementCoverage, "vpi_cov_db");
    PLI_INT32 merge = vpi_control(vpiCoverageMerge, vpiStatementCoverage, "vpi_cov_db");

    vpi_printf("QUERY covered=%d max=%d count=%d global=%d\n",
               covered, covered_max, covered_count, global_covered);
    vpi_printf("STATUS start=%d reset=%d stop=%d check=%d save=%d merge=%d\n",
               start, reset, stop, check, save, merge);
    vpi_printf("ERRORS=%d\n", errors);
    return 0;
}

static PLI_INT32 on_start(p_cb_data d) {
    instance = vpi_handle_by_name("top.u0", NULL);
    CHECK(instance != NULL, "instance handle");
    assertion = vpi_handle_by_name("top.A", NULL);
    CHECK(assertion != NULL, "assertion handle");

    s_cb_data end;
    memset(&end, 0, sizeof end);
    end.reason = cbEndOfSimulation;
    end.cb_rtn = on_end;
    vpi_register_cb(&end);
    return 0;
}

static void register_start(void) {
    s_cb_data data;
    memset(&data, 0, sizeof data);
    data.reason = cbStartOfSimulation;
    data.cb_rtn = on_start;
    vpi_register_cb(&data);
}

void (*vlog_startup_routines[])(void) = { register_start, 0 };
"#;
    let sv = r#"
module sub;
    reg [1:0] x = 0;
    initial begin
        x = 1;
        x = 2;
    end
endmodule

module top;
    bit clk = 0;
    always #5 clk = ~clk;
    A: assert property (@(posedge clk) 1);
    sub u0();
    initial begin
        #1 $finish;
    end
endmodule
"#;
    let log = run_vpi("coverage_controls", c, sv);
    assert!(log.contains("ERRORS=0"), "C checks failed:\n{log}");
    assert!(
        log.contains("QUERY covered=2 max=2 count=2 global=4"),
        "unexpected coverage query counts:\n{log}"
    );
    assert!(
        log.contains("STATUS start=1 reset=1 stop=1 check=0 save=1 merge=1"),
        "unexpected coverage statuses:\n{log}"
    );
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_vpicov_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_vpi(tag: &str, c: &str, sv: &str) -> String {
    let dir = scratch(tag);
    let c_path = dir.join("test.c");
    let so_path = dir.join("test.so");
    let sv_path = dir.join("top.sv");
    std::fs::write(&c_path, c).unwrap();
    std::fs::write(&sv_path, sv).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let cc = std::env::var_os("CC").unwrap_or_else(|| "clang".into());
    let mut cc_args = vec!["-shared", "-fPIC", "-Wall"];
    if cfg!(target_os = "macos") {
        cc_args.push("-Wl,-undefined,dynamic_lookup");
    }
    cc_args.push("-I");
    let ok = Command::new(cc)
        .args(cc_args)
        .arg(&include)
        .arg(&c_path)
        .arg("-o")
        .arg(&so_path)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for {tag}");

    let _ = std::fs::remove_file(dir.join("cov.json"));
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so_path)
        .args(["--code-coverage=stmt", "--no-cache", "-s", "top"])
        .arg(&sv_path)
        .current_dir(&dir)
        .env("XEZIM_COV_DB", dir.join("cov.json"))
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{tag} failed:\n{text}");
    let _ = std::fs::remove_dir_all(&dir);
    text
}
