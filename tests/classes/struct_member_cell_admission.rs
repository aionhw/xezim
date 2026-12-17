//! IEEE 1800-2023 §7.2, §8.25 (#1714): only a fixed-width integral scalar
//! member of an unpacked struct property is stored as one cell by a compiled
//! method. A member typed by a class type parameter has each
//! specialization's width, and an unpacked array or class handle member is
//! not a scalar; their writes keep their own layout on every path. Expected
//! values are the reference simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("struct_member_cell_admission.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|unpacked array member",
    "T|PASS|class handle member",
    "T|PASS|unpacked typedef member",
    "T|PASS|integral member",
    "T|PASS|type parameter member, shortint",
    "T|PASS|type parameter member, default byte",
    "T|SUMMARY|0",
];

#[test]
fn struct_member_cell_admission_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn struct_member_cell_admission_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn struct_member_cell_admission_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}
