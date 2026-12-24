//! §6.11.1, §6.19, §7.2.1, §7.4, §7.4.6, §11.8.1: an element of a compiled
//! function's local array keeps the sign and the 2-state-ness of its type.
//! The element registers had no type, so a signed element read back unsigned
//! (`byte` 8'h81 into an `int` gave 129) and a read at an x or out-of-range
//! index of an `int` or 2-state struct element gave x instead of 0. An enum,
//! signed packed struct or signed packed array element (e11 to e16) has no
//! integral kind and lost its sign too, and an array declared in a loop body
//! (e17, e18) gave its elements no sign in an expression, so an
//! `int unsigned` element left `a[1] + c[0]` signed. Each `T|` line holds the
//! compiled values and, after `|`, the initial block's call, which the
//! interpreter (`XEZIM_COMPILE_METHODS=0`) matches; they follow the LRM.
//! Verilator 5.046 agrees on every input without x, except that it reads
//! e9's out-of-range element as another element.

use std::path::PathBuf;
use std::process::Command;

const LINES: &[&str] = &[
    "T|e1 0 ffffff81 ffffff81 | ffffff81",
    "T|e2 0 ffffff81 ffffff81 | ffffff81",
    "T|e3 0 00000002 00000002 | 00000002",
    "T|e4 0 ffffffe0 ffffffe0 | ffffffe0",
    "T|e5 0 ffffff81 ffffff81 | ffffff81",
    "T|e6 0 ffffff02 ffffff02 | ffffff02",
    "T|e7 0 ffffff81 ffffff81 | ffffff81",
    "T|e8 0 00000005 00000005 | 00000005",
    "T|e9 0 00000081 00000081 | 00000081",
    "T|e10 0 00000081 00000081 | 00000081",
    "T|e11 0 00010000 00010000 | 00010000",
    "T|e12 0 00000001 00000001 | 00000001",
    "T|e13 0 ffffffc1 ffffffc1 | ffffffc1",
    "T|e14 0 ffffffe0 ffffffe0 | ffffffe0",
    "T|e15 0 c0e00101 c0e00101 | c0e00101",
    "T|e16 0 ffffff81 ffffff81 | ffffff81",
    "T|e17 0 000ec76a 000ec76a | 000ec76a",
    "T|e18 0 0000023e 0000023e | 0000023e",
    "T|e1 1 ffffff81 ffffff81 | ffffff81",
    "T|e2 1 00000000 00000000 | 00000000",
    "T|e3 1 00000002 00000002 | 00000002",
    "T|e4 1 ffffffe0 ffffffe0 | ffffffe0",
    "T|e5 1 ffffffX1 ffffffX1 | ffffffX1",
    "T|e6 1 xxxxxxxx xxxxxxxx | xxxxxxxx",
    "T|e7 1 ffffff81 ffffff81 | ffffff81",
    "T|e8 1 00000005 00000005 | 00000005",
    "T|e9 1 0000003e 0000003e | 0000003e",
    "T|e10 1 00000081 00000081 | 00000081",
    "T|e11 1 00010000 00010000 | 00010000",
    "T|e12 1 00000002 00000002 | 00000002",
    "T|e13 1 ffffffc1 ffffffc1 | ffffffc1",
    "T|e14 1 ffffffe0 ffffffe0 | ffffffe0",
    "T|e15 1 X0e00X01 X0e00X01 | X0e00X01",
    "T|e16 1 ffffff81 ffffff81 | ffffff81",
    "T|e17 1 0005aa50 0005aa50 | 0005aa50",
    "T|e18 1 00000000 00000000 | 00000000",
    "T|e1 2 ffffff82 ffffff82 | ffffff82",
    "T|e2 2 00000000 00000000 | 00000000",
    "T|e3 2 00000002 00000002 | 00000002",
    "T|e4 2 ffffffe0 ffffffe0 | ffffffe0",
    "T|e5 2 xxxxxxxx xxxxxxxx | xxxxxxxx",
    "T|e6 2 xxxxxxxx xxxxxxxx | xxxxxxxx",
    "T|e7 2 ffffff82 ffffff82 | ffffff82",
    "T|e8 2 00000005 00000005 | 00000005",
    "T|e9 2 0000005a 0000005a | 0000005a",
    "T|e10 2 00000082 00000082 | 00000082",
    "T|e11 2 00020000 00020000 | 00020000",
    "T|e12 2 00000001 00000001 | 00000001",
    "T|e13 2 ffffffc1 ffffffc1 | ffffffc1",
    "T|e14 2 ffffffe0 ffffffe0 | ffffffe0",
    "T|e15 2 Z1e00X01 Z1e00X01 | Z1e00X01",
    "T|e16 2 ffffff82 ffffff82 | ffffff82",
    "T|e17 2 0005aa50 0005aa50 | 0005aa50",
    "T|e18 2 00000000 00000000 | 00000000",
    "T|e1 3 0000007f 0000007f | 0000007f",
    "T|e2 3 ffffff82 ffffff82 | ffffff82",
    "T|e3 3 00000000 00000000 | 00000000",
    "T|e4 3 0000001f 0000001f | 0000001f",
    "T|e5 3 0000003f 0000003f | 0000003f",
    "T|e6 3 000000fe 000000fe | 000000fe",
    "T|e7 3 0000007f 0000007f | 0000007f",
    "T|e8 3 00000005 00000005 | 00000005",
    "T|e9 3 00000000 00000000 | 00000000",
    "T|e10 3 0000007f 0000007f | 0000007f",
    "T|e11 3 ffff0001 ffff0001 | ffff0001",
    "T|e12 3 00000002 00000002 | 00000002",
    "T|e13 3 0000003f 0000003f | 0000003f",
    "T|e14 3 0000001f 0000001f | 0000001f",
    "T|e15 3 3f1f0000 3f1f0000 | 3f1f0000",
    "T|e16 3 0000007f 0000007f | 0000007f",
    "T|e17 3 00164f02 00164f02 | 00164f02",
    "T|e18 3 0000040f 0000040f | 0000040f",
    "T|e1 4 ffffff80 ffffff80 | ffffff80",
    "T|e2 4 00000000 00000000 | 00000000",
    "T|e3 4 00000002 00000002 | 00000002",
    "T|e4 4 ffffffe0 ffffffe0 | ffffffe0",
    "T|e5 4 ffffff8X ffffff8X | ffffff8X",
    "T|e6 4 xxxxxxxx xxxxxxxx | xxxxxxxx",
    "T|e7 4 ffffff80 ffffff80 | ffffff80",
    "T|e8 4 00000000 00000000 | 00000000",
    "T|e9 4 0000007e 0000007e | 0000007e",
    "T|e10 4 00000080 00000080 | 00000080",
    "T|e11 4 0000000X 0000000X | 0000000X",
    "T|e12 4 00000002 00000002 | 00000002",
    "T|e13 4 ffffffc0 ffffffc0 | ffffffc0",
    "T|e14 4 ffffffe0 ffffffe0 | ffffffe0",
    "T|e15 4 c0e00X01 c0e00X01 | c0e00X01",
    "T|e16 4 ffffff80 ffffff80 | ffffff80",
    "T|e17 4 0005aa50 0005aa50 | 0005aa50",
    "T|e18 4 00000000 00000000 | 00000000",
    "T|e1 5 ffffffff ffffffff | ffffffff",
    "T|e2 5 00000001 00000001 | 00000001",
    "T|e3 5 00000002 00000002 | 00000002",
    "T|e4 5 ffffffff ffffffff | ffffffff",
    "T|e5 5 00000000 00000000 | 00000000",
    "T|e6 5 ffffffe0 ffffffe0 | ffffffe0",
    "T|e7 5 ffffffff ffffffff | ffffffff",
    "T|e8 5 00000005 00000005 | 00000005",
    "T|e9 5 0000005a 0000005a | 0000005a",
    "T|e10 5 000000ff 000000ff | 000000ff",
    "T|e11 5 ffff0001 ffff0001 | ffff0001",
    "T|e12 5 00000001 00000001 | 00000001",
    "T|e13 5 00000000 00000000 | 00000000",
    "T|e14 5 ffffffff ffffffff | ffffffff",
    "T|e15 5 ffff0101 ffff0101 | ffff0101",
    "T|e16 5 ffffffff ffffffff | ffffffff",
    "T|e17 5 0073ef02 0073ef02 | 0073ef02",
    "T|e18 5 0000059b 0000059b | 0000059b",
    "T|e1 6 00000025 00000025 | 00000025",
    "T|e2 6 00000000 00000000 | 00000000",
    "T|e3 6 00000000 00000000 | 00000000",
    "T|e4 6 00000009 00000009 | 00000009",
    "T|e5 6 xxxxxxxx xxxxxxxx | xxxxxxxx",
    "T|e6 6 xxxxxxxx xxxxxxxx | xxxxxxxx",
    "T|e7 6 00000025 00000025 | 00000025",
    "T|e8 6 00000005 00000005 | 00000005",
    "T|e9 6 00000000 00000000 | 00000000",
    "T|e10 6 00000025 00000025 | 00000025",
    "T|e11 6 00050000 00050000 | 00050000",
    "T|e12 6 00000002 00000002 | 00000002",
    "T|e13 6 00000012 00000012 | 00000012",
    "T|e14 6 00000009 00000009 | 00000009",
    "T|e15 6 XZ090X00 XZ090X00 | XZ090X00",
    "T|e16 6 00000025 00000025 | 00000025",
    "T|e17 6 0005aa50 0005aa50 | 0005aa50",
    "T|e18 6 00000000 00000000 | 00000000",
    "T|e1 7 ffffffc4 ffffffc4 | ffffffc4",
    "T|e2 7 ffffffc4 ffffffc4 | ffffffc4",
    "T|e3 7 00000002 00000002 | 00000002",
    "T|e4 7 fffffff1 fffffff1 | fffffff1",
    "T|e5 7 ffffffc4 ffffffc4 | ffffffc4",
    "T|e6 7 ffffff88 ffffff88 | ffffff88",
    "T|e7 7 ffffffc4 ffffffc4 | ffffffc4",
    "T|e8 7 00000005 00000005 | 00000005",
    "T|e9 7 000000c4 000000c4 | 000000c4",
    "T|e10 7 000000c4 000000c4 | 000000c4",
    "T|e11 7 00040000 00040000 | 00040000",
    "T|e12 7 00000001 00000001 | 00000001",
    "T|e13 7 ffffffe2 ffffffe2 | ffffffe2",
    "T|e14 7 fffffff1 fffffff1 | fffffff1",
    "T|e15 7 e2f10101 e2f10101 | e2f10101",
    "T|e16 7 ffffffc4 ffffffc4 | ffffffc4",
    "T|e17 7 00371280 00371280 | 00371280",
    "T|e18 7 000003c5 000003c5 | 000003c5",
];

#[test]
fn local_array_elements_keep_their_type() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/local_array_element_kinds.sv");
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
    let t: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(t, LINES);
    // Every function compiles.
    let interpreted: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("[INLINE-FAIL]") || l.starts_with("[FALLBACK] stmt"))
        .collect();
    assert!(interpreted.is_empty(), "{interpreted:#?}");
}
