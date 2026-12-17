//! IEEE 1800-2023 §8.12 (#1714): `b = new a` gives the copy its own nested
//! collection rows (dynamic arrays of associative arrays, struct-member
//! collections, fixed and queue arrays of associative arrays): a delete,
//! write or clear through the copy leaves the source's rows, and the copy's
//! rows outlive the source object, on every path and under a collecting
//! heap. Expected values are the reference simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("shallow_copy_nested_rows.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|dynamic of associative: source row kept",
    "T|PASS|dynamic of associative: copy row deleted",
    "T|PASS|dynamic of associative, one level",
    "T|PASS|dynamic of associative: rows written apart",
    "T|PASS|dynamic of associative: copy row cleared",
    "T|PASS|struct member dynamic of associative",
    "T|PASS|struct member associative",
    "T|PASS|struct member queue",
    "T|PASS|struct member dynamic array",
    "T|PASS|associative of structs",
    "T|PASS|fixed of associative",
    "T|PASS|queue of associative",
    "T|PASS|copy rows outlive the source",
    "T|SUMMARY|0",
];

#[test]
fn shallow_copy_nested_rows_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn shallow_copy_nested_rows_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn shallow_copy_nested_rows_under_stress_collection() {
    check_cli_paths(SRC, &[("XEZIM_CLASS_GC", "stress")], EXPECTED);
}
