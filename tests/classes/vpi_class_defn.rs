//! IEEE 1800-2023 §8.25 / §8.20: a `vpiClassDefn`'s child iterators report
//! class-body parameters as local and enumerate the class's methods.
//!
//! - `vpiParameter` on the class defn yields each class-body `parameter` /
//!   `localparam` with `vpiLocalParam == 1` (§8.25: a class-body parameter is
//!   local; it cannot be changed by a derived class).
//! - `vpiTaskFunc` (and the `vpiFunction` / `vpiTask` splits) yields the
//!   methods. `vpiVirtual` is 0 for a non-virtual `:final` method and 1 for a
//!   virtual / pure-virtual one (§8.20).
//!
//! tests/dpi/vpi_class_defn.c walks the class defn and prints `C|...` lines.

use std::path::Path;
use std::process::Command;

#[test]
fn class_defn_parameter_is_local_and_methods_enumerated() {
    let dir = std::env::temp_dir().join(format!("xezim_vpi_class_defn_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let so = dir.join("vpi_class_defn.so");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-Wall", "-Werror", "-I"])
        .arg(root.join("include"))
        .arg(root.join("tests/dpi/vpi_class_defn.c"))
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for vpi_class_defn.c");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .args(["--no-cache", "-s", "top"])
        .arg(root.join("tests/dpi/vpi_class_defn.sv"))
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "xezim failed:\n{text}");
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("C|")).collect();
    let expected = [
        "C|class inspected_c type 652",
        "C|param P type 41 local 1",
        "C|method f type 20 virtual 0",
        "C|method g type 20 virtual 1",
        "C|method t type 59 virtual 0",
        "C|vpiFunction: f g",
        "C|vpiTask: t",
    ];
    assert_eq!(got, expected, "full output:\n{text}");
}