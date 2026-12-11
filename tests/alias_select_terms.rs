// Regression tests for issue #1871 §10.11 constant-select and
// concatenation alias terms.
//
// The reference simulators ACCEPT `alias a[0] = b;`, `alias a[1:0] = b;`
// and `alias {a[1:0], a[3:2]} = {b, c};`, overlaying the selected bit
// ranges onto one shared physical storage (driving the member drives the
// select, and vice versa).
//
// xezim does not yet implement the bit-level overlay: the select / concat
// forms are rejected at elaboration with a clear message rather than
// producing a silently-wrong value. These tests pin that rejection so a
// future bit-overlay implementation (and its round-trip drive semantics)
// is anchored by an existing, explicit contract.

use std::process::Command;

fn xezim_err(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_alias_sel_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join(format!("alsel_{tag}.sv"));
    std::fs::write(&sv_path, src).unwrap();
    let bin = env!("CARGO_BIN_EXE_xezim");
    let out = Command::new(bin)
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(sv_path.to_str().unwrap())
        .output()
        .expect("failed to run xezim");
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    s
}

#[test]
fn bit_select_alias_rejected_cleanly() {
    let out = xezim_err(
        "module top; wire [3:0] a; wire b; alias a[0] = b; endmodule\n",
        "bit",
    );
    assert!(
        out.contains("alias operands must be plain nets"),
        "bit-select alias must be rejected cleanly, got:\n{out}"
    );
}

#[test]
fn part_select_alias_rejected_cleanly() {
    let out = xezim_err(
        "module top; wire [3:0] a; wire [1:0] b; alias a[1:0] = b; endmodule\n",
        "part",
    );
    assert!(
        out.contains("alias operands must be plain nets"),
        "part-select alias must be rejected cleanly, got:\n{out}"
    );
}

#[test]
fn concat_alias_rejected_cleanly() {
    let out = xezim_err(
        "module top; wire [3:0] a; wire [1:0] b, c; alias {a[1:0], a[3:2]} = {b, c}; endmodule\n",
        "cc",
    );
    assert!(
        out.contains("alias operands must be plain nets"),
        "concat alias must be rejected cleanly, got:\n{out}"
    );
}