//! IEEE 1800-2023 §6.20.2, §6.22.1, §25.9 (#1843): two virtual interface
//! types are the same type when their parameter values are the same. The key
//! of a class specialized with such a type spelled a value argument as
//! written (`32'd4` was not `4`), could not evaluate a default that reads a
//! type parameter (`W = $bits(T) + A`), and read a real parameter's default
//! as an integer (`S = R * 2.0`), so `db#(virtual I#(...))` named another
//! specialization and read another static array. Sized, based and signed
//! literals, defaults reading a type parameter (built-in, vector, typedef),
//! and real parameters given as reals, integers or exponent forms, on every
//! method and design path. Expected values are the reference simulator's.
use super::reproducer_paths::{check_design_paths, check_method_paths};

const EXPECTED: &[&str] = &[
    "PASS type parameter spelled out",
    "PASS W = $bits(T) + A spelled out as 34",
    "PASS every parameter by position",
    "PASS another type parameter is another type",
    "PASS W of a byte T spelled out as 11",
    "PASS W of an int T is another type",
    "PASS W of a vector T",
    "PASS vector T spelled out",
    "PASS W of a typedef T",
    "PASS sized literal argument, N = 32'd4",
    "PASS binary literal argument",
    "PASS unsized based literal argument",
    "PASS signed literal and a sized dependent value",
    "PASS N = 4 and M = 5 spelled out",
    "PASS another dependent value is another type",
    "PASS real parameter and its dependent default spelled out",
    "PASS integer literal for a real parameter",
    "PASS integer literal for the dependent real parameter",
    "PASS exponent form of the real value",
    "PASS real default spelled out",
    "PASS both real defaults spelled out",
    "PASS another dependent real value is another type",
    "PASS another real value is another type",
    "SUMMARY all 23 checks passed",
];

#[test]
fn vif_key_folded_defaults_method_paths() {
    check_method_paths(include_str!("vif_key_folded_defaults.sv"), "top", EXPECTED);
}

#[test]
fn vif_key_folded_defaults_design_paths() {
    check_design_paths(include_str!("vif_key_folded_defaults.sv"), "top", EXPECTED);
}
