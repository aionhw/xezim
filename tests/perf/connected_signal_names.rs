//! §23.3.3, §23.9: a child module that reads an input, in a design that has a
//! constant named like the connected signal: a parameter of another module, an
//! enum label of another module, a package or the compilation unit, or a
//! package's constant. Compiled code took the constant for the signal. The
//! rows are Verilator 5.046's; the row with x is Icarus Verilog 13.0's.

use super::hidden_parameter_names::rows;

const ROWS: &str = "\
T 0 0 404040 4040 b540404040404040 4040\n\
T 1 0 b5b5b5 b5b5 40b5b5b5b5b5b5b5 b5b5\n\
T 0 1 494949 4949 bf49494949494949 4949\n\
T 1 1 bfbfbf bfbf 49bfbfbfbfbfbfbf bfbf\n\
T 0 0 404040 4040 b540404040404040 4040\n\
T 0 0 b5XX40 4040 b540404040404040 4040";

#[test]
fn a_child_reads_the_signal_and_not_a_constant_of_its_name() {
    for jit in ["0", "1"] {
        assert_eq!(
            rows("connected_signal_names.sv", jit),
            ROWS,
            "XEZIM_JIT={jit}"
        );
    }
}
