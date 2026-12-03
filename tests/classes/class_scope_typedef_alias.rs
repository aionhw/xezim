//! IEEE 1800-2023 §6.18, §8.25, §8.25.1: a typedef a parameterized class
//! declares as another of its typedefs (`typedef item_t alias_t;`, with
//! packed dimensions, an alias of an alias, of a vector or an enum typedef)
//! stands for that typedef under the arguments written at the use site, so
//! `box#(6)::alias_t` is as wide as `box#(6)::item_t`, in a method local, a
//! formal, a type operand, a module-body declaration, a process local and the
//! default specialization (aionhw/xezim#1768). Expected values are the
//! reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_typedef_alias.sv");

const EXPECTED: &[&str] = &[
    "T|struct|10|alias2|9|pair|18|triple|30|unpacked|18",
    "T|vec|5|vec_sq|25|enum|5|derived|10",
    "T|operand|10|literal|11|default|12|formal|10",
    "T|value|501",
    "T|module|10|9|18|process|10",
];

#[test]
fn class_scope_typedef_alias_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_typedef_alias_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_typedef_alias_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
