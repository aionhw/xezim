//! §23.9: a variable hides a parameter of the same name that is declared
//! farther out: in the top module, in a package that its module imports, or
//! in another instance. Compiled code folded the name to the parameter's
//! value where it looks for a constant: the left operand of `&&` and `||`, an
//! index or a bound, a case label, the exponent of `**`. The rows are
//! Verilator 5.046's.

use std::path::PathBuf;
use std::process::Command;

const ROWS: &str = "\
T 1 0000000 000100110 0010010 02526 03600 000000000\n\
T 4 0000010 010001110 0011001 01506 001f0 000000100\n\
T 7 1111111 110000000 0001000 e850c 8000e 001010100\n\
T 2 1000110 101100000 1100100 3454c 1c000 101010000\n\
T 5 0000000 010001000 0100010 02504 02a00 000000000\n\
T 0 0000010 000100110 0010001 01916 000d0 000000100\n\
T 3 1111111 111100110 1001000 78586 80007 101010000\n\
T 6 1000110 110000110 1100100 f4502 7c000 101010100\n\
T 1 0000000 000101000 0010010 0252c 02600 000000000\n\
T 4 0000010 010001000 0001001 0150c 001b0 000000000\n\
T 7 1111111 110001110 1001000 b8502 8000b 101010100\n\
T 2 1000110 101100110 1100100 b4546 5c000 101010100\n\
T done 1 6";

/// The `T` lines of `tests/perf/<file>`, in native code from the first wake
/// when `jit` is "1" and the build has it.
pub(super) fn rows(file: &str, jit: &str) -> String {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/perf")
        .join(file);
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&source)
        .env("XEZIM_JIT", jit)
        .env("XEZIM_JIT_EAGER", "1")
        .output()
        .expect("run design");
    let text = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
    assert!(!rows.is_empty(), "{text}");
    rows.join("\n")
}

#[test]
fn a_variable_hides_a_parameter_of_its_name() {
    for jit in ["0", "1"] {
        assert_eq!(
            rows("hidden_parameter_names.sv", jit),
            ROWS,
            "XEZIM_JIT={jit}"
        );
    }
}
