//! Integration-test group: types.

#[path = "../fixtures/check_output.rs"]
mod check_output;

mod class_extends_module_type_param;
mod constant_expression_contexts;
mod instance_type_resolution;
mod constant_real_math_1089;
mod deferred_type_contexts_721;
mod signed_packed_elem_select_contexts;
mod struct_array_continuous_sensitivity_1090;

mod ansi_port_name_with_unpacked_dim;
mod array_element_declared_signedness;
mod array_parameter;
mod array_query_multidim_packed;
mod array_query_of_declared_variable;
mod array_query_packed_element_select;
mod array_read_unknown_index_is_x;
mod ascending_indexed_part_select;
mod reversed_part_select;
mod assoc_of_queue_enumeration;
mod bits_builtin_type_in_instance;
mod bits_of_signal_in_const_expr;
mod bits_of_struct_port_member_selects;
mod bits_of_type_operands;
mod bits_of_type_param_expr;
mod bits_package_scoped_type_width;
mod block_local_unpacked_struct;
mod block_local_width_in_index_shift;
mod block_local_size_query_scope;
mod byte_local_narrow;
mod call_result_member_element_select;
mod callback_typedef_static;
mod callee_local_keeps_caller_type;
mod case_inside_tolerance;
mod tolerance_ranges;
mod cast_class_member_enum_range;
mod cast_operand_context;
mod const_cast_signedness_2245;
mod cast_typeparam;
mod cast_valparam_typeparam_static;
mod cast_value_param_specs;
mod circular_typedef_diagnostics;
mod class_interface_same_name;
mod class_module_same_name;
mod conditional_real_x_select;
mod const_function_params;
mod const_fn_struct_config;
mod constructor_new_not_static;
mod constructor_new_property_type;
mod constructor_typedef_dispatch;
mod continuous_aggregate_pattern_defaults;
mod continuous_multidim_slice_patterns;
mod continuous_nested_array_leaves;
mod copy_constructor_decl_init;
mod copy_ctor_type_mismatch;
mod declared_signedness_wins;
mod default_assignment_pattern_packed;
mod default_real_array_cells;
mod default_real_collection_cells;
mod defparam_override;
mod diag_kind_limit_env;
mod divide_operand_width;
mod division_operand_width;
mod dollar_lvalue_and_assoc_width;
mod duplicate_typedef;
mod enum_base_and_packed_members;
mod package_enum_concat_param_width;
mod enum_cross_cast_assignment;
mod dynamic_aggregate_bits;
mod packed_enum_array_2d;
mod packed_enum_array_element_type;
mod enum_member_per_instance;
mod enum_name_cross_method_local;
mod enum_name_formal_param;
mod enum_next_prev_count;
mod enum_reflection_in_submodules;
mod enum_signedness_and_pkg_scope;
mod enum_typeparam_wrapper_from_name;
mod enum_xz_and_package_shapes;
mod fill_literal_contexts;
mod formal_type_metadata_and_typedef_packed_array;
mod forward_referenced_parameter;
mod forward_typedef_class_handle_width;
mod function_return_conversion;
mod function_return_width;
mod generate_scope_struct_metadata;
mod generate_with_array_queries;
mod header_array_parameter_elements;
mod header_parameter_declared_signedness;
mod hierarchy_and_type_overrides;
mod implicit_net_in_submodule;
mod implicit_port_net_and_packed_typedef_array;
mod inc_dec_result_signedness;
mod instance_queue_structs_and_loop_scope;
mod ivtest_cast_cluster;
mod local_localparam_width;
mod local_packed_struct_alias;
mod logical_shift_self_width;
mod bitstream_cast_dynamic_members;
mod bitstream_cast_dynamic_members_strict;
mod lrm_audit_bitstream_casts;
mod lrm_audit_procedural_locals;
mod lrm_audit_struct_member_defaults;
mod lrm_dynamic_cast;
mod lrm_real_cast_case_inside;
mod lrm_struct_union_dims;
mod module_type_param_behavioral;
mod multi_dim_elem_read_and_param_dims;
mod nba_context_width;
mod nested_packed_member_lvalue;
mod nested_packed_struct_array_access;
mod nested_packed_struct_pattern;
mod nested_packed_typedefs;
mod nonzero_based_vector_reads;
mod nonzero_based_vector_writes;
mod one_bit_operator_condition_width;
mod open_array_formal_whole_actual;
mod package_base_constraint_inherited;
mod package_scope_resolution;
mod package_struct_formal_layout_reuse;
mod package_typedef_scoping;
mod packed_2d_element_in_size_cast;
mod packed_2d_net_element_assign;
mod packed_3d_chained_select;
mod packed_array_typedef_element_width;
mod packed_assignment_patterns;
mod packed_pattern_context_type;
mod packed_elem_shift_context_width;
mod packed_element_range_select;
mod packed_local_nested_select;
mod procedural_local_packed_elements;
mod packed_middle_dim_slice_width;
mod packed_multidim_unpacked_select;
mod packed_struct_array_elem_member_in_instance;
mod packed_decl_instance_param_swap;
mod packed_struct_array_elem_write;
mod packed_struct_array_local;
mod packed_struct_array_param_pattern_in_instance;
mod packed_struct_formal_member;
mod packed_struct_formal_member_elements;
mod packed_struct_member_width;
mod param_cb_isolation;
mod param_registry_typeid_identity;
mod type_param_typedef_static_call;
mod param_range_signedness;
mod param_signedness_and_generate_scope;
mod param_sized_array;
mod param_struct_widths_and_nba_patterns;
mod parameter_const_eval_corners;
mod pattern_array_type_keys_1290;
mod pattern_context_in_child_ports;
mod pattern_params_and_call_member;
mod power_operator_signedness;
mod preprocessor_include_fatal;
mod property_value_param_binding;
mod range_select_param_arith;
mod real_conversion_of_integral_operands;
mod real_literal_comb_eval;
mod real_fill_literals;
mod real_valued_delay;
mod scoped_type_cast;
mod shift_context_width;
mod shift_width_and_scope_hint;
mod compiled_member_operand_width;
mod package_constant_operand;
mod package_constant_own_type;
mod shortreal_binary32;
mod shortreal_parameters;
mod signedness_and_power_context;
mod size_cast_context_and_fn_return_default;
mod size_cast_struct_param_field;
mod static_typedef_singleton;
mod stmt_local_scoped_decls;
mod streaming_and_typedef_array_width;
mod stream_unpacked_struct_s2;
mod stream_untagged_union_first_member;
mod struct_copy_and_queue_ops;
mod struct_member_array_of_structs_copy;
mod struct_member_typedef_element_dims;
mod typedef_unpacked_array_member;
mod struct_named_patterns;
mod struct_return_variable_whole_struct;
mod struct_unpacked_array_member;
mod submodule_packed_struct_member_contassign;
mod cont_assign_packed_member_targets;
mod subroutine_local_struct_defaults;
mod subroutine_aggregate_defaults;
mod tagged_union_matches;
mod tagged_union_pattern_literal;
mod task_formal_param_width;
mod task_input_context_width;
mod type_param_bound_to_specialization;
mod type_param_static_property;
mod type_param_block_local_dims;
mod type_param_struct_per_instance;
mod type_param_struct_nontop_typedef;
mod typed_parameter_value_context;
mod typedef_declaring_scope;
mod typedef_same_named_hierarchy;
mod typedef_specialization_dispatch;
mod typedef_two_state_and_untyped_param_sign;
mod typename_real_expressions;
mod typename_array_direction;
mod typename_class_operands;
mod typename_value_parameters;
mod typeparam_default_resolution;
mod typeparam_typeid_create;
mod typeref_param_static_local;
mod unary_context_width;
mod union_shared_storage;
mod unit_scope_user_type_var;
mod unpacked_array_ports_and_vif_arrays;
mod unpacked_array_slices_867;
mod unpacked_indexed_slice_size_869;
mod unpacked_struct_array_continuous_copy;
mod review_struct_array_whole_copies;
mod unpacked_struct_array_members;
mod unpacked_struct_func_arg;
mod unpacked_struct_multidim_members;
mod unpacked_struct_pattern_return;
mod unary_neg_real_zero;
mod untyped_param_width;
mod valparam_spec_cycle;
mod value_param_specialization;
mod vcd_param_as_wire;
mod wide_arithmetic_past_128_bits;
mod wide_enum_values;
mod wide_reductions;
mod wide_signed_arith_and_power;
mod width_context_discipline;
mod wire_typedef_declarations;

