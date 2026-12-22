//! §7.4.1, §11.5.1, §11.6.1: bit, part and element selects on members of
//! the elements of a packed-array-of-struct formal: an ascending member
//! (`logic [0:15] up`), one labeled `[7:4]`, and a `logic [1:0][2:0]`
//! array member, including a bit select inside a comparison that is sized
//! to 16 bits. Such selects went to the interpreter; they compile now, by
//! the member's own declared ranges. The expected lines are Verilator
//! 5.046's.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn selects_on_formal_struct_element_members_compile_by_their_ranges() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/formal_struct_elem_selects.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "fses_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROBE_INLINE", "1")
        .output()
        .expect("run formal struct element select workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "formal struct element select workload failed:\n{text}"
    );
    for line in [
        "k0: cmp=00 up=3f h=3f arr=7f",
        "k1: cmp=01 up=2b h=26 arr=5d",
        "k2: cmp=01 up=06 h=3f arr=36",
        "k3: cmp=01 up=22 h=08 arr=01",
        "k4: cmp=01 up=3e h=00 arr=62",
        "k5: cmp=01 up=16 h=19 arr=39",
        "FORMAL_STRUCT_ELEM_SELECTS_DONE",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in formal struct element select output:\n{text}"
        );
    }
    for f in ["f_cmp", "f_up", "f_h"] {
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("[INLINE-FAIL]") && l.contains(&format!("fn {f} "))),
            "{f} no longer inlines:\n{text}"
        );
    }
}
