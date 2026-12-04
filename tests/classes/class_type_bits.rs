//! IEEE 1800-2023 §20.6.2, §6.24.3, §11.4.14.1, §8.4, §8.25: `$bits` sizes its
//! operand as a bit stream, and a class handle streams the data members of the
//! object it references (base class members first, statics excluded), not the
//! handle, which has no bit representation (§8.4); a null handle streams
//! nothing. So `$bits` of a class handle is the size of its object's members,
//! and `$bits` of a class TYPE (a class, a typedef of one, a specialization,
//! or a type parameter bound to one, in a class method or a module) is that of
//! an object of the class whose handles and dynamically sized members are null
//! or empty. A class-typed type parameter read 1 (follow-up on
//! aionhw/xezim#1737). The reference simulator answers 64, the size of its
//! handles, for every class operand; the expected values follow the LRM. The
//! integral line (`holder#(int)`) is the reference simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("class_type_bits.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|class type",
    "T|PASS|empty class type",
    "T|PASS|typedef of a class",
    "T|PASS|class type with dynamic members",
    "T|PASS|value-parameter specialization",
    "T|PASS|default specialization",
    "T|PASS|type-parameter member, integral",
    "T|PASS|type-parameter member, class",
    "T|PASS|static method, type parameter",
    "T|PASS|type parameter bound to an empty class",
    "T|PASS|type parameter bound by name",
    "T|PASS|type parameter bound to a typedef",
    "T|PASS|type parameter bound to a specialization",
    "T|PASS|type parameter bound to int",
    "T|PASS|method, type parameter",
    "T|PASS|null handle",
    "T|PASS|null handle property",
    "T|PASS|handle",
    "T|PASS|handle property",
    "T|PASS|this",
    "T|PASS|object with empty members",
    "T|PASS|object with dynamic members",
    "T|PASS|object with a handle member",
    "T|PASS|handle in an always block",
    "T|PASS|module type parameter",
    "T|PASS|module variable of a type parameter",
    "T|PASS|module type parameter, empty class",
    "T|SUMMARY|0",
];

#[test]
fn class_type_bits_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_type_bits_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}
