//! IEEE 1800-2023 §7.2, §6.11.3, §8.5 (#1714): a class method's write of a
//! member of an unpacked struct property (`p.a = x`) stores the member's
//! own width and signedness on every path: interpreted, compiled at the
//! first call, compiled after the call-count tier, and through the
//! one-statement setter shortcut. Expected values are the reference
//! simulator's.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("struct_member_cell_store.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|negative value into unsigned members",
    "T|PASS|value wider than the member",
    "T|PASS|64-bit value",
    "T|PASS|member in an expression",
    "T|PASS|setter, unsigned member",
    "T|PASS|setter, signed member",
    "T|PASS|setter members in an expression",
    "T|PASS|setter after the loop",
    "T|SUMMARY|0",
];

#[test]
fn struct_member_cell_store_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn struct_member_cell_store_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn struct_member_cell_store_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}
