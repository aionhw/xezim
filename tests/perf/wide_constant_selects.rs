//! §11.5.1, §6.20.2: selects of constants wider than 64 bits, which a function
//! gets as an argument. Native code (`XEZIM_JIT=1` in a `jit` build) holds a
//! constant in a 64-bit register and read the wrong bits. The rows are
//! Verilator 5.046's.

use std::path::PathBuf;
use std::process::Command;

const ROWS: &str = "\
wide f341eb8e ef981169 1 0 00f0 f341eb8e\n\
wide f341eb8f ef981168 1 0 00ef f341eb8f\n\
wide f341eb90 ef98116b 1 1 00ee f341eb90\n\
wide f341eb91 ef98116a 1 1 00ed f341eb91\n\
wide f341eb92 ef98116d 1 1 00ec f341eb92\n\
wide f341eb93 ef98116c 1 1 00eb f341eb93";

#[test]
fn a_function_selects_from_a_wide_constant() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/wide_constant_selects.sv");
    for jit in ["0", "1"] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--simulate", "--no-cache", "-s", "top"])
            .arg(&source)
            .env("XEZIM_JIT", jit)
            // Native code from the first wake, not after `XEZIM_JIT_HOT` wakes.
            .env("XEZIM_JIT_EAGER", "1")
            .output()
            .expect("run design");
        let text = String::from_utf8_lossy(&out.stdout);
        let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("wide ")).collect();
        assert_eq!(rows.join("\n"), ROWS, "XEZIM_JIT={jit}\n{text}");
    }
}
