//! §11.4.13, §12.5.4: a function that tests set membership (`inside`) against
//! constants is pure, so it compiles inline; a range, a variable, a formal named
//! like a parameter, an array or a wildcard member keeps it on the interpreter.
//! An item of a `case ... inside` can also be a range of constants.
//! The first test's lines are Verilator's; the 4-state test's are the
//! interpreter's, which follow the LRM (Verilator keeps no x or z).

use std::path::PathBuf;
use std::process::Command;

/// Run `file` (under tests/perf) with inline-failure and fallback reports:
/// its `T|` lines, and every report line that names an impure callee or
/// a function that did not inline.
fn run(file: &str) -> (Vec<String>, Vec<String>) {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/perf")
        .join(file);
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&source)
        .env("XEZIM_PROBE_INLINE", "1")
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let t: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let impure = text
        .lines()
        .filter(|l| l.starts_with("[INLINE-FAIL]") || l.contains("Expr_Call_impure"))
        .map(str::to_string)
        .collect();
    (t, impure)
}

/// The `fn <name> reason=<why>` of each `[INLINE-FAIL]` line, once each.
fn inline_fails(report: &[String]) -> Vec<String> {
    let mut fails: Vec<String> = report
        .iter()
        .filter_map(|l| l.strip_prefix("[INLINE-FAIL] "))
        .map(str::to_string)
        .collect();
    fails.sort();
    fails.dedup();
    fails
}

const INSIDE: &[&str] = &[
    "T|0 01 01 0 | 10100 11 | 11100 00 | 11 00 1 0",
    "T|1 10 01 1 | 11000 01 | 00011 11 | 01 11 1 1",
    "T|2 ab 02 2 | 00010 11 | 00001 11 | 11 11 1 0",
    "T|3 2f 2f 3 | 01111 11 | 11100 11 | 11 11 1 1",
    "T|4 ff 04 4 | 00110 11 | 10000 11 | 11 11 1 0",
    "T|5 f1 05 5 | 00100 01 | 10000 11 | 01 11 1 0",
    "T|6 44 44 6 | 00000 11 | 01110 11 | 11 11 0 0",
    "T|7 55 07 7 | 00100 10 | 00000 10 | 10 10 1 0",
    "T|8 f2 08 8 | 00010 11 | 10000 11 | 11 11 1 0",
    "T|9 01 01 9 | 10100 11 | 11100 00 | 11 00 0 0",
    "T|10 10 0a a | 11000 01 | 00011 11 | 01 11 1 1",
    "T|11 ab 0b b | 00010 11 | 00001 11 | 11 11 1 0",
    "T|12 2f 2f c | 01110 11 | 11100 11 | 11 11 1 1",
    "T|13 ff 0d d | 00110 11 | 10000 11 | 11 11 1 0",
    "T|14 f1 0e e | 00100 01 | 10000 11 | 01 11 1 0",
    "T|15 44 44 f | 00000 11 | 01110 11 | 11 11 1 0",
    "T|16 55 10 0 | 00100 10 | 00000 10 | 10 10 1 0",
    "T|17 09 11 1 | 00100 11 | 00000 00 | 11 00 1 0",
    "T|18 01 01 2 | 10100 11 | 11100 00 | 11 00 1 0",
    "T|19 10 13 3 | 11001 01 | 00011 11 | 01 11 1 1",
    "T|20 ab 14 4 | 00010 11 | 00001 11 | 11 11 1 0",
    "T|21 2f 2f 5 | 01110 11 | 11100 11 | 11 11 1 1",
    "T|22 ff 16 6 | 00110 11 | 10000 11 | 11 11 0 0",
    "T|23 f1 17 7 | 00100 01 | 10000 11 | 01 11 1 0",
    "T|24 44 44 8 | 00000 11 | 01110 11 | 11 11 1 0",
    "T|25 55 19 9 | 00100 10 | 00000 10 | 10 10 0 0",
    "T|26 20 1a a | 01000 11 | 10010 11 | 11 11 1 1",
    "T|27 01 01 b | 10100 11 | 11100 00 | 11 00 1 0",
    "T|28 10 1c c | 11000 01 | 00011 11 | 01 11 1 1",
    "T|29 ab 1d d | 00010 11 | 00001 11 | 11 11 1 0",
    "T|30 2f 2f e | 01110 11 | 11100 11 | 11 11 1 1",
    "T|31 ff 1f f | 00110 11 | 10000 11 | 11 11 1 0",
    "T|32 f1 20 0 | 00100 01 | 10000 11 | 01 11 1 0",
    "T|33 44 44 1 | 00000 11 | 01110 11 | 11 11 1 0",
    "T|34 55 22 2 | 00100 10 | 00000 10 | 10 10 1 0",
    "T|35 37 23 3 | 00111 11 | 00000 11 | 11 11 1 0",
    "T|36 01 01 4 | 10100 11 | 11100 00 | 11 00 1 0",
    "T|37 10 25 5 | 11000 01 | 00011 11 | 01 11 1 1",
    "T|38 ab 26 6 | 00010 11 | 00001 11 | 11 11 0 0",
    "T|39 2f 2f 7 | 01110 11 | 11100 11 | 11 11 1 1",
];

