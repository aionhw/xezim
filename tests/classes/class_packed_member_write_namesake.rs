//! IEEE 1800-2023 §7.4.1, §8.4, §23.9: a write through a select chain on a
//! class property in a method stores into the property. With a same-named
//! module variable, the class-property chain declined any name a design
//! signal also had, and the bare-name write arms (an element bit, a part
//! select of an element, a packed element of three dimensions) wrote the
//! module variable instead. Also a read-modify-write, a nonblocking write, an
//! unpacked member array, a static packed member and a write through a
//! handle. Every case runs on the interpreter and on compiled methods.
//! Expected values are the reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED: &[&str] = &[
    "PASS bit, part select and 3-D element writes",
    "PASS 3-D packed member",
    "PASS read-modify-write",
    "PASS nonblocking bit write",
    "PASS unpacked member element and part select",
    "PASS static packed member",
    "PASS write through a handle",
    "PASS module variables untouched",
];

#[test]
fn packed_member_select_writes_hide_module_namesake() {
    check_method_paths(
        include_str!("class_packed_member_write_namesake.sv"),
        "top",
        EXPECTED,
    );
}
