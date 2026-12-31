//! §23.9: an argument, a local or a member of a method hides the module's
//! packed array of packed structs of its name. The width of an element and
//! the place of its members (§7.2.1, §7.4.1) must then come from the method's
//! own declaration. The design lists the forms with a wrong result, so none
//! may appear. Verilator 5.046 prints the same.

use super::check_output::check;

#[test]
fn names_of_methods_hide_packed_struct_arrays() {
    check(
        include_str!("packed_struct_array_names_in_methods.sv"),
        &["PACKED_STRUCT_ARRAY_NAMES_DONE"],
    );
}
