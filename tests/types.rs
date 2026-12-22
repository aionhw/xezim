//! Integration-test group: types.
//!
//! Every `tests/*.rs` used to build its own ~66 MB binary that statically
//! links the whole simulator; 374 of them cost 24 GB and dominated
//! `cargo test` wall-clock (the tests themselves run in milliseconds).
//! The cases now live one directory down and are included here as
//! modules, so this group links ONCE. Tests, names and assertions are
//! unchanged — only the link unit is.

//!
//! The explicit module paths below are required: a crate root resolves a
//! plain `mod x;` beside itself, not into `tests/<group>/`. To add a test,
//! drop the file in this group's directory and add one entry here.

#[path = "types/constant_expression_contexts.rs"]
mod constant_expression_contexts;
#[path = "types/constant_real_math_1089.rs"]
mod constant_real_math_1089;
#[path = "types/deferred_type_contexts_721.rs"]
mod deferred_type_contexts_721;
#[path = "types/signed_packed_elem_select_contexts.rs"]
mod signed_packed_elem_select_contexts;
#[path = "types/struct_array_continuous_sensitivity_1090.rs"]
mod struct_array_continuous_sensitivity_1090;

#[path = "types/ansi_port_name_with_unpacked_dim.rs"]
mod ansi_port_name_with_unpacked_dim;
#[path = "types/array_element_declared_signedness.rs"]
mod array_element_declared_signedness;
#[path = "types/array_parameter.rs"]
mod array_parameter;
#[path = "types/array_query_multidim_packed.rs"]
mod array_query_multidim_packed;
#[path = "types/array_query_of_declared_variable.rs"]
mod array_query_of_declared_variable;
#[path = "types/array_query_packed_element_select.rs"]
mod array_query_packed_element_select;
#[path = "types/array_read_unknown_index_is_x.rs"]
mod array_read_unknown_index_is_x;
#[path = "types/ascending_indexed_part_select.rs"]
mod ascending_indexed_part_select;
#[path = "types/assoc_of_queue_enumeration.rs"]
mod assoc_of_queue_enumeration;
#[path = "types/bits_builtin_type_in_instance.rs"]
mod bits_builtin_type_in_instance;
#[path = "types/bits_of_signal_in_const_expr.rs"]
mod bits_of_signal_in_const_expr;
#[path = "types/bits_of_struct_port_member_selects.rs"]
mod bits_of_struct_port_member_selects;
#[path = "types/bits_of_type_operands.rs"]
mod bits_of_type_operands;
#[path = "types/bits_of_type_param_expr.rs"]
mod bits_of_type_param_expr;
#[path = "types/bits_package_scoped_type_width.rs"]
mod bits_package_scoped_type_width;
#[path = "types/block_local_unpacked_struct.rs"]
mod block_local_unpacked_struct;
#[path = "types/block_local_width_in_index_shift.rs"]
mod block_local_width_in_index_shift;
#[path = "types/block_local_size_query_scope.rs"]
mod block_local_size_query_scope;
#[path = "types/byte_local_narrow.rs"]
mod byte_local_narrow;
#[path = "types/call_result_member_element_select.rs"]
mod call_result_member_element_select;
#[path = "types/callback_typedef_static.rs"]
mod callback_typedef_static;
#[path = "types/callee_local_keeps_caller_type.rs"]
mod callee_local_keeps_caller_type;
#[path = "types/case_inside_tolerance.rs"]
mod case_inside_tolerance;
#[path = "types/tolerance_ranges.rs"]
mod tolerance_ranges;
#[path = "types/cast_class_member_enum_range.rs"]
mod cast_class_member_enum_range;
#[path = "types/cast_operand_context.rs"]
mod cast_operand_context;
#[path = "types/const_cast_signedness_2245.rs"]
mod const_cast_signedness_2245;
#[path = "types/cast_typeparam.rs"]
mod cast_typeparam;
#[path = "types/cast_valparam_typeparam_static.rs"]
mod cast_valparam_typeparam_static;
#[path = "types/cast_value_param_specs.rs"]
mod cast_value_param_specs;
#[path = "types/circular_typedef_diagnostics.rs"]
mod circular_typedef_diagnostics;
#[path = "types/class_interface_same_name.rs"]
mod class_interface_same_name;
#[path = "types/class_module_same_name.rs"]
mod class_module_same_name;
#[path = "types/conditional_real_x_select.rs"]
mod conditional_real_x_select;
#[path = "types/const_function_params.rs"]
mod const_function_params;
#[path = "types/const_fn_struct_config.rs"]
mod const_fn_struct_config;
#[path = "types/constructor_new_not_static.rs"]
mod constructor_new_not_static;
#[path = "types/constructor_new_property_type.rs"]
mod constructor_new_property_type;
#[path = "types/constructor_typedef_dispatch.rs"]
mod constructor_typedef_dispatch;
#[path = "types/continuous_aggregate_pattern_defaults.rs"]
mod continuous_aggregate_pattern_defaults;
#[path = "types/continuous_multidim_slice_patterns.rs"]
mod continuous_multidim_slice_patterns;
#[path = "types/continuous_nested_array_leaves.rs"]
mod continuous_nested_array_leaves;
#[path = "types/copy_constructor_decl_init.rs"]
mod copy_constructor_decl_init;
#[path = "types/copy_ctor_type_mismatch.rs"]
mod copy_ctor_type_mismatch;
#[path = "types/declared_signedness_wins.rs"]
mod declared_signedness_wins;
#[path = "types/default_assignment_pattern_packed.rs"]
mod default_assignment_pattern_packed;
#[path = "types/default_real_array_cells.rs"]
mod default_real_array_cells;
#[path = "types/default_real_collection_cells.rs"]
mod default_real_collection_cells;
#[path = "types/defparam_override.rs"]
mod defparam_override;
#[path = "types/diag_kind_limit_env.rs"]
mod diag_kind_limit_env;
#[path = "types/divide_operand_width.rs"]
mod divide_operand_width;
#[path = "types/division_operand_width.rs"]
mod division_operand_width;
#[path = "types/dollar_lvalue_and_assoc_width.rs"]
mod dollar_lvalue_and_assoc_width;
#[path = "types/duplicate_typedef.rs"]
mod duplicate_typedef;
#[path = "types/enum_base_and_packed_members.rs"]
mod enum_base_and_packed_members;
#[path = "types/package_enum_concat_param_width.rs"]
mod package_enum_concat_param_width;
#[path = "types/enum_cross_cast_assignment.rs"]
mod enum_cross_cast_assignment;
#[path = "types/dynamic_aggregate_bits.rs"]
mod dynamic_aggregate_bits;
#[path = "types/packed_enum_array_2d.rs"]
mod packed_enum_array_2d;
#[path = "types/packed_enum_array_element_type.rs"]
mod packed_enum_array_element_type;
#[path = "types/enum_member_per_instance.rs"]
mod enum_member_per_instance;
#[path = "types/enum_name_cross_method_local.rs"]
mod enum_name_cross_method_local;
#[path = "types/enum_name_formal_param.rs"]
mod enum_name_formal_param;
#[path = "types/enum_next_prev_count.rs"]
mod enum_next_prev_count;
#[path = "types/enum_reflection_in_submodules.rs"]
mod enum_reflection_in_submodules;
#[path = "types/enum_signedness_and_pkg_scope.rs"]
mod enum_signedness_and_pkg_scope;
#[path = "types/enum_typeparam_wrapper_from_name.rs"]
mod enum_typeparam_wrapper_from_name;
#[path = "types/enum_xz_and_package_shapes.rs"]
mod enum_xz_and_package_shapes;
#[path = "types/fill_literal_contexts.rs"]
mod fill_literal_contexts;
#[path = "types/formal_type_metadata_and_typedef_packed_array.rs"]
mod formal_type_metadata_and_typedef_packed_array;
#[path = "types/forward_referenced_parameter.rs"]
mod forward_referenced_parameter;
#[path = "types/forward_typedef_class_handle_width.rs"]
mod forward_typedef_class_handle_width;
#[path = "types/function_return_conversion.rs"]
mod function_return_conversion;
#[path = "types/function_return_width.rs"]
mod function_return_width;
#[path = "types/generate_scope_struct_metadata.rs"]
mod generate_scope_struct_metadata;
#[path = "types/generate_with_array_queries.rs"]
mod generate_with_array_queries;
#[path = "types/header_array_parameter_elements.rs"]
mod header_array_parameter_elements;
#[path = "types/header_parameter_declared_signedness.rs"]
mod header_parameter_declared_signedness;
#[path = "types/hierarchy_and_type_overrides.rs"]
mod hierarchy_and_type_overrides;
#[path = "types/implicit_net_in_submodule.rs"]
mod implicit_net_in_submodule;
#[path = "types/implicit_port_net_and_packed_typedef_array.rs"]
mod implicit_port_net_and_packed_typedef_array;
#[path = "types/inc_dec_result_signedness.rs"]
mod inc_dec_result_signedness;
#[path = "types/instance_queue_structs_and_loop_scope.rs"]
mod instance_queue_structs_and_loop_scope;
#[path = "types/ivtest_cast_cluster.rs"]
mod ivtest_cast_cluster;
#[path = "types/local_localparam_width.rs"]
mod local_localparam_width;
#[path = "types/local_packed_struct_alias.rs"]
mod local_packed_struct_alias;
#[path = "types/logical_shift_self_width.rs"]
mod logical_shift_self_width;
#[path = "types/lrm_audit_bitstream_casts.rs"]
mod lrm_audit_bitstream_casts;
#[path = "types/lrm_audit_procedural_locals.rs"]
mod lrm_audit_procedural_locals;
#[path = "types/lrm_audit_struct_member_defaults.rs"]
mod lrm_audit_struct_member_defaults;
#[path = "types/lrm_dynamic_cast.rs"]
mod lrm_dynamic_cast;
#[path = "types/lrm_real_cast_case_inside.rs"]
mod lrm_real_cast_case_inside;
#[path = "types/lrm_struct_union_dims.rs"]
mod lrm_struct_union_dims;
#[path = "types/module_type_param_behavioral.rs"]
mod module_type_param_behavioral;
#[path = "types/multi_dim_elem_read_and_param_dims.rs"]
mod multi_dim_elem_read_and_param_dims;
#[path = "types/nba_context_width.rs"]
mod nba_context_width;
#[path = "types/nested_packed_member_lvalue.rs"]
mod nested_packed_member_lvalue;
#[path = "types/nested_packed_struct_array_access.rs"]
mod nested_packed_struct_array_access;
#[path = "types/nested_packed_struct_pattern.rs"]
mod nested_packed_struct_pattern;
#[path = "types/nested_packed_typedefs.rs"]
mod nested_packed_typedefs;
#[path = "types/nonzero_based_vector_reads.rs"]
mod nonzero_based_vector_reads;
#[path = "types/nonzero_based_vector_writes.rs"]
mod nonzero_based_vector_writes;
#[path = "types/one_bit_operator_condition_width.rs"]
mod one_bit_operator_condition_width;
#[path = "types/package_base_constraint_inherited.rs"]
mod package_base_constraint_inherited;
#[path = "types/package_scope_resolution.rs"]
mod package_scope_resolution;
#[path = "types/package_struct_formal_layout_reuse.rs"]
mod package_struct_formal_layout_reuse;
#[path = "types/package_typedef_scoping.rs"]
mod package_typedef_scoping;
#[path = "types/packed_2d_element_in_size_cast.rs"]
mod packed_2d_element_in_size_cast;
#[path = "types/packed_2d_net_element_assign.rs"]
mod packed_2d_net_element_assign;
#[path = "types/packed_3d_chained_select.rs"]
mod packed_3d_chained_select;
#[path = "types/packed_array_typedef_element_width.rs"]
mod packed_array_typedef_element_width;
#[path = "types/packed_assignment_patterns.rs"]
mod packed_assignment_patterns;
#[path = "types/packed_pattern_context_type.rs"]
mod packed_pattern_context_type;
#[path = "types/packed_elem_shift_context_width.rs"]
mod packed_elem_shift_context_width;
#[path = "types/packed_element_range_select.rs"]
mod packed_element_range_select;
#[path = "types/packed_local_nested_select.rs"]
mod packed_local_nested_select;
#[path = "types/procedural_local_packed_elements.rs"]
mod procedural_local_packed_elements;
#[path = "types/packed_middle_dim_slice_width.rs"]
mod packed_middle_dim_slice_width;
#[path = "types/packed_multidim_unpacked_select.rs"]
mod packed_multidim_unpacked_select;
#[path = "types/packed_struct_array_elem_member_in_instance.rs"]
mod packed_struct_array_elem_member_in_instance;
#[path = "types/packed_decl_instance_param_swap.rs"]
mod packed_decl_instance_param_swap;
#[path = "types/packed_struct_array_elem_write.rs"]
mod packed_struct_array_elem_write;
#[path = "types/packed_struct_array_local.rs"]
mod packed_struct_array_local;
#[path = "types/packed_struct_array_param_pattern_in_instance.rs"]
mod packed_struct_array_param_pattern_in_instance;
#[path = "types/packed_struct_formal_member.rs"]
mod packed_struct_formal_member;
#[path = "types/packed_struct_formal_member_elements.rs"]
mod packed_struct_formal_member_elements;
#[path = "types/packed_struct_member_width.rs"]
mod packed_struct_member_width;
#[path = "types/param_cb_isolation.rs"]
mod param_cb_isolation;
#[path = "types/param_registry_typeid_identity.rs"]
mod param_registry_typeid_identity;
#[path = "types/type_param_typedef_static_call.rs"]
mod type_param_typedef_static_call;
#[path = "types/param_range_signedness.rs"]
mod param_range_signedness;
#[path = "types/param_signedness_and_generate_scope.rs"]
mod param_signedness_and_generate_scope;
#[path = "types/param_sized_array.rs"]
mod param_sized_array;
#[path = "types/param_struct_widths_and_nba_patterns.rs"]
mod param_struct_widths_and_nba_patterns;
#[path = "types/parameter_const_eval_corners.rs"]
mod parameter_const_eval_corners;
#[path = "types/pattern_array_type_keys_1290.rs"]
mod pattern_array_type_keys_1290;
#[path = "types/pattern_context_in_child_ports.rs"]
mod pattern_context_in_child_ports;
#[path = "types/pattern_params_and_call_member.rs"]
mod pattern_params_and_call_member;
#[path = "types/power_operator_signedness.rs"]
mod power_operator_signedness;
#[path = "types/preprocessor_include_fatal.rs"]
mod preprocessor_include_fatal;
#[path = "types/property_value_param_binding.rs"]
mod property_value_param_binding;
#[path = "types/range_select_param_arith.rs"]
mod range_select_param_arith;
#[path = "types/real_conversion_of_integral_operands.rs"]
mod real_conversion_of_integral_operands;
#[path = "types/real_literal_comb_eval.rs"]
mod real_literal_comb_eval;
#[path = "types/real_fill_literals.rs"]
mod real_fill_literals;
#[path = "types/real_valued_delay.rs"]
mod real_valued_delay;
#[path = "types/scoped_type_cast.rs"]
mod scoped_type_cast;
#[path = "types/shift_context_width.rs"]
mod shift_context_width;
#[path = "types/shift_width_and_scope_hint.rs"]
mod shift_width_and_scope_hint;
#[path = "types/compiled_member_operand_width.rs"]
mod compiled_member_operand_width;
#[path = "types/package_constant_operand.rs"]
mod package_constant_operand;
#[path = "types/shortreal_binary32.rs"]
mod shortreal_binary32;
#[path = "types/shortreal_parameters.rs"]
mod shortreal_parameters;
#[path = "types/signedness_and_power_context.rs"]
mod signedness_and_power_context;
#[path = "types/size_cast_context_and_fn_return_default.rs"]
mod size_cast_context_and_fn_return_default;
#[path = "types/size_cast_struct_param_field.rs"]
mod size_cast_struct_param_field;
#[path = "types/static_typedef_singleton.rs"]
mod static_typedef_singleton;
#[path = "types/stmt_local_scoped_decls.rs"]
mod stmt_local_scoped_decls;
#[path = "types/streaming_and_typedef_array_width.rs"]
mod streaming_and_typedef_array_width;
#[path = "types/stream_unpacked_struct_s2.rs"]
mod stream_unpacked_struct_s2;
#[path = "types/struct_copy_and_queue_ops.rs"]
mod struct_copy_and_queue_ops;
#[path = "types/struct_member_array_of_structs_copy.rs"]
mod struct_member_array_of_structs_copy;
#[path = "types/struct_member_typedef_element_dims.rs"]
mod struct_member_typedef_element_dims;
#[path = "types/typedef_unpacked_array_member.rs"] mod typedef_unpacked_array_member;
#[path = "types/struct_named_patterns.rs"]
mod struct_named_patterns;
#[path = "types/struct_return_variable_whole_struct.rs"]
mod struct_return_variable_whole_struct;
#[path = "types/struct_unpacked_array_member.rs"]
mod struct_unpacked_array_member;
#[path = "types/submodule_packed_struct_member_contassign.rs"]
mod submodule_packed_struct_member_contassign;
#[path = "types/cont_assign_packed_member_targets.rs"]
mod cont_assign_packed_member_targets;
#[path = "types/subroutine_local_struct_defaults.rs"]
mod subroutine_local_struct_defaults;
#[path = "types/subroutine_aggregate_defaults.rs"]
mod subroutine_aggregate_defaults;
#[path = "types/tagged_union_matches.rs"]
mod tagged_union_matches;
#[path = "types/tagged_union_pattern_literal.rs"]
mod tagged_union_pattern_literal;
#[path = "types/task_formal_param_width.rs"]
mod task_formal_param_width;
#[path = "types/task_input_context_width.rs"]
mod task_input_context_width;
#[path = "types/type_param_bound_to_specialization.rs"]
mod type_param_bound_to_specialization;
#[path = "types/type_param_static_property.rs"]
mod type_param_static_property;
#[path = "types/type_param_block_local_dims.rs"]
mod type_param_block_local_dims;
#[path = "types/type_param_struct_per_instance.rs"]
mod type_param_struct_per_instance;
#[path = "types/type_param_struct_nontop_typedef.rs"]
mod type_param_struct_nontop_typedef;
#[path = "types/typed_parameter_value_context.rs"]
mod typed_parameter_value_context;
#[path = "types/typedef_declaring_scope.rs"]
mod typedef_declaring_scope;
#[path = "types/typedef_same_named_hierarchy.rs"]
mod typedef_same_named_hierarchy;
#[path = "types/typedef_specialization_dispatch.rs"]
mod typedef_specialization_dispatch;
#[path = "types/typedef_two_state_and_untyped_param_sign.rs"]
mod typedef_two_state_and_untyped_param_sign;
#[path = "types/typename_real_expressions.rs"]
mod typename_real_expressions;
#[path = "types/typename_value_parameters.rs"]
mod typename_value_parameters;
#[path = "types/typeparam_default_resolution.rs"]
mod typeparam_default_resolution;
#[path = "types/typeparam_typeid_create.rs"]
mod typeparam_typeid_create;
#[path = "types/typeref_param_static_local.rs"]
mod typeref_param_static_local;
#[path = "types/unary_context_width.rs"]
mod unary_context_width;
#[path = "types/union_shared_storage.rs"]
mod union_shared_storage;
#[path = "types/unit_scope_user_type_var.rs"]
mod unit_scope_user_type_var;
#[path = "types/unpacked_array_ports_and_vif_arrays.rs"]
mod unpacked_array_ports_and_vif_arrays;
#[path = "types/unpacked_array_slices_867.rs"]
mod unpacked_array_slices_867;
#[path = "types/unpacked_indexed_slice_size_869.rs"]
mod unpacked_indexed_slice_size_869;
#[path = "types/unpacked_struct_array_continuous_copy.rs"]
mod unpacked_struct_array_continuous_copy;
#[path = "types/review_struct_array_whole_copies.rs"]
mod review_struct_array_whole_copies;
#[path = "types/unpacked_struct_array_members.rs"]
mod unpacked_struct_array_members;
#[path = "types/unpacked_struct_func_arg.rs"]
mod unpacked_struct_func_arg;
#[path = "types/unpacked_struct_multidim_members.rs"]
mod unpacked_struct_multidim_members;
#[path = "types/unpacked_struct_pattern_return.rs"]
mod unpacked_struct_pattern_return;
#[path = "types/unary_neg_real_zero.rs"]
mod unary_neg_real_zero;
#[path = "types/untyped_param_width.rs"]
mod untyped_param_width;
#[path = "types/valparam_spec_cycle.rs"]
mod valparam_spec_cycle;
#[path = "types/value_param_specialization.rs"]
mod value_param_specialization;
#[path = "types/vcd_param_as_wire.rs"]
mod vcd_param_as_wire;
#[path = "types/wide_arithmetic_past_128_bits.rs"]
mod wide_arithmetic_past_128_bits;
#[path = "types/wide_enum_values.rs"]
mod wide_enum_values;
#[path = "types/wide_reductions.rs"]
mod wide_reductions;
#[path = "types/wide_signed_arith_and_power.rs"]
mod wide_signed_arith_and_power;
#[path = "types/width_context_discipline.rs"]
mod width_context_discipline;
#[path = "types/wire_typedef_declarations.rs"]
mod wire_typedef_declarations;

