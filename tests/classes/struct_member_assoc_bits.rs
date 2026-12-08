//! IEEE 1800-2023 §20.6.2, §11.4.14 (#1714): `$bits` and a streaming
//! concatenation of an associative array member of an object's struct
//! property (`obj.st.aa`) use its current entries, as for any other
//! associative array. The stream values are the reference simulator's; it
//! returns the element width for `$bits` of the associative member, where
//! §20.6.2 sizes a dynamically sized operand by its contents (96 for three
//! `int` entries, 0 when empty), which this follows.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("struct_member_assoc_bits.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|empty associative member",
    "T|PASS|associative member bits",
    "T|PASS|associative member stream",
    "T|PASS|queue member bits",
    "T|PASS|queue member stream",
    "T|SUMMARY|0",
];

#[test]
fn struct_member_assoc_bits_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn struct_member_assoc_bits_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}
