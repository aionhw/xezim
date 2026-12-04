//! IEEE 1800-2023 §20.6.2, §8.25: `$bits` of a type named through a class
//! specialization in a constant expression (a localparam, a declaration's
//! range) is the width of that specialization's type, with a module, package,
//! literal or named argument, for a class of a module, of `$unit` and of a
//! package. Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_const_bits.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|localparam",
    "T|PASS|localparam of a pair typedef",
    "T|PASS|localparam, package class",
    "T|PASS|localparam, named argument",
    "T|PASS|localparam of a typedef",
    "T|PASS|localparam, package vector",
    "T|PASS|localparam, unit class",
    "T|PASS|declaration range",
    "T|PASS|range from the localparam",
    "T|PASS|run-time operand",
    "T|SUMMARY|0",
];

#[test]
fn class_scope_const_bits_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_const_bits_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_const_bits_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