#[path = "types/array_reduction_element_type.rs"]
mod array_reduction_element_type;

#[path = "types/lexical_string_literal_semantics.rs"]
mod lexical_string_literal_semantics;

#[path = "types/procedural_storage_semantics.rs"]
mod procedural_storage_semantics;

#[path = "types/expression_event_controls.rs"]
mod expression_event_controls;

#[path = "types/packed_multilevel_and_collision.rs"]
mod packed_multilevel_and_collision;

#[path = "types/star_vs_always_comb.rs"]
mod star_vs_always_comb;

#[path = "types/force_expression_tracks.rs"]
mod force_expression_tracks;

#[path = "types/procedural_loop_and_static_fn.rs"]
mod procedural_loop_and_static_fn;

#[path = "types/inside_defaults_and_foreach_dir.rs"]
mod inside_defaults_and_foreach_dir;

#[path = "types/param_const_eval_contexts.rs"]
mod param_const_eval_contexts;

#[path = "types/struct_port_pattern_ca.rs"]
mod struct_port_pattern_ca;

#[path = "types/packed2d_slice_ca_offset.rs"]
mod packed2d_slice_ca_offset;

#[path = "types/typedef_bits_of_signal_dims.rs"]
mod typedef_bits_of_signal_dims;

#[path = "types/nested_dynamic_members.rs"]
mod nested_dynamic_members;

