//! IEEE 1800-2023 §8.13, §8.25, §8.25.1 (#1844): a type named through a
//! class specialization as the type argument of an `extends` clause
//! (`class d extends holder#(box#(PX)::item_t, 4)`) binds the base class's
//! type parameter to that type. The argument reached the simulator as
//! unknown, so `T` kept its default `int` (`$bits(val)` 32 where 9). Literal
//! and constant arguments, a vector typedef whose name another class also
//! declares, the derived class's own parameter, named arguments, one more
//! level of inheritance, and member reads and writes, on every method and
//! design path. Expected values are the reference simulator's.
use super::reproducer_paths::{check_design_paths, check_method_paths};

const EXPECTED: &[&str] = &[
    "PASS $bits(val) in the derived class",
    "PASS $bits(val) in the base class",
    "PASS value argument beside it",
    "PASS literal specialization argument",
    "PASS default value parameter beside it",
    "PASS vector typedef",
    "PASS derived class parameter, default",
    "PASS derived class parameter, specialized",
    "PASS named arguments",
    "PASS named value argument",
    "PASS one more level of inheritance",
    "PASS member data after a fill",
    "PASS member tag after a fill",
    "PASS member write",
    "PASS $bits of the property through a handle",
    "SUMMARY all 15 checks passed",
];

#[test]
fn extends_spec_scoped_type_arg_method_paths() {
    check_method_paths(
        include_str!("extends_spec_scoped_type_arg.sv"),
        "top",
        EXPECTED,
    );
}

#[test]
fn extends_spec_scoped_type_arg_design_paths() {
    check_design_paths(
        include_str!("extends_spec_scoped_type_arg.sv"),
        "top",
        EXPECTED,
    );
}
