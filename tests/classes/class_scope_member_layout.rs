//! IEEE 1800-2023 §6.18, §7.2.1, §7.4.1, §8.25, §18.4: the members of a
//! packed struct named through a class specialization (`box#(PX)::item_t`)
//! are laid out as that specialization's struct, not the default
//! specialization's: member writes and reads through a class property, a
//! property of a typedef, a module variable, an instance variable, an
//! element of a packed array of the struct, a nested struct, a method local,
//! a formal, a class of a package and a randomized property land in the
//! specialization's bits. Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_member_layout.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|property",
    "T|PASS|property of a typedef",
    "T|PASS|property member read",
    "T|PASS|property written from outside",
    "T|PASS|property member read from outside",
    "T|PASS|packed array property",
    "T|PASS|nested struct property",
    "T|PASS|package class property",
    "T|PASS|method local",
    "T|PASS|formal",
    "T|PASS|return value",
    "T|PASS|module variable",
    "T|PASS|module variable member read",
    "T|PASS|module variable of a typedef",
    "T|PASS|packed array module variable",
    "T|PASS|packed array process local",
    "T|PASS|nested struct",
    "T|PASS|enum member",
    "T|PASS|packed union",
    "T|PASS|named argument",
    "T|PASS|package class",
    "T|PASS|instance variable",
    "T|PASS|instance variable member read",
    "T|PASS|randomized property",
    "T|SUMMARY|0",
];

#[test]
fn class_scope_member_layout_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_member_layout_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_member_layout_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
