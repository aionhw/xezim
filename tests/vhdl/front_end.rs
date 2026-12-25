//! The VHDL front end: `.vhd`/`.vhdl` files reach the VHDL parser, syntax
//! errors are reported at their source location, `--work=` names the
//! design library of the files that follow, and `--std=` accepts VHDL-2008.

use std::path::PathBuf;
use std::process::{Command, Output};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vhdl")
}

fn xezim(args: &[&str], env: &[(&str, &str)]) -> (Output, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--ena-vhd")
        .current_dir(dir())
        .arg("--no-cache")
        .args(args)
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out, text)
}

/// A syntax error fails the run with `file:line:col: error:` at the
/// offending token, the source line and a caret.
#[test]
fn syntax_error_is_located() {
    let (out, text) = xezim(&["errors/syntax.vhd"], &[]);
    assert!(!out.status.success(), "{}", text);
    assert!(
        text.contains("errors/syntax.vhd:2:19: error: VHDL: syntax error: Expected ';' or ')'"),
        "{}",
        text
    );
    assert!(text.contains("2 |   port (x : in bit"), "{}", text);
}

/// §9.3.3.3: a static range choice outside the aggregate's index range is
/// an error at its value, not elements silently dropped.
#[test]
fn aggregate_choice_out_of_range_is_located() {
    let (out, text) = xezim(&["errors/agg_choice_range.vhd"], &[]);
    assert!(!out.status.success(), "{}", text);
    assert!(
        text.contains("agg_choice_range.vhd:11:27: error: VHDL: choice is out of index range"),
        "{}",
        text
    );
}

/// §13.2: `--work=<lib>` puts the following files' design units into that
/// library (`XEZIM_VHDL_DUMP` lists them).
#[test]
fn work_library_of_design_units() {
    let (_, text) = xezim(
        &["--work=mylib", "designs/clock_report.vhd"],
        &[("XEZIM_VHDL_DUMP", "1")],
    );
    assert!(
        text.contains("designs/clock_report.vhd [mylib]: entity clock_report"),
        "{}",
        text
    );
    assert!(
        text.contains("designs/clock_report.vhd [mylib]: architecture a of clock_report"),
        "{}",
        text
    );
}

/// IEEE 1076-2008 §15.4: explicit VHDL entity names are case-insensitive,
/// unlike the lowered SystemVerilog name.
#[test]
fn explicit_vhdl_top_is_case_insensitive() {
    for top in ["clock_report", "CLOCK_REPORT", "Clock_Report"] {
        let (out, text) = xezim(&["--compile", "-s", top, "designs/clock_report.vhd"], &[]);
        assert!(out.status.success(), "{top}: {text}");
    }
    let (out, text) = xezim(
        &["--compile", "-s", "not_a_top", "designs/clock_report.vhd"],
        &[],
    );
    assert!(!out.status.success(), "{text}");
}

#[test]
fn explicit_sv_top_in_mixed_design_is_case_sensitive() {
    for (top, success) in [("mixed_sv_top", true), ("MIXED_SV_TOP", false)] {
        let (out, text) = xezim(
            &[
                "--compile",
                "-s",
                top,
                "mixed/mixed_sv_top.sv",
                "mixed/mixed_sv_top.vhd",
            ],
            &[],
        );
        assert_eq!(out.status.success(), success, "{top}: {text}");
    }
}

/// VHDL-2008 and VHDL-2019 are supported; another `--std=` is rejected.
#[test]
fn std_other_than_2008_or_2019_is_rejected() {
    let (out, text) = xezim(&["--std=93", "designs/clock_report.vhd"], &[]);
    assert!(!out.status.success());
    assert!(
        text.contains(
            "--std=93: only VHDL-2008 (--std=08) and VHDL-2019 (--std=19) are supported"
        ),
        "{}",
        text
    );
    for std in ["--std=08", "--std=19"] {
        let (_, text) = xezim(
            &[std, "designs/clock_report.vhd"],
            &[("XEZIM_VHDL_DUMP", "1")],
        );
        assert!(text.contains("[work]: entity clock_report"), "{}: {}", std, text);
    }
}

/// Guarded signals must be resolved (§6.4.2.3), a disconnection
/// specification names guarded signals (§7.4), a null transaction needs a
/// guarded target (§10.5.2.2) and a guarded assignment a GUARD signal
/// (§11.6); each error is located.
#[test]
fn guarded_signal_errors_are_located() {
    let (out, text) = xezim(&["errors/guarded.vhd"], &[]);
    assert!(!out.status.success(), "{}", text);
    for e in [
        "errors/guarded.vhd:4:3: error: VHDL: a guarded signal must be of a resolved subtype",
        "errors/guarded.vhd:6:14: error: VHDL: 's' is not a guarded signal of type 'integer'",
        "errors/guarded.vhd:8:17: error: VHDL: the target of a null waveform element must be a guarded signal",
        "errors/guarded.vhd:9:3: error: VHDL: a guarded assignment needs a GUARD signal (a guarded block)",
    ] {
        assert!(text.contains(e), "{}\n{}", e, text);
    }
}

/// An element of a multi-dimensional array whose bounds are known only at
/// run time evaluates its prefix once: inline, each dimension past the
/// first wrote the prefix out for the element and each bound, four times
/// per dimension (xezim-core #149).
#[test]
fn multidim_index_prefix_once() {
    let (out, text) = xezim(
        &["designs/multidim_formal_index.vhd"],
        &[("XEZIM_VHDL_DUMP", "1")],
    );
    assert!(out.status.success(), "{}", text);
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains("function automatic") && l.contains("_get("))
        .expect("the lowered get function");
    let ret = lines[at + 1];
    assert!(ret.trim_start().starts_with("return "), "{}", ret);
    let x = ret
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .find(|w| w.ends_with("_x"))
        .expect("the formal x");
    assert_eq!(ret.matches(&format!("{}.d[", x)).count(), 1, "{}", ret);
}
