//! §26.3, §12.7.1: a `for (int i ...)` loop whose body calls package-scoped
//! functions (`pcl_pkg::in_window(i)`, `win[pcl_pkg::win_idx(i)] <= ...`).
//! The loop gate looked callees up only by their bare name, so such a call
//! sent the whole loop to the interpreter (For_init_vardecl). The expected
//! lines are Verilator's.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn package_calls_in_a_for_loop_body_keep_the_loop_compiled() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/pkg_call_loop.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "pcl_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run package-call loop workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "package-call loop workload failed:\n{text}"
    );
    for line in [
        "reset: win=c94cb21c rest=00000000",
        "loaded: win=971bd0b0 rest=3700a023",
        "PKG_CALL_LOOP_DONE",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in package-call loop output:\n{text}"
        );
    }
    assert!(
        !text
            .lines()
            .any(|l| l.contains("reason=For_init_vardecl") && l.contains("scope=u")),
        "the package-call loops fell back to the interpreter:\n{text}"
    );
}
