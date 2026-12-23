//! Shared CLI harness for the procedural assignment probes.

use std::process::Command;

pub(super) fn run(tag: &str, src: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!(
        "xezim_assign_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).expect("create isolated assignment test directory");
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "-s", "top", "tb.sv"])
        .output();
    std::fs::remove_dir_all(dir).unwrap();
    let output = output.expect("run xezim");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{tag} failed with {}\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("R|"))
        .map(|result| result.trim().to_owned())
        .collect()
}
