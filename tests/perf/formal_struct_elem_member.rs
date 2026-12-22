//! §7.4.1, §7.2.1, §11.5.1: a function reads members of the elements of a
//! formal declared as a packed array of a packed struct (`map[i].valid`),
//! as a shadow-register block scans its range maps. The inliner
//! knew such a formal only as one register: the member read had no lowering,
//! the body failed to inline, and every call went to the interpreter
//! (`Expr_Call_impure`, or `Expr_MemberAccess` for the whole statement). The
//! formals here have descending and ascending ranges, ranges that do not
//! start at 0, a typedef'd array type, signed and nested members, a 2-state
//! struct, and actuals that are a parameter and part-selects. The in-range
//! rows are Verilator 5.046's values. Indices above or below the range, or
//! with x/z bits, read x from a 4-state struct and 0 from a 2-state one
//! (§11.5.1), which Verilator, a 2-state simulator, does not model.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn formal_struct_elem_member_reads_inline_and_match() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/formal_struct_elem_member.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "fsem_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run formal struct element member workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "formal struct element member workload failed:\n{text}"
    );
    let expected = [
        "r0: w=0 hit=00 f=1 l=54 sa=fd qo=fc po=00 sx=d bt=6",
        "r1: w=37 hit=00 f=0 l=54 sa=05 qo=03 po=11 sx=5 bt=4",
        "r2: w=74 hit=01 f=50 l=54 sa=f8 qo=ff po=10 sx=8 bt=2",
        "r3: w=111 hit=10 f=0 l=54 sa=07 qo=02 po=01 sx=7 bt=8",
        "r4: w=148 hit=00 f=0 l=54 sa=fd qo=fc po=00 sx=d bt=6",
        "r5: w=185 hit=00 f=300 l=54 sa=05 qo=03 po=11 sx=5 bt=4",
        "r6: w=222 hit=00 f=0 l=54 sa=f8 qo=ff po=10 sx=8 bt=2",
        "r7: w=259 hit=00 f=7 l=54 sa=07 qo=02 po=01 sx=7 bt=8",
        "r8: w=296 hit=00 f=0 l=54 sa=fd qo=fc po=00 sx=d bt=6",
        "r9: w=13 hit=01 f=100 l=54 sa=05 qo=03 po=11 sx=5 bt=4",
        "above: unknown f=1 sa=1 qo=1 po=1 sx=1 bt=0",
        "below: unknown f=1 sa=1 qo=1 po=1 sx=1 bt=0",
        "xz: unknown f=1 sa=1 qo=1 po=1 sx=1 bt=0",
        "FORMAL_STRUCT_ELEM_MEMBER_DONE",
    ];
    for line in expected {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in formal struct element member output:\n{text}"
        );
    }
    let fallbacks: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("[FALLBACK]") && !l.contains("reason=Expr_display"))
        .filter(|l| !l.contains("reason=Expr_finish"))
        .collect();
    assert!(
        fallbacks.is_empty(),
        "a call reading a formal's struct elements fell back to the interpreter:\n{}",
        fallbacks.join("\n")
    );
}
