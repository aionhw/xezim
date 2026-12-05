//! IEEE 1800-2023 §7.2.1, §7.4, §8.25, §8.25.1 (#1840): a queue, fixed,
//! dynamic or associative array of a packed struct typedef whose members are
//! sized by a class value parameter, as a property or as a method local named
//! through the class's own specialization (`box#(W)::item_t q[$]`), and a
//! struct typedef member named that way, are laid out with the object's
//! specialization: element member reads and writes, `$bits` of an element,
//! pushes from module scope, a second specialization and a derived class.
//! Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_param_struct_collections.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|queue property",
    "T|PASS|array property",
    "T|PASS|dynamic array property",
    "T|PASS|associative property",
    "T|PASS|string-keyed associative property",
    "T|PASS|two-dimensional array property",
    "T|PASS|struct property",
    "T|PASS|queue property named through the class",
    "T|PASS|queue property tag",
    "T|PASS|other specialization queue",
    "T|PASS|other specialization array",
    "T|PASS|other specialization scoped queue",
    "T|PASS|inherited queue",
    "T|PASS|element bits",
    "T|PASS|element bits, other specialization",
    "T|PASS|whole element fill",
    "T|PASS|queue member write",
    "T|PASS|array member write",
    "T|PASS|dynamic member write",
    "T|PASS|associative member write",
    "T|PASS|two-dimensional member write",
    "T|PASS|struct member write",
    "T|PASS|scoped queue member write",
    "T|PASS|foreach member reads",
    "T|PASS|push from module scope",
    "T|PASS|member write from module scope",
    "T|PASS|local queue",
    "T|PASS|local array",
    "T|PASS|local dynamic array",
    "T|PASS|local associative array",
    "T|PASS|local queue member write",
    "T|PASS|local queue, other specialization",
    "T|PASS|local array, other specialization",
    "T|PASS|pop_front then member",
    "T|PASS|member of a struct typedef",
    "T|PASS|member of a struct typedef, other specialization",
    "T|PASS|member of a struct typedef, named arguments",
    "T|PASS|queue of a struct typedef with such a member",
    "T|SUMMARY|0",
];

#[test]
fn class_param_struct_collections_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_param_struct_collections_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_param_struct_collections_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}

#[test]
fn class_param_struct_collections_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
