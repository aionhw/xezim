//! §11.8.1, §11.6.1, §7.4.1, §11.5.1: members of the elements of a
//! packed-array-of-struct formal as operands. Once such a read compiled, the
//! width and signedness helpers still knew only plain struct-formal members:
//! a signed member beside an unsigned one stayed signed (`a[i].s + a[i].u`
//! read 9 for 41), operands did not widen to the context
//! (`(a[i].u - a[i].w) >> 1` lost its upper bits), and a select on a member
//! with labels other than `[w-1:0]` (`a[i].arr[1]`, `a[i].h[4 +: 2]`) read
//! the member as a zero-based bit vector. The expected lines are
//! Verilator 5.046's. The operand functions must still inline.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn formal_struct_elem_members_size_and_sign_as_operands() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/formal_struct_elem_operands.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "fseo_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROBE_INLINE", "1")
        .output()
        .expect("run formal struct element operand workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "formal struct element operand workload failed:\n{text}"
    );
    let expected = [
        "k0: add=31 mul=238 sra=22 sgn=-14 wide=7fffffffffffff0d",
        "k0: arr1=00000003 arrj=00000006 arrc=00000001 arrr=00000003 hup=00000001 h5=00000000 g1=00000000",
        "k1: add=33 mul=90 sra=18 sgn=-1 wide=7fffffffffffffeb",
        "k1: arr1=00000000 arrj=00000007 arrc=00000000 arrr=00000000 hup=00000000 h5=00000000 g1=00000000",
        "k2: add=49 mul=580 sra=34 sgn=-2 wide=7fffffffffffff2b",
        "k2: arr1=00000004 arrj=00000004 arrc=00000004 arrr=00000004 hup=00000000 h5=00000000 g1=00000000",
        "k3: add=62 mul=961 sra=46 sgn=0 wide=7ffffffffffffff7",
        "k3: arr1=00000002 arrj=00000002 arrc=00000005 arrr=00000002 hup=00000002 h5=00000001 g1=00000000",
        "k4: add=32 mul=192 sra=28 sgn=9 wide=7fffffffffffffc4",
        "k4: arr1=00000006 arrj=00000001 arrc=00000000 arrr=00000006 hup=00000003 h5=00000001 g1=00000000",
        "k5: add=34 mul=168 sra=20 sgn=-3 wide=7fffffffffffffd7",
        "k5: arr1=00000001 arrj=00000007 arrc=00000001 arrr=00000001 hup=00000000 h5=00000000 g1=00000001",
        "FORMAL_STRUCT_ELEM_OPERANDS_DONE",
    ];
    for line in expected {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in formal struct element operand output:\n{text}"
        );
    }
    for f in ["f_add", "f_mul", "f_sra", "f_sgn", "f_wide"] {
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("[INLINE-FAIL]") && l.contains(&format!("fn {f} "))),
            "{f} no longer inlines:\n{text}"
        );
    }
}
