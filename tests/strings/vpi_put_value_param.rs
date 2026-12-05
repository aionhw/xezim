use std::path::{Path, PathBuf};
use std::process::Command;

/// Build `tests/dpi/<fixture>.c`, run `<fixture>.sv` with it and return the
/// transcript.
fn run_fixture(fixture: &str) -> String {
    let scratch = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join("xezim-vpi-put-value-param.XXXXXX"))
        .output()
        .expect("failed to launch mktemp");
    assert!(scratch.status.success(), "{scratch:?}");
    let dir = PathBuf::from(String::from_utf8(scratch.stdout).unwrap().trim_end());
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = root.join("tests/dpi").join(fixture);
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC", "-Wall", "-Wextra", "-Werror"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(root.join("include"))
        .arg(fixture.with_extension("c"))
        .args(["-o", "param.so"])
        .current_dir(&dir)
        .output()
        .expect("failed to launch C compiler");
    assert!(built.status.success(), "{built:?}");

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--dpi-lib", "./param.so", "-s", "top"])
        .arg(fixture.with_extension("sv"))
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    std::fs::remove_dir_all(dir).unwrap();
    let output = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{output}");
    assert!(!output.contains("VPI FAIL:"), "{output}");
    assert!(
        output.lines().any(|line| line == "VPI_PARAMETER_PASS"),
        "{output}"
    );
    output
}

/// IEEE 1800-2023 §37.28, §38.34 and §38.35.
#[test]
fn vpi_put_value_rejects_parameters_and_their_selects() {
    run_fixture("vpi_put_value_param");
}

/// §37.28 and §38.34: parameters of packages, interfaces, generate blocks and
/// specify blocks, and members of structure parameters, whose handles come
/// from the signal table rather than the object model.
#[test]
fn vpi_put_value_rejects_parameters_in_every_scope_and_their_members() {
    run_fixture("vpi_put_value_param_paths");
}
