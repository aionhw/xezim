//! IEEE 1800-2023 §6.18, §7.2.1, §8.25, §20.6.2 (#1841): a struct typedef of
//! a class with a value parameter whose member is another typedef of the class
//! is laid out with the object's specialization. A member write no longer cuts
//! the property to the unbound width, nested member reads and writes land in
//! the right bits, and `$bits` of the type in a method is the specialization's.
//! Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_typedef_nested_struct_layout.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|bits after member write",
    "T|PASS|nested member",
    "T|PASS|nested member, other specialization",
    "T|PASS|nested tag and z",
    "T|PASS|whole inner fill",
    "T|PASS|inner and property bits",
    "T|PASS|type bits in a method",
    "T|PASS|type bits, other specialization",
    "T|PASS|three-level member",
    "T|PASS|union member",
    "T|PASS|whole value",
    "T|PASS|derived member",
    "T|PASS|derived type bits",
    "T|PASS|member write from module scope",
    "T|PASS|bits from module scope",
    "T|SUMMARY|0",
];

#[test]
fn class_typedef_nested_struct_layout_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_typedef_nested_struct_layout_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_typedef_nested_struct_layout_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}

#[test]
fn class_typedef_nested_struct_layout_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
