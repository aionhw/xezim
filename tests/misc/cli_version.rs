//! `--version` and `-version`, the spellings other simulators and build
//! scripts use, print what `-V` prints and exit 0. A tool policy, outside
//! IEEE 1800-2023.
use std::process::Command;

fn xezim(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn long_version_spellings_match_dash_v() {
    let (ok, expected, stderr) = xezim(&["-V"]);
    assert!(ok, "{stderr}");
    assert!(
        expected.starts_with("xezim version ")
            && expected.contains("\ngit ")
            && expected.contains("\ntag "),
        "{expected}"
    );
    // First on the line, and after another flag, which goes past the
    // informational fast path.
    for args in [
        &["--version"][..],
        &["-version"],
        &["--no-cache", "--version"],
        &["--no-cache", "-version"],
    ] {
        let (ok, stdout, stderr) = xezim(args);
        assert!(ok, "{args:?}: {stderr}");
        assert_eq!(stdout, expected, "{args:?}");
        assert!(!stderr.contains("unknown flag"), "{args:?}: {stderr}");
    }
    let (_, _, help) = xezim(&["--help"]);
    assert!(help.contains("-V, --version, -version"), "{help}");
}