#[path = "types/array_elem_out_of_range.rs"]
mod array_elem_out_of_range;
#[path = "types/assoc_enum_key_name.rs"]
mod assoc_enum_key_name;
#[path = "types/assoc_keys_and_handles.rs"]
mod assoc_keys_and_handles;
#[path = "types/bit_write_unknown_index_discarded.rs"]
mod bit_write_unknown_index_discarded;
#[path = "types/case_jump_dispatch.rs"]
mod case_jump_dispatch;
#[path = "types/case_mask_jump_dispatch.rs"]
mod case_mask_jump_dispatch;
#[path = "types/case_wildcard_signed_extension.rs"]
mod case_wildcard_signed_extension;
#[path = "types/class_handle_nonclass_assign_compile_err.rs"]
mod class_handle_nonclass_assign_compile_err;
#[path = "types/class_type_param_struct_prop.rs"]
mod class_type_param_struct_prop;
#[path = "types/data_decl_param_spec_type_arg.rs"]
mod data_decl_param_spec_type_arg;
#[path = "types/decode_helper_assign_compiles.rs"]
mod decode_helper_assign_compiles;
#[path = "types/enum_method_parenless.rs"]
mod enum_method_parenless;
#[path = "types/field_init_call_singletons.rs"]
mod field_init_call_singletons;
#[path = "types/formal_metadata_shadow_roundtrip.rs"]
mod formal_metadata_shadow_roundtrip;
#[path = "types/grouped_class_fields.rs"]
mod grouped_class_fields;
#[path = "types/inside_const_members.rs"]
mod inside_const_members;
#[path = "types/issue_233_parenless_calls.rs"]
mod issue_233_parenless_calls;
#[path = "types/multi_dim_unpacked_arrays.rs"]
mod multi_dim_unpacked_arrays;
#[path = "types/nettype_nested_struct_drivers.rs"]
mod nettype_nested_struct_drivers;
#[path = "types/nettype_struct_variable_driver.rs"]
mod nettype_struct_variable_driver;
#[path = "types/nettype_stateless_resolver.rs"]
mod nettype_stateless_resolver;
#[path = "types/nettype_undriven.rs"]
mod nettype_undriven;
#[path = "types/nettype_array_element_drivers.rs"]
mod nettype_array_element_drivers;
#[path = "types/package_data_members_in_subroutine.rs"]
mod package_data_members_in_subroutine;
#[path = "types/package_param_declared_signedness.rs"]
mod package_param_declared_signedness;
#[path = "types/packed_member_select_name_collision.rs"]
mod packed_member_select_name_collision;
#[path = "types/packed_member_self_determined_width.rs"]
mod packed_member_self_determined_width;
#[path = "types/packed_memory_read.rs"]
mod packed_memory_read;
#[path = "types/packed_path_dynamic_stores.rs"]
mod packed_path_dynamic_stores;
#[path = "types/packed_struct_pattern_compile.rs"]
mod packed_struct_pattern_compile;
#[path = "types/per_spec_static_singletons.rs"]
mod per_spec_static_singletons;
#[path = "types/queue_literal_function_return.rs"]
mod queue_literal_function_return;
#[path = "types/real_to_int_wraps.rs"]
mod real_to_int_wraps;
#[path = "types/real_to_int_wide.rs"]
mod real_to_int_wide;
#[path = "types/real_to_integral_local.rs"]
mod real_to_integral_local;
#[path = "types/real_to_integral_stores_889.rs"]
mod real_to_integral_stores_889;
#[path = "types/real_inside_equality.rs"]
mod real_inside_equality;
#[path = "types/rtoi_out_of_range.rs"]
mod rtoi_out_of_range;
#[path = "types/ref_formal_element_write.rs"]
mod ref_formal_element_write;
#[path = "types/ref_formal_local_select.rs"]
mod ref_formal_local_select;
#[path = "types/select_label_mapping.rs"]
mod select_label_mapping;
#[path = "types/self_named_typedef_alias.rs"]
mod self_named_typedef_alias;
#[path = "types/signed_unsigned_compare_extension.rs"]
mod signed_unsigned_compare_extension;
#[path = "types/struct_named_pattern_continuous_assign.rs"]
mod struct_named_pattern_continuous_assign;
#[path = "types/struct_real_member_roundtrip.rs"]
mod struct_real_member_roundtrip;
#[path = "types/system_function_result_width.rs"]
mod system_function_result_width;
#[path = "types/task_fsm_compile.rs"]
mod task_fsm_compile;
#[path = "types/tf_port_direction_inheritance.rs"]
mod tf_port_direction_inheritance;
#[path = "types/tf_port_typedef_packed_dims.rs"]
mod tf_port_typedef_packed_dims;
#[path = "types/two_state_instance_scalars.rs"]
mod two_state_instance_scalars;
#[path = "types/two_state_loop_blocks.rs"]
mod two_state_loop_blocks;
#[path = "types/type_id_create_applies_override.rs"]
mod type_id_create_applies_override;
#[path = "types/typedef_chain_local_namespace.rs"]
mod typedef_chain_local_namespace;
#[path = "types/typedef_real_alias.rs"]
mod typedef_real_alias;
#[path = "types/typedef_real_struct_members.rs"]
mod typedef_real_struct_members;
#[path = "types/unpacked_elem_compare_width.rs"]
mod unpacked_elem_compare_width;
#[path = "types/vector_type_arg_spec.rs"]
mod vector_type_arg_spec;
#[path = "types/zero_mask_call_elision.rs"]
mod zero_mask_call_elision;
#[path = "types/zero_width_select_confidence.rs"]
mod zero_width_select_confidence;
#[path = "types/array_query_packed_decl_type.rs"]
mod array_query_packed_decl_type;
#[path = "types/package_type_name_collision.rs"]
mod package_type_name_collision;
#[path = "types/package_value_name_collision.rs"]
mod package_value_name_collision;
#[path = "types/class_type_name_collision.rs"]
mod class_type_name_collision;
#[path = "types/wide_equality.rs"]
mod wide_equality;

