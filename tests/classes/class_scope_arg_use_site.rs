//! IEEE 1800-2023 §8.25, §6.20.2, §23.10: the arguments of a specialization
//! named as a type prefix (`box#(Q)::item_t`) are constant expressions of the
//! scope that writes them. In a module instantiated with its own parameter
//! they read that instance's parameters (a header parameter, a derived
//! localparam, an expression, a named argument, a typedef; instances in a
//! generate loop, an array of instances, a `defparam`, an interface, an
//! instance inside an instance), and a module constant named like a class
//! parameter is the module's (aionhw/xezim#1769). Expected values are the
//! reference simulator's; lines from separate processes compare sorted.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_arg_use_site.sv");

const EXPECTED: &[&str] = &[
    "T|ifc|5|9",
    "T|leaf|top.arr[0]|7|11",
    "T|leaf|top.arr[1]|7|11",
    "T|leaf|top.d|5|9",
    "T|leaf|top.m2.l|4|8",
    "T|leaf|top.m4.l|8|12",
    "T|mid|2|6",
    "T|mid|4|8",
    "T|same_name|3|7",
    "T|sub|2|6|7|8|6|6",
    "T|sub|4|8|9|10|8|8",
    "T|sub|5|9|10|11|9|9",
    "T|sub|6|10|11|12|10|10",
    "T|top|8",
];

#[test]
fn class_scope_arg_use_site_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_arg_use_site_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_arg_use_site_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
