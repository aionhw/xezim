//! IEEE 1800-2023 §6.18, §8.25, §8.25.1: a class property declared with a
//! type named through a specialization (`box#(PX)::item_t prop;`), a typedef
//! of such a type (`typedef box#(PX)::item_t t9;`) and every variable,
//! property, formal and type operand of that typedef are as wide as the
//! specialization's typedef, not the default specialization's: with a
//! module, package, literal or named argument, as an array or queue element,
//! as a static property, in a derived class and in a class of a package
//! (aionhw/xezim#1770). Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_typedef_property.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|property",
    "T|PASS|property, derived constant",
    "T|PASS|property, package constant",
    "T|PASS|property, literal",
    "T|PASS|property, named argument",
    "T|PASS|property of a typedef",
    "T|PASS|property of a typedef of a typedef",
    "T|PASS|array element",
    "T|PASS|queue element",
    "T|PASS|local of the typedef",
    "T|PASS|formal of the typedef",
    "T|PASS|type operand",
    "T|PASS|derived class, own property",
    "T|PASS|derived class, inherited",
    "T|PASS|hierarchical property",
    "T|PASS|module variable t9",
    "T|PASS|module variable t10",
    "T|PASS|module variable tp",
    "T|PASS|module variable tl",
    "T|PASS|module variable of a typedef of a typedef",
    "T|PASS|type operand of t9",
    "T|PASS|package class property",
    "T|PASS|package class typedef property",
    "T|PASS|class with a value parameter",
    "T|PASS|static property",
    "T|SUMMARY|0",
];

#[test]
fn class_scope_typedef_property_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_typedef_property_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_typedef_property_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