#[path = "types/declaration_scope_p1.rs"]
mod declaration_scope_p1;

#[path = "types/compiled_typedef_362.rs"]
mod compiled_typedef_362;

#[path = "types/nested_packed_p2.rs"]
mod nested_packed_p2;

#[path = "types/static_lifetime_p2.rs"]
mod static_lifetime_p2;

#[path = "types/unsigned_negation_359.rs"]
mod next_twelve_unsigned_negation_359;

#[path = "types/two_state_casts_361.rs"]
mod next_twelve_two_state_casts_361;

#[path = "types/input_formals_376.rs"]
mod next_rest_input_formals_376;

#[path = "types/typedef_casts_377.rs"]
mod next_rest_typedef_casts_377;

#[path = "types/unsigned_shift_context_384.rs"]
mod unsigned_shift_context_384;

#[path = "types/unsigned_operand_context.rs"]
mod unsigned_operand_context;

#[path = "types/const_fn_call_in_generate_if.rs"]
mod const_fn_call_in_generate_if;

#[path = "types/fixed_assoc_key_types.rs"]
mod fixed_assoc_key_types;
#[path = "types/foreach_typedef_formal.rs"]
mod foreach_typedef_formal;

#[path = "types/body_type_parameters_498.rs"]
mod body_type_parameters_498;

