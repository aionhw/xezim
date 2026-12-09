//! IEEE 1800-2023 §7.5.1, §7.8, §7.9.2, §8.29 (#1714): nested associative
//! rows of an automatic local and of an object's properties, deleted one row
//! at a time, cleared whole, dropped by a resize and released with their
//! frame, leave every other row and its value in place. The expected values
//! are the reference simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("nested_assoc_row_release.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|local rows count",
    "T|PASS|local rows values",
    "T|PASS|local deleted rows gone",
    "T|PASS|local dynamic rows resized",
    "T|PASS|object rows count",
    "T|PASS|object row value",
    "T|PASS|object nested row deleted",
    "T|PASS|object rows cleared",
    "T|PASS|object row after clear",
    "T|SUMMARY|0",
];

#[test]
fn nested_assoc_row_release_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn nested_assoc_row_release_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}
