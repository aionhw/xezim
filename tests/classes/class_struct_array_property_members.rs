//! IEEE 1800-2023 §7.2, §7.4, §8.25: a member of an element of a fixed-array
//! class property whose element type is an anonymous packed struct, or a
//! struct named through a class specialization, is written and read in that
//! element's bits, as for an element of a named struct type: in a method,
//! through a handle, and in a two-dimensional array. Expected values are the
//! reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_struct_array_property_members.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|anonymous struct element",
    "T|PASS|anonymous struct member read",
    "T|PASS|anonymous struct member read in a method",
    "T|PASS|named struct element",
    "T|PASS|specialization struct element",
    "T|PASS|specialization struct member read",
    "T|PASS|two-dimensional element",
    "T|PASS|two-dimensional member read",
    "T|PASS|member written from outside",
    "T|SUMMARY|0",
];

#[test]
fn class_struct_array_property_members_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_struct_array_property_members_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_struct_array_property_members_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
