//! IEEE 1800-2023 §5.7.1, §7.2.1, §8.9: an unsized fill (`'0`, `'1`) assigned
//! to a static packed-struct property in a method takes the property's
//! width, so the members written after it, a read through the class scope
//! and member writes from outside see the whole struct. Expected values are
//! the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_static_struct_fill.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|fill of ones",
    "T|PASS|fill of ones, anonymous struct",
    "T|PASS|fill of ones, vector",
    "T|PASS|width after a fill",
    "T|PASS|members after a zero fill",
    "T|PASS|member read through the class scope",
    "T|PASS|member read through a handle",
    "T|PASS|member read in a method",
    "T|PASS|anonymous struct members",
    "T|PASS|member written through the class scope",
    "T|PASS|member written through a handle",
    "T|SUMMARY|0",
];

#[test]
fn class_static_struct_fill_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_static_struct_fill_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_static_struct_fill_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