mod array_reduction_element_type;

mod lexical_string_literal_semantics;

mod procedural_storage_semantics;

mod expression_event_controls;

mod packed_multilevel_and_collision;

mod star_vs_always_comb;

mod force_expression_tracks;

mod procedural_loop_and_static_fn;

mod inside_defaults_and_foreach_dir;

mod param_const_eval_contexts;

mod struct_port_pattern_ca;

mod packed2d_slice_ca_offset;

mod typedef_bits_of_signal_dims;

mod nested_dynamic_members;

mod array_elem_out_of_range;
mod assoc_enum_key_name;
mod assoc_keys_and_handles;
mod bit_write_unknown_index_discarded;
mod case_jump_dispatch;
mod case_mask_jump_dispatch;
mod case_wildcard_signed_extension;
mod class_handle_nonclass_assign_compile_err;
mod class_type_param_struct_prop;
mod data_decl_param_spec_type_arg;
mod decode_helper_assign_compiles;
mod enum_method_parenless;
mod field_init_call_singletons;
mod formal_metadata_shadow_roundtrip;
mod grouped_class_fields;
mod inside_const_members;
mod issue_233_parenless_calls;
mod multi_dim_unpacked_arrays;
mod nettype_nested_struct_drivers;
mod nettype_struct_variable_driver;
mod nettype_stateless_resolver;
mod nettype_undriven;
mod nettype_array_element_drivers;
mod package_data_members_in_subroutine;
mod package_param_declared_signedness;
mod packed_member_select_name_collision;
mod packed_member_self_determined_width;
mod packed_memory_read;
mod packed_path_dynamic_stores;
mod packed_struct_pattern_compile;
mod per_spec_static_singletons;
mod queue_literal_function_return;
mod real_to_int_wraps;
mod real_to_int_wide;
mod real_to_integral_local;
mod real_to_integral_stores_889;
mod real_inside_equality;
mod rtoi_out_of_range;
mod ref_formal_element_write;
mod ref_formal_local_select;
mod select_label_mapping;
mod self_named_typedef_alias;
mod signed_unsigned_compare_extension;
mod mixed_struct_member_signedness;
mod struct_named_pattern_continuous_assign;
mod struct_real_member_roundtrip;
mod system_function_result_width;
mod task_fsm_compile;
mod tf_port_direction_inheritance;
mod tf_port_typedef_packed_dims;
mod two_state_instance_scalars;
mod two_state_loop_blocks;
mod type_id_create_applies_override;
mod typedef_chain_local_namespace;
mod typedef_real_alias;
mod typedef_real_struct_members;
mod unpacked_elem_compare_width;
mod vector_type_arg_spec;
mod zero_mask_call_elision;
mod zero_width_select_confidence;
mod array_query_packed_decl_type;
mod package_type_name_collision;
mod package_value_name_collision;
mod class_type_name_collision;
mod wide_equality;

