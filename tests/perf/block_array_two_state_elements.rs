//! §6.11.1, §7.2.1, §7.4.6: an element of an array declared in a block, an
//! inlined task or a class method whose type is a 2-state packed struct,
//! packed array or enum holds no x or z, and a read at an x, z or
//! out-of-range index gives 0. Such a block array (a `LocalArrayBank`) had
//! no 2-state mark, since its element type has no `LocalKind`, so stores kept
//! x and z and the run-time read defaulted to x. The `T|` lines follow
//! §6.11.1 and §7.4.6 table 7-1; the two-state path off gives the same.

use std::path::PathBuf;
use std::process::Command;

const LINES: &[&str] = &[
    "T|0 0 10000101 00000001 10000101",
    "T|0 1 00000101 00000001 10001010",
    "T|0 2 10000101 00000001 10000110",
    "T|0 3 00000001 00000001 10000101",
    "T|0 4 10000101 00000011 1x0z01x1",
    "T|0 5 10000101 00000001 10000101",
    "T|0 6 10000101 00000001 10000101",
    "T|0 7 10000101 00000001 10000101",
    "T|0 8 10000101 00000001 10000001",
    "T|0 9 00000001 00000001 00000001",
    "T|1 0 00000001 10000101 10000101",
    "T|1 1 00000001 00000101 10000110",
    "T|1 2 00000001 10000101 00000010",
    "T|1 3 1x0z01x1 00000001 10000101",
    "T|1 4 00000011 10000101 10000101",
    "T|1 5 00000001 10000101 1x0z01x1",
    "T|1 6 00000001 10000101 10000101",
    "T|1 7 00000001 10000101 10000101",
    "T|1 8 00000001 10000101 10000101",
    "T|1 9 1x0z01x1 00000001 00000101",
    "T|2 0 00000000 00000001 10000101",
    "T|2 1 00000000 00000001 10000110",
    "T|2 2 00000000 00000001 10000110",
    "T|2 3 00000001 1x0z01x1 10000101",
    "T|2 4 00000000 00000011 00000000",
    "T|2 5 00000000 00000001 00000000",
    "T|2 6 00000000 00000001 00000000",
    "T|2 7 00000000 00000001 00000000",
    "T|2 8 00000000 00000001 00000000",
    "T|2 9 00000001 1x0z01x1 00000000",
    "T|3 0 00000000 00000001 10000101",
    "T|3 1 00000000 00000001 00000010",
    "T|3 2 00000000 00000001 10000110",
    "T|3 3 00000001 00000001 10000101",
    "T|3 4 00000000 00000011 1x0z01x1",
    "T|3 5 00000000 00000001 00000000",
    "T|3 6 00000000 00000001 00000000",
    "T|3 7 00000000 00000001 00000000",
    "T|3 8 00000000 00000001 10000001",
    "T|3 9 00000001 00000001 00000000",
    "T|4 0 00000000 00000001 10000101",
    "T|4 1 00000000 00000001 10000110",
    "T|4 2 00000000 00000001 10000110",
    "T|4 3 00000001 00000001 10000101",
    "T|4 4 00000000 00000011 00000000",
    "T|4 5 00000000 00000001 1x0z01x1",
    "T|4 6 00000000 00000001 00000000",
    "T|4 7 00000000 00000001 00000000",
    "T|4 8 00000000 00000001 00000000",
    "T|4 9 00000001 00000001 00000000",
    "T|5 0 00000001 00000001 00000001",
    "T|5 1 00000001 00000001 10000110",
    "T|5 2 00000001 00000001 10000110",
    "T|5 3 1x0z01x1 00000001 10000101",
    "T|5 4 00000011 00000011 10000101",
    "T|5 5 00000001 00000001 10000101",
    "T|5 6 00000001 00000001 10000101",
    "T|5 7 00000001 00000001 10000101",
    "T|5 8 00000001 00000001 10000001",
    "T|5 9 1x0z01x1 00000001 00000001",
];

fn run(two_state_off: bool) -> String {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/perf/block_array_two_state_elements.sv");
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
fn block_arrays_of_two_state_elements_drop_x_and_z() {
    for two_state_off in [false, true] {
        let text = run(two_state_off);
        let t: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(t, LINES, "two-state path off: {two_state_off}");
    }
}
