//! IEEE 1800-2023 §7.4.1, §8.4, §23.9: a select chain on a packed class
//! property in a method reads the property. With a same-named module
//! variable, the nested packed select took that variable's packed dimensions
//! and value, so `PK[1][0]` of an inherited `logic [1:0][7:0] PK` read the
//! module's bit and `P3[2][1][3]` the module's. Every case runs on the
//! interpreter and on compiled methods. Expected values are the reference
//! simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS bits of an inherited packed member",
    "PASS part select of an element",
    "PASS element",
    "PASS three packed dimensions",
    "PASS static packed member",
    "PASS module variables untouched",
];

#[test]
fn packed_member_select_chain_hides_module_namesake() {
    check_method_paths(
        include_str!("class_packed_member_select_namesake.sv"),
        "top",
        EXPECTED,
    );
}