#[path = "types/procedural_bitwise_sign_500.rs"]
mod procedural_bitwise_sign_500;

#[path = "types/arithmetic_shift_xz.rs"]
mod arithmetic_shift_xz;

#[path = "types/child_param_packed_elem_width.rs"]
mod child_param_packed_elem_width;
#[path = "types/packed_localparam_element_select.rs"]
mod packed_localparam_element_select;

#[path = "types/unsigned_context_501.rs"]
mod unsigned_context_501;

#[path = "types/review_qualified_enum_casts.rs"]
mod review_qualified_enum_casts;

#[path = "types/review_exponent_width.rs"]
mod review_exponent_width;

#[path = "types/review_local_query_widths.rs"]
mod review_local_query_widths;

#[path = "types/review_nested_struct_params.rs"]
mod review_nested_struct_params;

#[path = "types/struct_param_override.rs"]
mod struct_param_override;

#[path = "types/const_fn_type_cast_localparam.rs"]
mod const_fn_type_cast_localparam;
#[path = "types/const_fn_value_param_size_cast.rs"]
mod const_fn_value_param_size_cast;
#[path = "types/param_array_pattern_forms.rs"]
mod param_array_pattern_forms;
#[path = "types/tagged_union_whole_copy_keeps_tag.rs"]
mod tagged_union_whole_copy_keeps_tag;
#[path = "types/inlined_typedef_packed_array_dims.rs"]
mod inlined_typedef_packed_array_dims;
#[path = "types/struct_param_member_select_bounds.rs"]
mod struct_param_member_select_bounds;
#[path = "types/instance_local_typedef_struct_array.rs"]
mod instance_local_typedef_struct_array;
#[path = "types/instance_local_syscall_dims.rs"]
mod instance_local_syscall_dims;

