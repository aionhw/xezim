//! IEEE 1800-2023 §8.25, §7.2, §10.9.2, §23.9: code block 1 of #1704, the
//! reporter's self-checking design, which is the round's fixture
//! `class_param_struct_member.sv`. That test runs it through the library
//! entry point, where the default tier leaves every method on the
//! interpreter; this one also runs it with every method compiled on its first
//! call, where the shadowed-parameter control (`shadow_int#()::getW()` beside a
//! compilation-unit `int ShW`) read the outer variable. The reference
//! simulator prints `TEST_PASS`.
use super::reproducer_paths::check_method_paths;

#[test]
fn issue_1704_struct_parameter_member_on_every_method_path() {
    check_method_paths(
        include_str!("class_param_struct_member.sv"),
        "top",
        &["TEST_PASS"],
    );
}