mod declaration_scope_p1;

mod compiled_typedef_362;

mod nested_packed_p2;

mod static_lifetime_p2;

#[path = "unsigned_negation_359.rs"]
mod next_twelve_unsigned_negation_359;

#[path = "two_state_casts_361.rs"]
mod next_twelve_two_state_casts_361;

#[path = "input_formals_376.rs"]
mod next_rest_input_formals_376;

#[path = "typedef_casts_377.rs"]
mod next_rest_typedef_casts_377;

mod unsigned_shift_context_384;

mod unsigned_operand_context;

mod const_fn_call_in_generate_if;

mod fixed_assoc_key_types;
mod foreach_typedef_formal;

mod body_type_parameters_498;

mod procedural_bitwise_sign_500;

mod arithmetic_shift_xz;

mod child_param_packed_elem_width;
mod packed_localparam_element_select;

mod unsigned_context_501;

mod review_qualified_enum_casts;

mod review_exponent_width;

mod review_local_query_widths;

mod review_nested_struct_params;

mod struct_param_override;

mod const_fn_type_cast_localparam;
mod const_fn_value_param_size_cast;
mod param_array_pattern_forms;
mod tagged_union_whole_copy_keeps_tag;
mod inlined_typedef_packed_array_dims;
mod struct_param_member_select_bounds;
mod instance_local_typedef_struct_array;
mod instance_local_syscall_dims;