#[path = "types/scoped_typed_assignment_pattern.rs"]
mod scoped_typed_assignment_pattern;

#[path = "types/param_array_struct_default.rs"]
mod param_array_struct_default;
#[path = "types/wide_array_elem_x_index.rs"]
mod wide_array_elem_x_index;
#[path = "types/packed_elem_const_index_out_of_range.rs"]
mod packed_elem_const_index_out_of_range;
#[path = "types/fn_return_width_struct_param_member.rs"]
mod fn_return_width_struct_param_member;
#[path = "types/const_typedef_cast.rs"]
mod const_typedef_cast;
#[path = "types/const_bits_of_cast.rs"]
mod const_bits_of_cast;
#[path = "types/literal_whitespace_580.rs"]
mod literal_whitespace_580;
#[path = "types/const_bits_compound.rs"]
mod const_bits_compound;
#[path = "types/package_struct_array_index_584.rs"]
mod package_struct_array_index_584;
#[path = "types/review_nested_pattern_default.rs"]
mod review_nested_pattern_default;
#[path = "types/package_net_602.rs"]
mod package_net_602;
#[path = "types/package_net_kinds_610.rs"]
mod package_net_kinds_610;
#[path = "types/unit_wildcard_import_order_620.rs"]
mod unit_wildcard_import_order_620;
#[path = "types/nonzero_formal_bitselect_650.rs"]
mod nonzero_formal_bitselect_650;

#[path = "types/unpacked_array_parameter_reference.rs"]
mod unpacked_array_parameter_reference;

#[path = "types/array_parameter_imported_dimension.rs"]
mod array_parameter_imported_dimension;

#[path = "types/packed_package_parameter_element.rs"]
mod packed_package_parameter_element;

#[path = "types/module_struct_localparam_first_instance.rs"]
mod module_struct_localparam_first_instance;

#[path = "types/enum_scope_677.rs"]
mod enum_scope_677;

#[path = "types/typedef_overlay_674.rs"]
mod typedef_overlay_674;

#[path = "types/unit_subroutine_usage_675.rs"]
mod unit_subroutine_usage_675;
#[path = "types/body_typedef_first_instance_680.rs"]
mod body_typedef_first_instance_680;

#[path = "types/return_expr_context_width.rs"]
mod return_expr_context_width;
#[path = "types/return_expr_unary_context_width.rs"]
mod return_expr_unary_context_width;
#[path = "types/type_param_header_defaults.rs"]
mod type_param_header_defaults;

#[path = "types/packed_member_array_patterns_771.rs"]
mod packed_member_array_patterns_771;

#[path = "types/type_param_array_queries.rs"]
mod type_param_array_queries;

#[path = "types/logical_operand_self_determined_810.rs"]
mod logical_operand_self_determined_810;
#[path = "types/unpacked_struct_procedural_copy.rs"]
mod unpacked_struct_procedural_copy;
#[path = "types/unpacked_struct_output_port_whole_write.rs"]
mod unpacked_struct_output_port_whole_write;

#[path = "types/function_result_member_defaults.rs"]
mod function_result_member_defaults;

#[path = "types/nettype_no_resolver_ports.rs"]
mod nettype_no_resolver_ports;
#[path = "types/review_nettype_partial_driver.rs"]
mod review_nettype_partial_driver;
#[path = "types/review_nettype_multi_top.rs"]
mod review_nettype_multi_top;


#[path = "types/function_local_ascending_packed.rs"]
mod function_local_ascending_packed;
#[path = "types/nonansi_typedef_packed_port_942.rs"]
mod nonansi_typedef_packed_port_942;
#[path = "types/two_state_local_in_fallback.rs"]
mod two_state_local_in_fallback;
#[path = "types/packed_struct_elem_store_width.rs"]
mod packed_struct_elem_store_width;
#[path = "types/unpacked_elem_packed_select_read.rs"]
mod unpacked_elem_packed_select_read;
#[path = "types/unpacked_elem_select_followups.rs"]
mod unpacked_elem_select_followups;
#[path = "types/struct_array_member_elem_select.rs"]
mod struct_array_member_elem_select;

