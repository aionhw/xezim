//! §26.3, §23.9: the body of an inlined package function reads its own
//! package's variables and parameters (`pcs_pkg::lim`), never a same-named
//! variable of the calling module or instance, in a `for` loop, in a single
//! call and in `always_comb`. §13.4.1, §11.8.2: a `pcs_pkg::rl(k)` call has
//! its declared `real` return type, so `1000 / pcs_pkg::rl(k)` divides as
//! reals and `a * 3 + pcs_pkg::rl(k)` adds as reals. The expected lines are
//! Verilator's.

use std::path::PathBuf;
use std::process::Command;

fn run() -> String {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/pkg_call_scope.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "pcs_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .output()
        .expect("run package-call scope workload");
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "package-call scope workload failed:\n{text}"
    );
    assert!(
        text.lines().any(|l| l == "PKG_CALL_SCOPE_DONE"),
        "package-call scope workload did not finish:\n{text}"
    );
    text
}

fn expect(text: &str, lines: &[&str]) {
    for line in lines {
        assert!(
            text.lines().any(|l| l == *line),
            "missing `{line}` in package-call scope output:\n{text}"
        );
    }
}

#[test]
fn inlined_package_function_reads_its_own_package_variables() {
    let text = run();
    expect(
        &text,
        &[
            "leaf: -250102204 -784545548 189752488 6008 242 18",
            "leaf: 784833140 -439567100 1224687832 9008 243 21",
            "top: b=6 f=-784545548",
            "top: b=9 f=-439567100",
            "comb: ca=7 cb=998722498",
            "comb after: ca=10 cb=1933931802",
            "comb: ca=10 cb=1933931802",
            "comb after: ca=13 cb=-1425826190",
        ],
    );
}

#[test]
fn package_function_call_has_its_declared_return_type() {
    let text = run();
    expect(
        &text,
        &["ret: a=1693952475 d=10356 q=000067eaa9a7142a", "one: e=667"],
    );
    assert_eq!(
        text.lines()
            .filter(|l| *l == "ret: a=1693952475 d=10356 q=000067eaa9a7142a")
            .count(),
        2,
        "the real-return line is not printed twice:\n{text}"
    );
}
