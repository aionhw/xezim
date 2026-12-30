//! §23.9, §9.2.2.2.1: an array element whose index is a member of a variable
//! (`un[pm.LO]`), in a design whose top module has a parameter named like the
//! member. The index was taken for the parameter: the block that reads the
//! element did not run when the member changed. The rows are Verilator
//! 5.046's, and the number of runs for the constant index is §11.5.3's.

use super::hidden_parameter_names::rows;

const ROWS: &str = "\
T 3 5356 303555 5\n\
T 2 638b 308333 3\n\
T 1 73b0 300bbb b\n\
T 0 84e5 4f8555 5\n\
T 3 941a 4f4999 9\n\
T 2 a44f 4f4444 4\n\
T 1 b474 404777 7\n\
T 0 c4a9 4fc999 9\n\
T 2";

#[test]
fn a_member_named_like_a_parameter_is_a_dependency() {
    for jit in ["0", "1"] {
        let text = rows("member_index_dependency.sv", jit);
        let (runs, values): (Vec<&str>, Vec<&str>) =
            text.lines().partition(|l| l.starts_with("T read "));
        assert_eq!(values.join("\n"), ROWS, "XEZIM_JIT={jit}");
        // `un[pk::LO]` changes once; the other elements change eight times.
        assert_eq!(
            runs,
            ["T read 3", "T read 4", "T read 4"],
            "XEZIM_JIT={jit}"
        );
    }
}