mod scoped_typed_assignment_pattern;

mod param_array_struct_default;
mod wide_array_elem_x_index;
mod packed_elem_const_index_out_of_range;
mod fn_return_width_struct_param_member;
mod const_typedef_cast;
mod const_bits_of_cast;
mod literal_whitespace_580;
mod const_bits_compound;
mod package_struct_array_index_584;
mod review_nested_pattern_default;
mod package_net_602;
mod package_net_kinds_610;
mod unit_wildcard_import_order_620;
mod nonzero_formal_bitselect_650;

mod unpacked_array_parameter_reference;

mod array_parameter_imported_dimension;

mod packed_package_parameter_element;

mod module_struct_localparam_first_instance;

mod enum_scope_677;

mod typedef_overlay_674;

mod unit_subroutine_usage_675;
mod body_typedef_first_instance_680;

mod return_expr_context_width;
mod return_expr_unary_context_width;
mod type_param_header_defaults;

mod packed_member_array_patterns_771;

mod type_param_array_queries;

mod logical_operand_self_determined_810;
mod unpacked_struct_procedural_copy;
mod unpacked_struct_output_port_whole_write;

mod function_result_member_defaults;

mod nettype_no_resolver_ports;
mod review_nettype_partial_driver;
mod review_nettype_multi_top;


mod function_local_ascending_packed;
mod nonansi_typedef_packed_port_942;
mod two_state_local_in_fallback;
mod packed_struct_elem_store_width;
mod unpacked_elem_packed_select_read;
mod unpacked_elem_select_followups;
mod struct_array_member_elem_select;

mod packed_select_geometry_1002;
mod array_member_pattern_replication;
mod struct_pattern_replication;
mod struct_pattern_replication_constant_counts;
mod unpacked_slice_patterns_1045;

mod package_nettype_import;
mod struct_pattern_keys_continuous_assign;
mod ansi_port_inheritance_1078;
mod packed_struct_array_local_fill_1082;
mod packed_struct_array_member_reads_1088;

mod struct_negative_array_pattern;
mod negative_index_compiled_blocks;
mod signed_index_local_write;
mod signed_literal_pattern_index;
mod literal_pattern_key_sites;
mod literal_pattern_key_params_1164;
mod constant_expression_types_1143;
mod unsigned_operand_kinds_1158;
mod signed_packed_member_reads_1159;
mod signed_named_packed_elements_1107;
mod package_typedef_negative_bound_1148;
mod review_struct_pattern_return;
mod enum_receiver_types_1132;
mod signed_named_packed_props_ports_1107;

mod owned_aggregate_storage_1132_1147;

mod net_typedef_metadata_1212;

mod real_relational_unknown_bits;

