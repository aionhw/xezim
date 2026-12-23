//! §10.4.1, §12.4, §12.5, §7.4.6: a variable preset to x or z (or left at
//! its x default) and overwritten on only some paths reads x or z on the
//! paths that skip the overwrite. The two-state lowering folds such a
//! constant into the register without writing it, so where a path with the
//! fold met a path that wrote the register, the read saw the value of the
//! evaluation before. Each `T|` line is Icarus 13.0's output (with `unique
//! if` and `priority if` written as plain `if`), which xezim also gives with
//! the two-state path off.

use std::path::PathBuf;
use std::process::Command;

const LINES: &[&str] = &[
    "T|0 00 0 1 31 0f | xx 31 31 xx zz XX 0f xx xx 31 00 x1 xz ee xx xx 31 xx | 00000000 00000032 ffffffce | 30 31 00 ff | xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | 31 xx xx xx xx | xx xx 30 0f 0f",
    "T|1 10 1 2 42 0c | 42 0c xx 42 42 42 xx xx 42 43 01 c2 2z 42 42 4d bd 42 | 00000000 00000044 xxxxxxxx | 42 0c 42 42 | 42424242424242424242424242424242 | 0c 42 42 42 03 | 42 xx 40 0d 42",
    "T|2 01 2 3 53 09 | xx xx 53 xx zz XX 09 xx 09 55 01 x3 x9 ee xx xx xx xx | 00000000 xxxxxxxx ffffffac | 52 xx 00 ff | xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | xx 09 09 xx xx | xx xx 50 xx xx",
    "T|3 11 3 4 64 06 | 64 xx xx 64 64 64 64 64 64 67 02 64 46 64 64 6b xx 64 | 00000000 00000064 xxxxxxxx | 64 xx 64 64 | 64646464646464646464646464646464 | xx 64 64 64 02 | 64 64 xx xx xx",
    "T|4 10 1 1 75 03 | 75 03 xx 75 75 75 xx xx 75 xx 01 35 5z 75 75 7a 8a 75 | 00000000 00000076 xxxxxxxx | 75 03 75 75 | 75757575757575757575757575757575 | 03 75 75 75 01 | 75 xx 74 02 03",
    "T|5 00 2 2 86 00 | xx xx 86 xx zz XX 00 xx xx xx 01 x6 xz ee xx xx xx xx | 00000000 00000088 00000086 | 87 xx 00 ff | xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | xx xx xx xx xx | xx xx 84 02 86",
    "T|6 11 3 3 97 1d | 97 xx xx 97 97 97 97 97 97 xx 02 d7 7d 97 97 98 xx 97 | 00000000 xxxxxxxx xxxxxxxx | 97 xx 97 97 | 97979797979797979797979797979797 | xx 97 97 97 03 | 97 xx 94 xx xx",
    "T|7 01 0 4 a8 1a | xx a8 a8 xx zz XX 1a xx 1a a8 02 x8 xa ee xx xx a8 xx | 00000000 000000a8 000000a8 | a9 a8 00 ff | xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | a8 1a 1a xx xx | xx xx xx xx xx",
];

fn run(two_state_off: bool) -> String {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/two_state_x_const_join.sv");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", "-s", "top"]).arg(&source);
    if two_state_off {
        cmd.env("XEZIM_TWO_STATE", "0");
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

#[test]
fn x_and_z_presets_read_back_after_a_join() {
    for two_state_off in [false, true] {
        let text = run(two_state_off);
        let t: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(t, LINES, "two-state path off: {two_state_off}");
    }
}
