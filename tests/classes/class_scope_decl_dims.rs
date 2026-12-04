//! IEEE 1800-2023 §7.4.1, §8.25: packed dimensions written on a declaration
//! whose type is named through a class specialization (`box#(PX)::item_t
//! [1:0] v;`, `box#(PX)::vec_t [3:0] v;`) make it a packed array of that
//! specialization's type: a module variable, a typedef, a property and a local
//! are as wide as the specialization's elements and are selected element by
//! element. Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_decl_dims.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|struct array width",
    "T|PASS|two-dimensional struct array width",
    "T|PASS|vector array width",
    "T|PASS|array of a pair typedef width",
    "T|PASS|unpacked array element width",
    "T|PASS|named argument width",
    "T|PASS|typedef of a vector array width",
    "T|PASS|struct array elements",
    "T|PASS|struct array element read",
    "T|PASS|vector array element",
    "T|PASS|two-dimensional struct array element",
    "T|PASS|vector array property",
    "T|PASS|vector array local width",
    "T|SUMMARY|0",
];

#[test]
fn class_scope_decl_dims_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_decl_dims_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_decl_dims_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