mod struct_param_localparam_type;
mod wide_local_slice_store;
mod wide_packed_select_store;
mod nd_struct_array_members_1240;
mod streams_of_struct_containers;
mod nettype_driver_delays_1204;
mod inside_compiled_forms;
mod nettype_declaration_initializer_drivers;
mod unsized_decimal_width_1120;
mod two_state_struct_member_array_init;
mod negative_bound_packed_slice_write_1193;
mod negative_bound_2d_wide_index_1912;
mod review_pattern_type_keys_params;
mod local_select_declared_range;
mod nettype_alias_1302;
mod pattern_type_key_last_match_1290;
mod pattern_type_key_real_realtime_1290;
mod pattern_type_key_scoped_and_lexical_1290;
mod struct_element_return_1310;
mod review_pattern_type_keys_imports;
mod real_to_integral_cast;
mod compiled_atom_cast_operand;
mod real_into_integral_64;
mod real_case_items;
mod real_items_integral_aggregates;
mod real_fill_literal_stores;
mod local_struct_signed_members;
mod struct_array_member_defaults;
mod union_real_member;
mod local_struct_member_arrays;
mod struct_parameter_percent_p;
mod typename_typedef_packed_dims;
mod imported_constant_dimension_type_collision;
mod param_named_dimension_assign;
mod packed_param_part_select_elements;

mod class_scope_type_param_member_typedef;
mod review_packed_slice_partial_range;
mod review_struct_param_cast_in_instance;
mod shortreal_storage_1463;
mod nested_member_typedef_sign;
mod negative_packed_element_read;

mod nested_two_state_packed_member;

mod packed_package_field_net_width;

mod transitive_packed_typedef_width;

mod unit_member_vs_unimported_package;

mod unit_parameter_over_hidden_enum;
mod packed_member_xz_index_1561;
mod packed_struct_member_array_part_select_1564;
mod unrolled_two_state_packed_member_store;

mod thomas_data_types_1638;

mod packed_struct_input_actual_1645;

mod chapter6_nets_1638;

mod typename_nested_pkg;

mod elaboration_scope_and_value_width;
mod constant_methods_and_arrays;

mod ch07_struct_semantics;

mod ch07_struct_perf_sra;

mod ch07_union_semantics;

mod ch07_array_semantics;

mod ch07_array_legality;

mod ch07_array_packed_mem;

mod ch07_assoc_semantics;

mod ch07_assoc_legality;

mod ch07_queue_semantics;

mod ch07_coll_containers_perf;

mod ch07_array_query_semantics;

mod ch07_array_query_legality;

mod ch07_packed_mem_2d;

// The design-path half of the shared helper is used by the classes target only.
#[allow(dead_code)]
#[path = "../classes/reproducer_paths.rs"]
mod reproducer_paths;
mod issue_1775_reproducers;

mod ch07_array_manip_semantics;

mod ch07_array_manip_legality;

mod ch07_bytecode_jit_coverage;

mod parameter_part_select_dimension;

mod uac_legality_1875;

mod packed_assoc_trailing_part_select_clip;

mod packed_assoc_cousin_dispatch;

mod package_wildcard_struct_member_write;

mod block_local_param_dims;
mod self_determined_ternary_mixed_signed_width;
mod narrow_signed_index_negative_lsb;
mod packed_struct_local_member_store;
mod two_state_static_locals;

mod nested_string_concat_param;
mod submodule_struct_array_member_writes;
mod loop_variable_from_x;
mod native_signed_stores;

mod sized_select_bounds;
mod assign_ext_like_and_patterns;
mod ch6_perf_memory_arch;
mod ch6_state_real_lifetime;
mod ch6_typedef_params;
mod enum_ch6_semantics;
mod member_select_width;
mod cast_operand_width;
mod inlined_name_widths;
mod packed_field_select_range;
mod member_chain_width;
mod frame_names_hide_signals;
mod subroutine_member_store_width;
mod typedef_struct_array_patterns;
mod type_operator_equality;

mod declaration_and_selects;
mod type_literal_casts;
mod packed_array_names_in_methods;
mod packed_struct_array_names_in_methods;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
mod struct_net_member_default;
mod unpacked_struct_packed_member_nba;
mod signed_context_shift_width;
mod packed_struct_array_member_queries;
mod shadowed_local_array_queries;
