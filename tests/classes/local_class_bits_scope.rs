//! IEEE 1800-2023 §20.6.2, §11.4.14.1, §6.21, §9.3.2: `$bits` and a stream of
//! a local read the local its own frame declares. Whether the operand is a
//! class handle was looked up by name in a table shared by every subroutine,
//! so an `int payload` in one task read 0 because another task declared
//! `pkt_c payload`, and a forked block's `int payload` was taken for its
//! parent's class handle. The `int` values are the reference simulator's; a
//! class handle is sized by its object's members (40 bits) where the
//! reference simulator answers 64.
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("local_class_bits_scope.sv");

const EXPECTED: &[&str] = &[
    "T|tasks 40 32",
    "T|functions 40 32",
    "T|methods 40 32",
    "T|static task 32",
    "T|fork child class 32 40",
    "T|fork child int 40 32",
    "T|stream 01020304",
    "T|tasks again 40 32",
];

#[test]
fn local_class_bits_scope_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn local_class_bits_scope_compiled_eagerly() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}

#[test]
fn local_class_bits_scope_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}
