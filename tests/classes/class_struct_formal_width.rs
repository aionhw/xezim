//! IEEE 1800-2023 §13.5, §7.2.1, §8.25, §20.6.2: an input formal of a packed
//! struct type (a named one, or one named through a class specialization)
//! holds the actual converted to the struct's width, so `$bits` of the formal
//! is the type's width whatever the actual (`'0`, a narrower value): in a
//! class method, a task and a module function. Expected values are the
//! reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_struct_formal_width.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|specialization struct formal",
    "T|PASS|specialization vector formal",
    "T|PASS|named struct formal",
    "T|PASS|named struct formal, narrow actual",
    "T|PASS|member of the formal",
    "T|PASS|task formal",
    "T|PASS|module function formal",
    "T|PASS|module function named struct formal",
    "T|SUMMARY|0",
];

#[test]
fn class_struct_formal_width_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_struct_formal_width_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_struct_formal_width_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
