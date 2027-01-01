//! §6.3.1, §6.11.2: a variable of a 2-state type has no x or z. A static
//! local of a task or function declared with an initializer has one cell for
//! all calls, outside the call's frame, and a write to it kept x and z:
//! `static bit [31:0] r = 0; r = x;` read back as x, and `r === 0` failed.
//! So did a member of a 2-state packed struct, also in an `initial` block.
//! Icarus Verilog 13 agrees where it takes the form, but for the compound
//! assignment, where it adds the unknown bits as 0: the sum is x (§11.4.3),
//! which is stored as 0.

use super::check_output::check;

#[test]
fn two_state_static_locals_hold_no_unknown_bits() {
    check(include_str!("two_state_static_locals.sv"), &["wrong: 0"]);
}
