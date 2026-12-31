//! §11.5.1, §7.4.6: bits of a member of a packed struct formal by an index
//! that lies outside the member's range or is x: 0 from a 2-state member, x
//! from a 4-state one. The rows are worked out by hand; Verilator has no x and
//! folds an index into the range.

use super::hidden_parameter_names::rows;

/// k, then for the struct with members of both kinds: `i[k]`, `i[k +: 4]`,
/// `i[k -: 4]`, `h[k]`, `u[k]`, `arr[k]`, `h[9]`, `h[5:2]`, `h[kx]`, and `l[k]`
/// and `q[k]` of its 4-state members; then for the 2-state struct: `i[k]`, `i[k +: 4]`,
/// `h[5:2]`, `arr[k]`. Every bit in range is 1.
const ROWS: &str = "\
T 4 1 1111 1111 1 0 0000 0 1100 0 x xx | 1 1111 1100 0000\n\
T -1 0 1110 0000 0 0 0000 0 1100 0 x xx | 0 1110 1100 0000\n\
T 32 0 0000 0111 0 0 0000 0 1100 1 x xx | 0 0000 1100 0000\n\
T 30 1 0011 1111 0 0 0000 0 1100 0 x xx | 1 0011 1100 0000\n\
T 100 0 0000 0000 0 0 0000 0 1100 1 x xx | 0 0000 1100 0000\n\
T 1 1 1111 1100 0 1 1111 0 1100 1 1 11 | 1 1111 1100 1111\n\
T 0 1 1111 1000 0 1 1111 0 1100 0 1 11 | 1 1111 1100 1111\n\
T -2147483648 0 0000 0000 0 0 0000 0 1100 0 x xx | 0 0000 1100 0000";

#[test]
fn a_two_state_member_of_a_formal_reads_zero_out_of_range() {
    for jit in ["0", "1"] {
        assert_eq!(
            rows("formal_two_state_selects.sv", jit),
            ROWS,
            "XEZIM_JIT={jit}"
        );
    }
}
