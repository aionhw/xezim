//! IEEE 1800-2023 §8.25, §8.25.1, §6.20.2, §6.18: the arguments of a class
//! specialization named as a type prefix (`box#(PX)::item_t`) are constant
//! expressions that may name a module localparam, a header parameter, a
//! package or `$unit` constant, or an expression of them, and a class default
//! or typedef dimension may name one too. The type is as wide as that
//! specialization's typedef on a fresh run, a design-cache hit, from a
//! `--compile -o` artifact and in a module-body declaration (aionhw/xezim#1755).
//! Expected values are the reference simulator's.
use super::spec_width_paths::{check_cli_paths, check_library};

const SRC: &str = include_str!("class_scope_arg_design_params.sv");

const EXPECTED: &[&str] = &[
    "T|local|9|pkg|10|unit|11|header|8",
    "T|expr|10|derived|10|named|9|literal|7",
    "T|typedef|9|subclass|9|dims|10",
    "T|default|11|default_overridden|10",
    "T|operand|10|formal|9|return|10|queue|9",
    "T|value|501",
    "T|process|9|module_decl|9|10",
];

#[test]
fn class_scope_arg_design_params_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_scope_arg_design_params_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_scope_arg_design_params_from_a_library_run() {
    check_library(SRC, EXPECTED);
}
