//! IEEE 1800-2023 §7.2.1, §8.25, §23.2.2.3, §26.3: a port of an instance and
//! a package variable whose type is named through a class specialization
//! have that specialization's width and member layout: a port's arguments
//! are read in the instance (`input box#(Q)::item_t x`), a package
//! variable's in the package (`pbox#(P)::item_t pv;`), whether the package is
//! imported or not. Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_port_pkg_var.sv");

const EXPECTED: &[&str] = &[
    "T|package variable|10|11|20",
    "T|package variable members|2a5|2a",
    "T|port|top.u5|9|9|1d|6",
    "T|port|top.u3|7|7|5|2",
    "T|port literal|8|b|1",
    "T|outputs|1d6|52",
    "T|imported package variable|10|20|fc007",
];

#[test]
fn class_scope_port_pkg_var_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_port_pkg_var_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_port_pkg_var_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
