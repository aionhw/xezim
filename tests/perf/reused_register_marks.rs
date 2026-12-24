//! §6.11.1, §13.5: a register that held a 2-state packed local earlier in a
//! block and is bound to an inlined task's 4-state formal later keeps no
//! 2-state mark, so the formal keeps its x and z. A register comes back
//! when a `case` or `if` arm ends or when the inlining of a function is
//! abandoned, and `alloc_reg` cleared the local's kind but not its 2-state
//! mark, so the formal dropped x and z (`1x0z01x1` arrived as `10000101`).
//! The `T|` lines are Icarus 13.0's output (with the block's array set by
//! two stores); `w` is a copy through a 2-state struct, so it has no x or z.

use std::path::PathBuf;
use std::process::Command;

const LINES: &[&str] = &[
    "T|0 r 12 o 000000000000000000000000 o3 1x0z01x1zx10x0z1zx10x0z1 w zx10x0z1",
    "T|0 r2 11 r3 12 o4 1x0z01x1zx10x0z11x0z01x1zx10x0z11x0z01x1zx10x0z1 o5 zx10x0z11x0z01x1zx10x0z11x0z01x1zx10x0z11x0z01x1",
    "T|1 r 12 o x0z01x111zx10x0zx0z01x11 o3 x0z01x11x0z01x111zx10x0z w 10010000",
    "T|1 r2 11 r3 12 o4 x0z01x111zx10x0zx0z01x111zx10x0zx0z01x111zx10x0z o5 1zx10x0zx0z01x111zx10x0zx0z01x111zx10x0zx0z01x11",
    "T|2 r 22 o z1zx10x00z01x11xz1zx10x0 o3 0z01x11xz1zx10x0z1zx10x0 w z1zx10x0",
    "T|2 r2 11 r3 12 o4 0z01x11xz1zx10x00z01x11xz1zx10x00z01x11xz1zx10x0 o5 z1zx10x00z01x11xz1zx10x00z01x11xz1zx10x00z01x11x",
    "T|3 r 22 o 0z1zx10x0z1zx10xz01x11x0 o3 z01x11x0z01x11x00z1zx10x w 00100100",
    "T|3 r2 11 r3 12 o4 z01x11x00z1zx10xz01x11x00z1zx10xz01x11x00z1zx10x o5 0z1zx10xz01x11x00z1zx10xz01x11x00z1zx10xz01x11x0",
];

#[test]
fn reused_registers_drop_the_two_state_mark() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/reused_register_marks.sv");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&source)
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let t: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(t, LINES);
}
