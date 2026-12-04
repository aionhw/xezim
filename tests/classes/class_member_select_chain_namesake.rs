//! IEEE 1800-2023 §7.4.1, §7.4.5, §8.4, §23.9: a select chain on a bare name
//! in a class method selects from the class member that name declares, not
//! from a same-named module, package or localparam array. A compiled method
//! resolved the constant-index chain `G[1][0]` (2-D and 3-D, a part select, an
//! inherited member, a read-modify-write) to the module array's flattened
//! element, because its class-scope check looked only at a bare name and not
//! at the root of a chain. Every case runs on the interpreter and on compiled
//! methods. Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS 2-D member, constant indices",
    "PASS 3-D member, constant indices",
    "PASS 1-D member",
    "PASS packed member element",
    "PASS part select of a 2-D element",
    "PASS inherited 2-D member",
    "PASS member named like a localparam array",
    "PASS member named like a package array",
    "PASS read-modify-write of a 2-D element",
    "PASS module arrays untouched",
    "PASS module packed array untouched",
    "PASS localparam and package arrays",
];

#[test]
fn class_member_select_chains_hide_outer_namesakes() {
    check_method_paths(
        include_str!("class_member_select_chain_namesake.sv"),
        "top",
        EXPECTED,
    );
}
