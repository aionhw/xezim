//! §7.2.1, §23.9: a member of a packed structure is not a constant, whatever
//! enum label, parameter or localparam has its name in another module or in a
//! package. Compiled code took the constant for the member, so a write to one
//! register of a register file also wrote those whose strobes were named like
//! a label. The rows are Verilator 5.046's.

use super::hidden_parameter_names::rows;

const REGISTERS: &str = "\
T 0 00000031 00 31 0000 0000 0000 0000\n\
T 1 00006231 00 62 0000 1111 1111 1111\n\
T 2 00936231 00 93 0000 1111 0000 0000\n\
T 3 c4936231 00 c4 1111 1111 1111 1111\n\
T 4 c4936231 f0 ff 0000 0000 0000 0000\n\
T 0 c4936226 f0 26 0000 1111 1111 1111\n\
T done 1";

const PACKAGE_REGISTERS: &str = "\
T 0 ffffffffffff10 10 ffffffffffff10 10\n\
T 1 ffffffffff1110 11 ffffffffff1110 11\n\
T 2 ffffffff121110 12 ffffffff121110 12\n\
T 3 ffffff13121110 13 ffffff13121110 13\n\
T 4 ffff1413121110 14 ffff1413121110 14\n\
T 5 ff151413121110 15 ff151413121110 15\n\
T 6 16151413121110 16 16151413121110 16\n\
T 7 16151413121110 00 16151413121110 00";

#[test]
fn a_strobe_named_like_a_constant_selects_its_register_only() {
    for jit in ["0", "1"] {
        assert_eq!(
            rows("member_constant_names.sv", jit),
            REGISTERS,
            "XEZIM_JIT={jit}"
        );
    }
}

/// The design prints a row for each form whose five members don't all have
/// the driven value.
#[test]
fn every_form_reads_the_member() {
    for jit in ["0", "1"] {
        assert_eq!(
            rows("member_read_forms.sv", jit),
            "T done",
            "XEZIM_JIT={jit}"
        );
    }
}

/// The constants are a package's, in a module that imports it with a wildcard
/// (§26.3) and in one that does not.
#[test]
fn a_strobe_named_like_a_package_constant_selects_its_register_only() {
    for jit in ["0", "1"] {
        assert_eq!(
            rows("member_package_names.sv", jit),
            PACKAGE_REGISTERS,
            "XEZIM_JIT={jit}"
        );
    }
}

/// The constants are declared in the compilation unit, in the top module, in
/// an imported package or in the module that has the structure.
#[test]
fn a_constant_of_an_enclosing_scope_is_not_the_member() {
    const ROWS: &str = "\
T 1 ffff ffff ffff ffff ffff\n\
T 0 0000 0000 0000 0000 0000\n\
T 1 ffff ffff ffff ffff ffff";
    for jit in ["0", "1"] {
        assert_eq!(
            rows("member_constant_scopes.sv", jit),
            ROWS,
            "XEZIM_JIT={jit}"
        );
    }
}
