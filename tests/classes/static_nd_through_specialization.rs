//! IEEE 1800-2023 §8.23, §8.25, §20.7 (#1847): a multi-dimensional static
//! array of a parameterized class named through a specialization from outside
//! the class (`p#(3)::SQ[2][1]`, `$size(p#()::SQ)`) is that specialization's
//! array. Only a member chain was read with the specialization active, so an
//! element select found no store and read 0, a write was lost, and the array
//! query functions answered for a scalar (32). Selects, part-selects, members
//! of struct elements, writes and the query functions, through a typedef of
//! the specialization and from a package or another class's method too, on
//! every method and design path. Expected values are the reference
//! simulator's.
use super::reproducer_paths::{check_design_paths, check_method_paths};

const EXPECTED: &[&str] = &[
    "PASS element of p#(3)",
    "PASS element of p#()",
    "PASS element through a typedef",
    "PASS one-dimensional element",
    "PASS three-dimensional element",
    "PASS fixed-size two-dimensional element",
    "PASS fixed-size two-dimensional element of p#()",
    "PASS package class element",
    "PASS index read in the caller's scope",
    "PASS part-select of an element",
    "PASS member of a struct element",
    "PASS $size of p#()",
    "PASS $size of p#(3)",
    "PASS $size through a typedef",
    "PASS $size of the one-dimensional array through a typedef",
    "PASS $size of the second dimension",
    "PASS $size of the third dimension",
    "PASS $size of a row",
    "PASS $left",
    "PASS $right",
    "PASS $high",
    "PASS $dimensions",
    "PASS $unpacked_dimensions",
    "PASS $size of the package class array",
    "PASS read in a method of another class",
    "PASS $size in a method of another class",
    "PASS write from module scope",
    "PASS write seen by the class's method",
    "PASS other specialization untouched",
    "PASS compound write",
    "PASS member write seen by the class's method",
    "PASS member write leaves the other member",
    "PASS write through a typedef",
    "SUMMARY all 33 checks passed",
];

#[test]
fn static_nd_array_through_specialization_method_paths() {
    check_method_paths(
        include_str!("static_nd_through_specialization.sv"),
        "top",
        EXPECTED,
    );
}

#[test]
fn static_nd_array_through_specialization_design_paths() {
    check_design_paths(
        include_str!("static_nd_through_specialization.sv"),
        "top",
        EXPECTED,
    );
}
