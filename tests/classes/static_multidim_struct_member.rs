//! IEEE 1800-2023 §7.2.1, §7.4.5, §8.9, §23.9: a member of a packed-struct
//! element of a multi-dimensional static class array (`SP[1][1].b`) selects
//! that element's bits. The store's key had no struct layout, so the member
//! read 0, and beside a same-named module array a member write in a static
//! method landed in the module array. Every case runs on the interpreter and
//! on compiled methods. Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS member reads in a static method",
    "PASS member reads in an instance method",
    "PASS class scope member reads",
    "PASS member write keeps the other member",
    "PASS module array untouched",
];

#[test]
fn static_multidim_struct_element_members() {
    check_method_paths(
        include_str!("static_multidim_struct_member.sv"),
        "top",
        EXPECTED,
    );
}
