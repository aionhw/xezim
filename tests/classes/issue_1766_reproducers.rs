//! IEEE 1800-2023 §6.16, §11.4.12.2, §21.2.1.7, §8.25: code blocks 1 to 4 of
//! #1766, a `string` member of an unpacked struct held in a class property.
//! Beyond the round's own test they check the member of an element of a
//! struct-array or struct-queue property, read in loops of a method; string
//! methods (`len`, `toupper`, `substr`, `compare`, `icompare`, `atoi`), text
//! comparisons with literals and members, `inside`, a ternary and an
//! associative-array key; the member passed by value and by `const ref`,
//! returned, appended to itself and copied from another member; `$fdisplay`
//! and `$fwrite` of it; `%s` of `int` and `logic [31:0]` members beside it;
//! and the property in value-parameter classes, a class derived from a
//! specialization and a typedef of one. Every block runs on every method
//! path, so the compiled methods are checked too. Expected values are the
//! reference simulator's.
use super::reproducer_paths::check_method_paths;

const EXPECTED_1: &[&str] = &[
    "PASS m_var",
    "PASS m_var_copy",
    "PASS m_fixed_array_elem",
    "PASS m_fixed_array_var_idx",
    "PASS m_dyn_array_elem",
    "PASS m_queue_elem",
    "PASS m_assoc_elem",
    "PASS m_assoc_string_key_elem",
    "PASS m_nested_struct",
    "PASS m_two_string_members_name",
    "PASS m_two_string_members_val",
    "PASS m_string_member_not_first",
    "PASS m_assignment_pattern",
    "PASS m_from_string_var",
    "PASS m_from_concat",
    "PASS m_empty",
    "PASS m_never_written",
    "PASS m_trailing_blanks_kept",
    "PASS m_leading_blanks_kept",
    "PASS m_20_chars",
    "PASS m_1_char",
    "PASS m_package_var",
    "PASS m_package_type",
    "PASS fn_local",
    "PASS fn_formal",
    "PASS task_local",
    "PASS m_function_return",
    "PASS m_block_local",
    "PASS c_prop_from_outside",
    "PASS c_prop_in_method",
    "PASS c_this_prop_in_method",
    "PASS c_prop_in_method",
    "PASS c_this_prop_in_method",
    "PASS c_prop_in_method",
    "PASS c_this_prop_in_method",
    "PASS c_array_prop_in_method",
    "PASS c_array_prop_in_method",
    "PASS c_array_prop_in_method",
    "PASS c_method_local",
    "PASS c_method_local",
    "PASS c_method_local",
    "PASS c_static_prop",
    "PASS c_static_prop",
    "PASS c_static_prop",
    "PASS c_queue_prop",
    "PASS c_queue_prop",
    "PASS c_queue_prop",
    "PASS c_static_prop_via_class",
    "PASS c_derived_sees_base_prop",
    "PASS c_derived_sees_base_prop",
    "PASS c_derived_sees_base_prop",
    "PASS c_param_type_prop",
    "PASS sformat_task",
    "PASS swrite_bare_args",
    "PASS concat_member",
    "PASS control_string_copied_out",
];

const EXPECTED_2: &[&str] = &[
    "PASS concat_len",
    "PASS concat_val",
    "PASS eq_literal",
    "PASS ne_literal",
    "PASS lt_member",
    "PASS lt_shorter_longer",
    "PASS lt_member_vs_literal",
    "PASS len_method",
    "PASS upper_method",
    "PASS substr_method",
    "PASS assign_to_string",
    "PASS sformatf_concat",
    "PASS replicate_free_concat2",
    "PASS two_members_concat_len",
    "PASS index_char",
    "PASS compare_member_member",
    "PASS concat_len",
    "PASS concat_val",
    "PASS eq_literal",
    "PASS ne_literal",
    "PASS lt_member",
    "PASS lt_shorter_longer",
    "PASS lt_member_vs_literal",
    "PASS len_method",
    "PASS upper_method",
    "PASS substr_method",
    "PASS assign_to_string",
    "PASS sformatf_concat",
    "PASS replicate_free_concat2",
    "PASS two_members_concat_len",
    "PASS index_char",
    "PASS compare_member_member",
    "PASS o_concat_len",
    "PASS o_eq_literal",
    "PASS o_lt_member",
    "PASS o_lt_shorter_longer",
    "PASS o_len_method",
    "PASS o_compare_member_member",
    "PASS o_assign_to_string",
];

const EXPECTED_3: &[&str] = &[
    "PASS m_get_returns_text",
    "PASS m_pass_by_value",
    "PASS m_pass_const_ref",
    "PASS m_assign_out",
    "PASS m_assoc_key",
    "PASS m_ternary",
    "PASS m_inside",
    "PASS m_compare_method",
    "PASS m_substr",
    "PASS m_tolower",
    "PASS m_atoi",
    "PASS m_own_prop_still_string",
    "PASS m_leaf_name_collision",
    "PASS m_int_member_is_number",
    "PASS m_int_member_pct_s",
    "PASS m_logic_member_pct_s",
    "PASS m_int_compare",
    "PASS m_append_to_self",
    "PASS m_copy_member",
    "PASS m_two_members_lt",
    "PASS m_array_elem",
    "PASS m_static_via_inst",
    "PASS m_fdisplay",
    "PASS m_fwrite",
    "PASS o_through_handle",
    "PASS o_child_struct",
    "PASS o_child_string_prop",
    "PASS o_get",
    "PASS o_int_member_pct_s",
];

const EXPECTED_4: &[&str] = &[
    "PASS pw_bare",
    "PASS pw_this",
    "PASS pw_through_handle",
    "PASS pw_through_typedef_handle",
    "PASS pw_default_spec_handle",
    "PASS pw_derived_bare",
    "PASS pw_derived_handle",
    "PASS pt_bare",
    "PASS pt_this",
    "PASS pt_through_handle",
];

/// Module, subroutine and class shapes printed with `%s` and `%0s`.
#[test]
fn issue_1766_string_member_shapes() {
    check_method_paths(
        include_str!("issue_1766_reproducers_1.sv"),
        "top",
        EXPECTED_1,
    );
}

/// Operators and string methods on the member, in a method and from outside.
#[test]
fn issue_1766_string_member_operators() {
    check_method_paths(
        include_str!("issue_1766_reproducers_2.sv"),
        "top",
        EXPECTED_2,
    );
}

/// Formals, returns, keys, string methods, file output and sibling members.
#[test]
fn issue_1766_string_member_neighbours() {
    check_method_paths(
        include_str!("issue_1766_reproducers_3.sv"),
        "top",
        EXPECTED_3,
    );
}

/// The property in parameterized classes.
#[test]
fn issue_1766_string_member_parameterized_classes() {
    check_method_paths(
        include_str!("issue_1766_reproducers_4.sv"),
        "top",
        EXPECTED_4,
    );
}
