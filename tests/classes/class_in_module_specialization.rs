//! IEEE 1800-2023 §8.25, §23.10, §7.2.1: a variable of an instance whose
//! type is named through a class the instantiated module declares itself
//! (`box#(Q)::item_t m;`) is sized and laid out by that class with the
//! instance's arguments, also when other modules declare a class of the same
//! name with another layout, and a non-ANSI port declared with such a type
//! (§23.2.2.3). Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_in_module_specialization.sv");

const EXPECTED: &[&str] = &[
    "T|top|9|1f3",
    "T|s6|10|3f2|3f",
    "T|s3|7|59",
    "T|other|6|06|1",
    "T|vector array|12|a80",
    "T|non-ANSI port|top.n6|10|3f|2|10",
    "T|non-ANSI port|top.n3|7|5|a|7",
    "T|non-ANSI outputs|3f2|5a",
];

#[test]
fn class_in_module_specialization_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_in_module_specialization_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_in_module_specialization_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
