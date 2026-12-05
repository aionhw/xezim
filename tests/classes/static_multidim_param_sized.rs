//! IEEE 1800-2023 §7.4.5, §8.9, §8.25: a multi-dimensional static array of a
//! class with a value parameter, sized by that parameter (`static int
//! SQ[N][2]`, `static byte SR[2][N:1]`), has each specialization's shape.
//! Elaboration recorded no shape for it, because a bound naming a parameter
//! has no value there, so its elements read 0; the shape is now evaluated
//! for each specialization. Every case runs on the interpreter and on
//! compiled methods. Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS default specialization",
    "PASS N = 3",
    "PASS foreach over each shape",
    "PASS $size in a method",
];

#[test]
fn param_sized_static_multidim_array_per_specialization() {
    check_method_paths(
        include_str!("static_multidim_param_sized.sv"),
        "top",
        EXPECTED,
    );
}
