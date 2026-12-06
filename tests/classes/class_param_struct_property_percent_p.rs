//! IEEE 1800-2023 §21.2.1.7, §8.25: `%p` of a class property whose packed
//! struct type depends on a class parameter prints at the specialization of
//! the object that owns it (#1842): queue, fixed, dynamic and associative
//! array properties and their elements, a struct property whose member is
//! another class typedef and its member select, printed in a method, from
//! module scope, through a handle chain and from a method of another class.
//! From outside the object the members printed one bit wide or the value as
//! one number. Values are the reference simulator's (it prints the members in
//! decimal); an unwritten 4-state element prints its members as x.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("class_param_struct_property_percent_p.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|method, queue",
    "T|PASS|method, queue element",
    "T|PASS|method, fixed array",
    "T|PASS|method, fixed element",
    "T|PASS|method, this element",
    "T|PASS|method, dynamic array",
    "T|PASS|method, associative array",
    "T|PASS|method, nested struct",
    "T|PASS|method, member select",
    "T|PASS|method, queue of nested",
    "T|PASS|method, unwritten array",
    "T|PASS|module, queue",
    "T|PASS|module, queue element",
    "T|PASS|module, fixed array",
    "T|PASS|module, fixed element",
    "T|PASS|module, dynamic array",
    "T|PASS|module, dynamic element",
    "T|PASS|module, associative array",
    "T|PASS|module, associative element",
    "T|PASS|module, nested struct",
    "T|PASS|module, member select",
    "T|PASS|module, queue of nested",
    "T|PASS|module, unwritten array",
    "T|PASS|chain, queue",
    "T|PASS|chain, fixed element",
    "T|PASS|chain, member select",
    "T|PASS|chain, nested struct",
    "T|PASS|chain, dynamic array",
    "T|PASS|other class, queue",
    "T|PASS|other class, fixed element",
    "T|PASS|other class, member select",
    "T|PASS|other class, associative",
    "T|SUMMARY|0",
];

#[test]
fn class_param_struct_property_percent_p_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_param_struct_property_percent_p_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_param_struct_property_percent_p_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}
