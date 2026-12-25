//! §11.6.1, §11.8.1, §26.3: a package constant (`pkg::LIMIT`, an enum member,
//! a member of a struct parameter) counts in the width and the sign of the
//! operation it is in. It counted as 0 bits, so `(a + b) > pkg::LIMIT` added
//! at the width of `a` and `b` and lost the carry. Compiled blocks, module
//! functions, class methods and `$display` arguments are each checked. The
//! expected lines are Verilator 5.046's.

use std::path::PathBuf;
use std::process::Command;

fn run(jit: &str) -> String {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/types/package_constant_operand.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "pco_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_JIT", jit)
        .env("XEZIM_JIT_EAGER", "1")
        .output()
        .expect("run package constant check");
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success() && text.lines().any(|l| l == "PACKAGE_CONSTANT_DONE"),
        "package constant check did not finish:\n{text}"
    );
    text
}

fn expect(lines: &[&str]) {
    for jit in ["0", "1"] {
        let text = run(jit);
        for line in lines {
            assert!(
                text.lines().any(|l| l == *line),
                "missing `{line}` with XEZIM_JIT={jit}:\n{text}"
            );
        }
    }
}

#[test]
fn package_constant_sizes_compiled_blocks() {
    expect(&[
        "comb: 1111111101 11011111111010",
        "clocked: 1111111101 11011111111010",
    ]);
}

#[test]
fn package_constant_sizes_interpreted_code() {
    expect(&[
        "function: 1111111101 11011111111010",
        "method: 1111111101 11011111111010",
        "method, 5000 calls: 1111111101 11011111111010",
        "pick: 0000001100 1111001000",
        "display: 1111111101 11011111111010",
        "widths: cd df b4e",
        "case: eleven",
    ]);
}

#[test]
fn property_named_like_a_package_keeps_its_type() {
    expect(&["property: fffffffd fffffffd 0 00000106"]);
}
