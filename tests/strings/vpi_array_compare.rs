//! IEEE 1800-2023 §38.3: `vpi_compare_objects` identifies the same array
//! object regardless of whether the caller found it by hierarchical name or
//! by iterating the parent scope. A descending fixed array previously used the
//! declared left-bound element as the handle's representative storage id, while
//! the iterator used the lowest-index storage element; the two compared as
//! different objects.
//!
//! tests/dpi/vpi_array_compare.c checks both a descending and an ascending
//! array, and also checks that two distinct arrays still compare unequal.

use std::path::Path;
use std::process::Command;

#[test]
fn vpi_array_handles_compare_by_object() {
    let stem = "vpi_array_compare";
    let dir = std::env::temp_dir().join(format!("xezim_{}_{}", stem, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let so = dir.join(format!("{stem}.so"));

    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC", "-Wall", "-Werror", "-I"])
        .arg(root.join("include"))
        .arg(root.join(format!("tests/dpi/{stem}.c")))
        .arg("-o")
        .arg(&so);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let ok = cc.status().expect("failed to launch cc").success();
    assert!(ok, "cc failed for {stem}.c");

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .args(["-s", "top", "--no-cache"])
        .arg(root.join(format!("tests/dpi/{stem}.sv")))
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);

    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "xezim failed:\n{text}");
    assert!(!text.contains("FAIL:"), "VPI check failed:\n{text}");
    for line in [
        "CHK|top.down same=1 again=1",
        "CHK|top.up same=1 again=1",
        "CHK|distinct=0",
    ] {
        assert!(text.contains(line), "missing `{line}`:\n{text}");
    }
}
