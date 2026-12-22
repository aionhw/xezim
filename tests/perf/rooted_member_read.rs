//! §23.3.3, §7.2.1: a child reads an input port whose actual is an
//! expression, so the actual is pasted into the child's body, its names
//! marked parent-rooted and spelt with the parent's absolute names. A member
//! of a packed struct read this way (`.w(s.b[3:0])`, the `s.b` under the
//! part-select) found no container: the member split gave up on any rooted
//! name, and every read went to the interpreter (`ident_lookup`). The design
//! passes plain, nested and part-selected members, elements of a packed
//! array of structs by constant and run-time index, through an instance
//! array, a generate scope with its own variable of the module's name, and a
//! bind instance. The child and the top module each declare variables of the
//! parent's names, which a rooted name must not read. A member changed alone
//! and the whole struct written both reach the child's `always_comb`.
//! Expected values are Verilator's (5.046).

use std::path::PathBuf;
use std::process::Command;

#[test]
fn rooted_member_reads_compile_and_match() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/rooted_member_read.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "rmr_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROBE_IDENT", "1")
        .output()
        .expect("run rooted member read workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "rooted member read workload failed:\n{text}"
    );
    let expected = [
        "init: c=28/fe k=a8/f8 r=b2/05 a=6b6b/fefe g0=58/ff g1=ff/06 n=b8/03",
        "a: c=ca/fe k=a8/f8 r=b2/05 a=6565/fefe g0=58/ff g1=ff/06 n=ba/03",
        "lo: c=ca/07 k=a8/f8 r=b2/05 a=6565/0707 g0=58/ff g1=ff/06 n=2a/03",
        "whole: c=a6/fb k=a8/f8 r=b2/05 a=4747/fbfb g0=58/ff g1=ff/06 n=56/fa",
        "b: c=ae/fb k=a8/f8 r=b2/05 a=afaf/fbfb g0=58/ff g1=ff/06 n=be/fa",
        "idx: c=ae/fb k=a8/f8 r=5a/f8 a=afaf/fbfb g0=58/ff g1=ff/06 n=be/fa",
        "elem: c=ae/fb k=eb/f8 r=19/f8 a=afaf/fbfb g0=58/ff g1=2f/06 n=be/fa",
        "ROOTED_MEMBER_READ_OK",
    ];
    for line in expected {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in rooted member read output:\n{text}"
        );
    }
    assert!(
        !text.contains("[IDENT_FALLBACK]"),
        "a member of a rooted port actual fell back to the interpreter:\n{text}"
    );
}
