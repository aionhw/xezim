//! IEEE 1800-2023 §6.16, §7.2, §13.5.1, §13.5.2: a `string` member of an
//! unpacked-struct formal is dynamic, so a store to it keeps the length of
//! the text stored, longer or shorter than the member held before.
//!
//! The binder stores such a formal member by member in the activation frame
//! (`x.kind`, nested `o.in1.kind`, `x.names[1]`), each leaf holding the
//! actual's member at the actual's length. The interpreter's frame-leaf store
//! fitted every new value to that leaf's width, as for a fixed-width member,
//! so `x.kind = "ZZZZ"` with the actual's `kind` "AB" read back "ZZ" with
//! `len()` 2. The design covers longer, shorter, empty and appended texts, a
//! string member first, in the middle, last, nested and as an array element,
//! an `int` member of the same name in another struct, input, output, inout
//! and ref formals of a class method, a class task, and a module function and
//! task. Every expected value in `struct_formal_string_member_store.sv` was
//! checked against the reference simulator.

use std::path::Path;
use std::process::Command;

fn run(envs: &[(&str, &str)]) -> String {
    let test_file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/classes/struct_formal_string_member_store.sv");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd
        .arg("--simulate")
        .arg("--no-cache")
        .arg("-s")
        .arg("top")
        .arg(test_file.to_str().unwrap())
        .output()
        .expect("Failed to execute xezim");
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn check(out: &str) {
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// Every method interpreted.
#[test]
fn struct_formal_string_member_store_interpreted() {
    check(&run(&[("XEZIM_COMPILE_METHODS", "0")]));
}

/// The default tiering: interpreted calls first, compiled ones after.
#[test]
fn struct_formal_string_member_store_default() {
    check(&run(&[]));
}

/// Methods compiled from their first call.
#[test]
fn struct_formal_string_member_store_compiled_first_call() {
    check(&run(&[("XEZIM_METHOD_TIER", "0")]));
}
