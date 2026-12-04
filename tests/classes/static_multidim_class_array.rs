//! IEEE 1800-2023 §7.4.5, §8.9, §10.9.1: a multi-dimensional static array of a
//! class (`static int S[2][2]`) is one shared store of elements. Elaboration
//! kept only its first dimension, so the store was a 1-D array of 32-bit
//! cells: `S[1][0] = 45` set one bit of cell 1, reads gave 1 or 0, the
//! initializer was not distributed and writes from module scope were lost.
//! The full shape now registers a 2-D or N-D store, reached through a bare
//! name in static and instance methods, `Cls::S`, a handle and an inherited
//! name, with `foreach`, `$size` and a nested-pattern initializer. Every case
//! runs on the interpreter and on compiled methods. Expected values are the
//! reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS static method",
    "PASS instance method",
    "PASS read-modify-write in a method",
    "PASS byte element, three dimensions",
    "PASS logic element, descending first dimension",
    "PASS packed struct element",
    "PASS class scope reads",
    "PASS class scope logic and struct",
    "PASS inherited through the derived class",
    "PASS inherited through the base class",
    "PASS handle reads",
    "PASS pattern initializer",
    "PASS writes from module scope",
    "PASS foreach",
    "PASS $size",
    "PASS value-parameter class, two specializations",
];

#[test]
fn static_multidim_class_array_is_one_store_of_elements() {
    check_method_paths(
        include_str!("static_multidim_class_array.sv"),
        "top",
        EXPECTED,
    );
}
