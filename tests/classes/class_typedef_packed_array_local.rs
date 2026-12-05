//! IEEE 1800-2023 §7.4.1, §8.25: a method local that is a packed array of a
//! class typedef sized by a class value parameter (`item_t [1:0] la;`) is
//! sized with the specialization's element width; it was the width with the
//! parameter unbound, so `$bits(la)` read 6 where 14 and member reads 0.
//! Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_typedef_packed_array_local.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|struct array",
    "T|PASS|struct array, other specialization",
    "T|PASS|two-dimensional struct array",
    "T|PASS|vector array",
    "T|PASS|nested struct array",
    "T|PASS|whole value",
    "T|PASS|class without parameters",
    "T|SUMMARY|0",
];

#[test]
fn class_typedef_packed_array_local_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_typedef_packed_array_local_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_typedef_packed_array_local_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}

#[test]
fn class_typedef_packed_array_local_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
