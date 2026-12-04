//! IEEE 1800-2023 §6.19.3, §7.4.1, §7.4.4: code block 0 of #1775, the
//! reporter's self-checking design. An element of a packed array of enums is
//! read into an enum variable, struct member, formal, return value, `for`
//! initializer, declaration initializer and continuous assignment without a
//! cast. Beyond the round's own test it runs the whole design, with a task of a
//! class property, an `output` formal, the unpacked, queue, dynamic and
//! associative array controls, `case` on an element, a parenthesized element
//! and an assignment pattern member, on every method path. (Its two-dimensional
//! check reads `CHOCOLATE`, whose value 1 does not show a one-bit read.)
//! Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &["TEST_PASS"];

#[test]
fn issue_1775_packed_enum_array_element_reads() {
    check_method_paths(
        include_str!("issue_1775_reproducers.sv"),
        "comprehensive_mwe",
        EXPECTED,
    );
}
