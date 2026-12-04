//! IEEE 1800-2023 §8.25, §6.20.2: code block 2 of #1769. A class declared in
//! a module with a value parameter named like a localparam of that module: the
//! argument of `box#(W)::item_t` is written outside the class, so it is the
//! module's `W` (4) and the type is 8 bits, not the 12 of the class default.
//! The round's own test declares the class in the compilation unit. Checked on
//! a fresh run, a design-cache miss and hit, and a `--compile -o` artifact.
//! Expected values are the reference simulator's.
use super::reproducer_paths::check_design_paths;

const EXPECTED: &[&str] = &["PASS v is 8 bits"];

#[test]
fn issue_1769_module_constant_named_like_a_class_parameter() {
    check_design_paths(include_str!("issue_1769_reproducers.sv"), "top", EXPECTED);
}
