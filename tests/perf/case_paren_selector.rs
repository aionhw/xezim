//! §12.5, §11.6.1: a case selector is sized with its items, and an
//! operation stays an operation inside parentheses. The compiled `case`
//! looked only at the selector's top node, so `case ((x + 4'd1)) 5'd16:`
//! summed at 4 bits and missed the carry, and `case (('1 << k)) 1:` filled
//! `'1` to one bit and matched at `k == 0`. The forms here are a plain
//! vector, a member of a packed-array-of-struct formal's element, and a
//! case statement in a clocked block. The expected lines are
//! Verilator 5.046's.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn parenthesized_case_selectors_are_sized_with_their_items() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/case_paren_selector.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "cps_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .output()
        .expect("run case selector workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "case selector workload failed:\n{text}"
    );
    for line in [
        "n0: 2 3 16 2 3",
        "n1: 2 16 3 2 16",
        "n2: 2 3 16 2 3",
        "n3: 2 16 3 2 16",
        "n4: 2 3 3 2 3",
        "n5: 2 16 16 2 16",
        "CASE_PAREN_SELECTOR_DONE",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in case selector output:\n{text}"
        );
    }
}