const INSIDE_4STATE: &[&str] = &[
    "T|0 10101x11 x110 | i=00x111x 1x | 00x111x 00x111x 00x111x 1x",
    "T|1 xxxx0001 10z1 | i=x01110x xx | x01110x x01110x x01110x xx",
    "T|2 000000z1 0010 | i=x0x11x1 0x | x0x11x1 x0x11x1 x0x11x1 0x",
    "T|3 1x000000 0011 | i=0001101 0x | 0001101 0001101 0001101 0x",
    "T|4 z1010101 0100 | i=0011101 0x | 0011101 0011101 0011101 0x",
    "T|5 0010x000 x110 | i=0x0110x 0x | 0x0110x 0x0110x 0x0110x 0x",
    "T|6 01000011 10z1 | i=000111x 00 | 000111x 000111x 000111x 00",
    "T|7 01101000 0111 | i=0001101 00 | 0001101 0001101 0001101 00",
    "T|8 10101x11 1000 | i=00x1111 1x | 00x1111 00x1111 00x1111 1x",
    "T|9 xxxx0001 1001 | i=x011100 xx | x011100 x011100 x011100 xx",
    "T|10 000000z1 x110 | i=x0x11xx 0x | x0x11xx x0x11xx x0x11xx 0x",
    "T|11 1x000000 10z1 | i=000110x 0x | 000110x 000110x 000110x 0x",
    "T|12 z1010101 1100 | i=0011101 0x | 0011101 0011101 0011101 0x",
    "T|13 0010x000 1101 | i=0x01101 0x | 0x01101 0x01101 0x01101 0x",
    "T|14 00110101 1110 | i=0011101 00 | 0011101 0011101 0011101 00",
    "T|15 01011010 x110 | i=000111x 00 | 000111x 000111x 000111x 00",
    "T|16 10101x11 10z1 | i=00x111x 1x | 00x111x 00x111x 00x111x 1x",
    "T|17 xxxx0001 0001 | i=x011101 xx | x011101 x011101 x011101 xx",
    "T|18 000000z1 0010 | i=x0x11x1 0x | x0x11x1 x0x11x1 x0x11x1 0x",
    "T|19 1x000000 0011 | i=0001101 0x | 0001101 0001101 0001101 0x",
    "T|20 z1010101 x110 | i=001110x 0x | 001110x 001110x 001110x 0x",
    "T|21 0010x000 10z1 | i=0x0110x 0x | 0x0110x 0x0110x 0x0110x 0x",
    "T|22 00100111 0110 | i=0011110 01 | 0011110 0011110 0011110 01",
    "T|23 01001100 0111 | i=0001101 00 | 0001101 0001101 0001101 00",
];

/// Functions with literal, parameter and enum-label members (and a package
/// one, `~(val inside {T, F})`), and a `case … inside` with constants
/// and ranges of constants, inline; an `inside` with a range, a variable, a
/// formal named like a parameter, an unpacked array or a wildcard member does
/// not.
#[test]
fn set_membership_with_constants_inlines() {
    let (t, report) = run("inside_purity.sv");
    assert_eq!(t, INSIDE);
    assert_eq!(
        inline_fails(&report),
        [
            "fn g_arr reason=impure",
            "fn g_range reason=impure",
            "fn g_shadow reason=impure",
            "fn g_var reason=impure",
            "fn g_wild reason=impure"
        ],
        "{report:#?}"
    );
}

#[test]
fn set_membership_with_x_and_z() {
    let (t, report) = run("inside_purity_4state.sv");
    assert_eq!(t, INSIDE_4STATE);
    assert_eq!(
        inline_fails(&report),
        ["fn g_wild reason=impure"],
        "{report:#?}"
    );
}
