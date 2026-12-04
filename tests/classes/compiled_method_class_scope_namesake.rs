//! IEEE 1800-2023 §8.25, §23.9: a bare name in a class method resolves in the
//! class scope before the enclosing scopes. A value parameter of a
//! parameterized class (in a static or instance method, a default or explicit
//! specialization, an operand, a select, a loop, beside a type parameter, in
//! a derived class) hides a same-named compilation-unit, package or module
//! variable or module localparam, beside class localparams, statics and
//! member arrays that do the same. A compiled method read the outer
//! declaration: the bare-name arm marked the name as class scope but went on
//! to the signal table. Every case runs on the interpreter and on compiled
//! methods.
//! Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS static method, default specialization",
    "PASS static method, explicit specialization",
    "PASS instance method, default specialization",
    "PASS instance method, explicit specialization",
    "PASS operand and selects",
    "PASS loop bound and body",
    "PASS beside a type parameter",
    "PASS derived class",
    "PASS inherited method",
    "PASS class localparam",
    "PASS static property",
    "PASS member array, one index",
    "PASS member array, variable indices",
    "PASS member array after stores",
    "PASS module array untouched",
    "PASS outer declarations",
];

#[test]
fn class_scope_names_hide_outer_namesakes_in_compiled_methods() {
    check_method_paths(
        include_str!("compiled_method_class_scope_namesake.sv"),
        "top",
        EXPECTED,
    );
}
