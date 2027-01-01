//! §16.15: a `default disable iff` that stands after an assertion of its
//! generate block guards that assertion in place of the module's default.
//! The assertion had kept the last result of the module's guard (§16.12),
//! which holds as long as that guard's variables do, and stayed disabled
//! after its own guard had ended.
//!
//! Verilator 5.046 gives the same rows with the block's guard written out in
//! both assertions; it allows one default per module.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_late_default_replaces_the_remembered_guard() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/late_default_disable.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", source.to_str().unwrap()])
        .arg("--no-cache")
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{text}");
    let times = |name: &str| -> Vec<&str> {
        text.lines()
            .filter_map(|l| l.strip_prefix(name)?.strip_suffix(" pass"))
            .collect()
    };
    assert_eq!(times("a_top "), ["5", "25", "35"], "{text}");
    assert_eq!(times("a_early "), ["5", "15", "35", "45"], "{text}");
    assert_eq!(times("a_late "), ["5", "15", "35", "45"], "{text}");
    assert!(!text.lines().any(|l| l.ends_with(" fail")), "{text}");
}