#[path = "types/packed_select_geometry_1002.rs"]
mod packed_select_geometry_1002;
#[path = "types/array_member_pattern_replication.rs"]
mod array_member_pattern_replication;
#[path = "types/struct_pattern_replication.rs"]
mod struct_pattern_replication;
#[path = "types/struct_pattern_replication_constant_counts.rs"]
mod struct_pattern_replication_constant_counts;
#[path = "types/unpacked_slice_patterns_1045.rs"]
mod unpacked_slice_patterns_1045;

#[path = "types/package_nettype_import.rs"]
mod package_nettype_import;
#[path = "types/struct_pattern_keys_continuous_assign.rs"]
mod struct_pattern_keys_continuous_assign;
#[path = "types/ansi_port_inheritance_1078.rs"]
mod ansi_port_inheritance_1078;
#[path = "types/packed_struct_array_local_fill_1082.rs"]
mod packed_struct_array_local_fill_1082;
#[path = "types/packed_struct_array_member_reads_1088.rs"]
mod packed_struct_array_member_reads_1088;

#[path = "types/struct_negative_array_pattern.rs"]
mod struct_negative_array_pattern;
#[path = "types/negative_index_compiled_blocks.rs"]
mod negative_index_compiled_blocks;
#[path = "types/signed_index_local_write.rs"]
mod signed_index_local_write;
#[path = "types/signed_literal_pattern_index.rs"]
mod signed_literal_pattern_index;
#[path = "types/literal_pattern_key_sites.rs"]
mod literal_pattern_key_sites;
#[path = "types/literal_pattern_key_params_1164.rs"]
mod literal_pattern_key_params_1164;
#[path = "types/constant_expression_types_1143.rs"]
mod constant_expression_types_1143;
#[path = "types/unsigned_operand_kinds_1158.rs"]
mod unsigned_operand_kinds_1158;
#[path = "types/signed_packed_member_reads_1159.rs"]
mod signed_packed_member_reads_1159;
#[path = "types/signed_named_packed_elements_1107.rs"]
mod signed_named_packed_elements_1107;
#[path = "types/package_typedef_negative_bound_1148.rs"]
mod package_typedef_negative_bound_1148;
#[path = "types/review_struct_pattern_return.rs"]
mod review_struct_pattern_return;
#[path = "types/enum_receiver_types_1132.rs"]
mod enum_receiver_types_1132;
#[path = "types/signed_named_packed_props_ports_1107.rs"]
mod signed_named_packed_props_ports_1107;

#[path = "types/owned_aggregate_storage_1132_1147.rs"]
mod owned_aggregate_storage_1132_1147;

#[path = "types/net_typedef_metadata_1212.rs"]
mod net_typedef_metadata_1212;

#[path = "types/real_relational_unknown_bits.rs"]
mod real_relational_unknown_bits;

#[path = "types/struct_param_localparam_type.rs"]
mod struct_param_localparam_type;
#[path = "types/wide_packed_select_store.rs"]
mod wide_packed_select_store;
#[path = "types/nd_struct_array_members_1240.rs"]
mod nd_struct_array_members_1240;
#[path = "types/nettype_driver_delays_1204.rs"]
mod nettype_driver_delays_1204;
#[path = "types/inside_compiled_forms.rs"]
mod inside_compiled_forms;
#[path = "types/nettype_declaration_initializer_drivers.rs"]
mod nettype_declaration_initializer_drivers;
#[path = "types/unsized_decimal_width_1120.rs"]
mod unsized_decimal_width_1120;
#[path = "types/two_state_struct_member_array_init.rs"]
mod two_state_struct_member_array_init;
#[path = "types/negative_bound_packed_slice_write_1193.rs"]
mod negative_bound_packed_slice_write_1193;
#[path = "types/negative_bound_2d_wide_index_1912.rs"]
mod negative_bound_2d_wide_index_1912;
#[path = "types/review_pattern_type_keys_params.rs"]
mod review_pattern_type_keys_params;
#[path = "types/local_select_declared_range.rs"]
mod local_select_declared_range;
#[path = "types/nettype_alias_1302.rs"]
mod nettype_alias_1302;
#[path = "types/pattern_type_key_last_match_1290.rs"]
mod pattern_type_key_last_match_1290;
#[path = "types/pattern_type_key_real_realtime_1290.rs"]
mod pattern_type_key_real_realtime_1290;
#[path = "types/pattern_type_key_scoped_and_lexical_1290.rs"]
mod pattern_type_key_scoped_and_lexical_1290;
#[path = "types/struct_element_return_1310.rs"]
mod struct_element_return_1310;
#[path = "types/review_pattern_type_keys_imports.rs"]
mod review_pattern_type_keys_imports;
#[path = "types/real_to_integral_cast.rs"]
mod real_to_integral_cast;
#[path = "types/compiled_atom_cast_operand.rs"]
mod compiled_atom_cast_operand;
#[path = "types/real_into_integral_64.rs"]
mod real_into_integral_64;
#[path = "types/real_case_items.rs"]
mod real_case_items;
#[path = "types/real_items_integral_aggregates.rs"]
mod real_items_integral_aggregates;
#[path = "types/real_fill_literal_stores.rs"]
mod real_fill_literal_stores;
#[path = "types/local_struct_signed_members.rs"]
mod local_struct_signed_members;
#[path = "types/struct_array_member_defaults.rs"]
mod struct_array_member_defaults;
#[path = "types/union_real_member.rs"]
mod union_real_member;
#[path = "types/local_struct_member_arrays.rs"]
mod local_struct_member_arrays;
#[path = "types/struct_parameter_percent_p.rs"]
mod struct_parameter_percent_p;
#[path = "types/typename_typedef_packed_dims.rs"]
mod typename_typedef_packed_dims;
#[path = "types/imported_constant_dimension_type_collision.rs"]
mod imported_constant_dimension_type_collision;
#[path = "types/param_named_dimension_assign.rs"]
mod param_named_dimension_assign;
#[path = "types/packed_param_part_select_elements.rs"]
mod packed_param_part_select_elements;

