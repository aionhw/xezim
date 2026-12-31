//! §23.9: an argument, a local or a member of a method hides the module's
//! variable of its name. A compiled method took the packed ranges of the
//! hidden variable for its own: `a[1]` on its `logic [31:0] a` read a byte
//! where the module declares a `logic [3:0][7:0] a`. The design lists the
//! forms with a wrong result, so none may appear. Verilator 5.046 prints the
//! same.

use super::check_output::check;

#[test]
fn names_of_methods_hide_packed_arrays() {
    check(
        include_str!("packed_array_names_in_methods.sv"),
        &["PACKED_ARRAY_NAMES_DONE"],
    );
}
