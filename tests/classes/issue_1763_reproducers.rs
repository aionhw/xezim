//! IEEE 1800-2023 §7.2.2, §8.5, §10.4.1: the first code block of #1763, a
//! whole copy of an unpacked-struct class property in a class method followed
//! by a member read: once, in a loop, with the copy made by another method of
//! the class and with the member read by a function. The round's own test
//! covers the copy forms; this one adds the copy inside a called method and a
//! single copy outside a loop, on every method path. Expected values are the
//! reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS copy once",
    "PASS copy then read in a loop",
    "PASS member write (control)",
    "PASS copy in another method",
    "PASS copy then call that reads",
    "PASS all checks",
];

#[test]
fn issue_1763_struct_property_copy_reproducer() {
    check_method_paths(include_str!("issue_1763_reproducers.sv"), "top", EXPECTED);
}
