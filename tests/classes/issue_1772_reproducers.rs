//! IEEE 1800-2023 §7.2.2, §7.10.2, §11.4.11: code blocks 1 and 2 of #1772,
//! elements of a class property's fixed, queue, dynamic and associative arrays
//! of unpacked structs (with an unpacked array member) pushed into a queue and
//! selected by a conditional. Beyond the round's own tests they check a plain
//! struct property as the arm of a conditional stored into a queue element,
//! the module-level controls, the conditional loop through a handle at module
//! scope, and the loop in a class method over a struct with an array member,
//! each on every method path. Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED_1: &[&str] = &[
    "PASS push_back arr[1].x",
    "PASS push_back arr[1].y",
    "PASS push_back arr[1].v[1]",
    "PASS push_back arr[k].x",
    "PASS push_back this.arr[3].v[1]",
    "PASS push_front arr[1]",
    "PASS push_front arr[3]",
    "PASS insert arr[2] at 0",
    "PASS push_back after insert",
    "PASS push_back queue element",
    "PASS push_back dynamic element",
    "PASS push_back assoc element",
    "PASS push_back plain property",
    "PASS push_back from module scope",
    "PASS arr[1] = t ? q[2] : q[3]",
    "PASS   (second member)",
    "PASS arr[2] = f ? q[2] : q[3]",
    "PASS arr[k] = t ? dyn[1] : dyn[2]",
    "PASS q[0] = t ? aa[k] : aa[j]",
    "PASS dyn[0] = f ? arr2[0] : arr2[3]",
    "PASS aa[k] = t ? arr2[1] : arr2[2]",
    "PASS d = t ? q[1] : arr2[1]",
    "PASS q[3] = f ? d : arr2[2]",
    "PASS arr2[0] = t ? this.arr2[1] : this.q[1]",
    "PASS module scope, true arm",
    "PASS module scope, false arm",
    "PASS control: module-level push_back",
    "PASS control: module-level conditional",
    "PASS control: module-level queue arm",
    "PASS loop through a handle",
    "PASS all checks",
];

const EXPECTED_2: &[&str] = &["PASS loop in a method: hits=15000"];

/// Straight-line pushes and conditionals in methods and at module scope.
#[test]
fn issue_1772_struct_element_push_and_conditional() {
    check_method_paths(
        include_str!("issue_1772_reproducers_1.sv"),
        "top",
        EXPECTED_1,
    );
}

/// The conditional between pushed elements in a loop of a class method.
#[test]
fn issue_1772_struct_element_conditional_loop() {
    check_method_paths(
        include_str!("issue_1772_reproducers_2.sv"),
        "top",
        EXPECTED_2,
    );
}