#[path = "types/class_scope_type_param_member_typedef.rs"]
mod class_scope_type_param_member_typedef;
#[path = "types/review_packed_slice_partial_range.rs"]
mod review_packed_slice_partial_range;
#[path = "types/review_struct_param_cast_in_instance.rs"]
mod review_struct_param_cast_in_instance;
#[path = "types/shortreal_storage_1463.rs"]
mod shortreal_storage_1463;
#[path = "types/nested_member_typedef_sign.rs"]
mod nested_member_typedef_sign;
#[path = "types/negative_packed_element_read.rs"]
mod negative_packed_element_read;

#[path = "types/nested_two_state_packed_member.rs"]
mod nested_two_state_packed_member;

#[path = "types/packed_package_field_net_width.rs"]
mod packed_package_field_net_width;

#[path = "types/transitive_packed_typedef_width.rs"]
mod transitive_packed_typedef_width;

#[path = "types/unit_member_vs_unimported_package.rs"]
mod unit_member_vs_unimported_package;

#[path = "types/unit_parameter_over_hidden_enum.rs"]
mod unit_parameter_over_hidden_enum;
#[path = "types/packed_member_xz_index_1561.rs"]
mod packed_member_xz_index_1561;
#[path = "types/packed_struct_member_array_part_select_1564.rs"]
mod packed_struct_member_array_part_select_1564;
#[path = "types/unrolled_two_state_packed_member_store.rs"]
mod unrolled_two_state_packed_member_store;

#[path = "types/thomas_data_types_1638.rs"]
mod thomas_data_types_1638;

#[path = "types/packed_struct_input_actual_1645.rs"]
mod packed_struct_input_actual_1645;

#[path = "types/chapter6_nets_1638.rs"]
mod chapter6_nets_1638;

#[path = "types/typename_nested_pkg.rs"]
mod typename_nested_pkg;

#[path = "types/elaboration_scope_and_value_width.rs"]
mod elaboration_scope_and_value_width;

#[path = "types/ch07_struct_semantics.rs"]
mod ch07_struct_semantics;

#[path = "types/ch07_struct_perf_sra.rs"]
mod ch07_struct_perf_sra;

#[path = "types/ch07_union_semantics.rs"]
mod ch07_union_semantics;

#[path = "types/ch07_array_semantics.rs"]
mod ch07_array_semantics;

#[path = "types/ch07_array_legality.rs"]
mod ch07_array_legality;

#[path = "types/ch07_array_packed_mem.rs"]
mod ch07_array_packed_mem;

#[path = "types/ch07_assoc_semantics.rs"]
mod ch07_assoc_semantics;

#[path = "types/ch07_assoc_legality.rs"]
mod ch07_assoc_legality;

#[path = "types/ch07_queue_semantics.rs"]
mod ch07_queue_semantics;

#[path = "types/ch07_coll_containers_perf.rs"]
mod ch07_coll_containers_perf;

#[path = "types/ch07_array_query_semantics.rs"]
mod ch07_array_query_semantics;

#[path = "types/ch07_array_query_legality.rs"]
mod ch07_array_query_legality;

#[path = "types/ch07_packed_mem_2d.rs"]
mod ch07_packed_mem_2d;

// The design-path half of the shared helper is used by the classes target only.
#[allow(dead_code)]
#[path = "classes/reproducer_paths.rs"]
mod reproducer_paths;
#[path = "types/issue_1775_reproducers.rs"]
mod issue_1775_reproducers;

#[path = "types/ch07_array_manip_semantics.rs"]
mod ch07_array_manip_semantics;

#[path = "types/ch07_array_manip_legality.rs"]
mod ch07_array_manip_legality;

#[path = "types/ch07_bytecode_jit_coverage.rs"]
mod ch07_bytecode_jit_coverage;

#[path = "types/parameter_part_select_dimension.rs"]
mod parameter_part_select_dimension;

#[path = "types/uac_legality_1875.rs"]
mod uac_legality_1875;

#[path = "types/packed_assoc_trailing_part_select_clip.rs"]
mod packed_assoc_trailing_part_select_clip;

#[path = "types/packed_assoc_cousin_dispatch.rs"]
mod packed_assoc_cousin_dispatch;

#[path = "types/package_wildcard_struct_member_write.rs"]
mod package_wildcard_struct_member_write;

#[path = "types/block_local_param_dims.rs"]
mod block_local_param_dims;
#[path = "types/self_determined_ternary_mixed_signed_width.rs"]
mod self_determined_ternary_mixed_signed_width;
#[path = "types/narrow_signed_index_negative_lsb.rs"]
mod narrow_signed_index_negative_lsb;
#[path = "types/packed_struct_local_member_store.rs"]
mod packed_struct_local_member_store;

#[path = "types/nested_string_concat_param.rs"]
mod nested_string_concat_param;
#[path = "types/submodule_struct_array_member_writes.rs"]
mod submodule_struct_array_member_writes;
#[path = "types/loop_variable_from_x.rs"]
mod loop_variable_from_x;
#[path = "types/native_signed_stores.rs"]
mod native_signed_stores;

#[path = "types/sized_select_bounds.rs"]
mod sized_select_bounds;
#[path = "types/assign_ext_like_and_patterns.rs"]
mod assign_ext_like_and_patterns;
#[path = "types/ch6_perf_memory_arch.rs"]
mod ch6_perf_memory_arch;
#[path = "types/ch6_state_real_lifetime.rs"]
mod ch6_state_real_lifetime;
#[path = "types/ch6_typedef_params.rs"]
mod ch6_typedef_params;
#[path = "types/enum_ch6_semantics.rs"]
mod enum_ch6_semantics;
#[path = "types/member_select_width.rs"]
mod member_select_width;
#[path = "types/cast_operand_width.rs"]
mod cast_operand_width;
#[path = "types/inlined_name_widths.rs"]
mod inlined_name_widths;
