//! §11.4.7, §11.6.1: a constant left operand that decides `&&` or `||` is the
//! result, so the right operand is not compiled. That holds only for the value
//! the operand has in its own expression: the sum in `N + 4'd1 == 5'd16` has
//! five bits, not the four of its operands, and `(N + 4'd1 == 5'd16) && en`
//! was a constant 0.
//!
//! `const_left_operands.sv` has such comparisons in the top module and in two
//! instances with parameters, with signed operands and with sides of unequal
//! width and sign (§11.8.1). The lines are Verilator 5.046's.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_constant_left_operand_has_the_width_of_its_comparison() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/const_left_operands.sv");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&source)
        .output()
        .expect("run design");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with('c')).collect();
    assert_eq!(
        rows,
        [
            "c0: 00110 000 0 | 0001100100100000110 | 0101100000100000110",
            "c1: 11001 111 1 | 1111001011111111001 | 0111000000100010100",
            "c2: 00110 100 0 | 0101100100100000110 | 0101100000100000110",
            "c3: 11001 011 1 | 1011001011111111001 | 0111000000100010100",
        ]
    );
}
