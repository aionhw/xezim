//! IEEE 1800-2023 §8.5, §20.6.2: in a method a bare name of a property of the
//! class is that property, also when the design has a variable of the same
//! name, so `$bits` of it is the property's size. A compiled method folded it
//! to the design variable's width (`$bits(w)` of a `bit [3:0]` property read 8
//! beside a module `logic [7:0] w`). Expected values are the reference
//! simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("method_bits_property.sv");

const EXPECTED: &[&str] = &["T|w 4 8", "T|fa 96 160", "T|q 16 96"];

#[test]
fn method_bits_property_compiled_eagerly() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}

#[test]
fn method_bits_property_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn method_bits_property_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}
