//! Integration-test group: collections.

mod bounded_class_queues;
mod vcd_queue_pop_front_fast_path;
mod struct_copy_selector;

mod array_element_collection;
mod array_element_selects;
mod array_locator_and_reduction;
mod array_locator_index;
mod array_locator_named_iterator;
mod array_of_collections;
mod array_of_queues;
mod assoc_array_reductions;
mod assoc_compliance;
mod assoc_compound_2911;
mod assoc_method_dispatch;
mod assoc_missing_key_default;
mod assoc_noparen_size;
mod assoc_whole_copy_targets;
mod collection_write_open_gaps;
mod concurrent_local_dyn_arrays;
mod constant_array_index_dependency;
mod cont_assign_2d_array_index0;
mod dyn_array_loop_write_notifies;
mod dyn_array_of_mailboxes;
mod fixed_array_member_initializer;
mod fixed_array_member_pattern_forms;
mod fixed_array_row_copy_order;
mod foreach_assoc_key_types;
mod foreach_blocking_resume;
mod foreach_negative_dims;
mod locator_item_index;
mod lrm_clause7_arrays;
mod mailbox_try_get_type;
mod mailbox_array_new;
mod mailbox_bounded;
mod mailbox_handle_named_like_struct;
mod member_off_handle_collection_elem;
mod member_read_effect_select;
mod binary_operand_effect_select;
#[path = "../classes/compiled_method_test_env.rs"]
mod compiled_method_test_env;
mod bits_dynamic_operand;
mod compiled_ret_coll_by_name;
mod compiled_typedef_local_queue;
mod call_ret_store_into_local_coll;
mod local_coll_init_fast_fn_eligible;
mod multidim_assoc_array;
mod nested_assoc_entries;
mod nested_assoc_under_outer_dim;
mod nested_assoc_row_copy;
mod noparen_array_methods;
mod pp_queue_slice;
mod packed_pattern_compare;
mod property_queue_and_context;
mod queue_eq_unknown_elems;
mod queue_local_shadow_restore;
mod queue_member_init;
mod queue_ops_and_dist;
mod queue_read_past_size;
mod queue_store_element_type;
mod sibling_static_collection_collision;
mod sort_with_clause;
mod stream_justify_assoc_default_partsel;
mod string_foreach_content;
mod struct_collections_across_calls;
mod void_cast_queue_ops;
mod whole_array_continuous_assign;
mod with_clause_class_receivers;

mod queue_dyn_write_semantics;
mod nested_collection_patterns;

mod assoc_of_struct;
mod builtin_class_construction_forms;
mod callee_local_shadow_assoc_output;
mod array_actual_hier_pkg_writeback;
mod callee_local_shadow_int_assoc;
mod output_array_formal_starts_default;
mod class_member_semaphore_keys;
mod count_methods_return_signed_int;
mod foreach_live_size_bounds;
mod foreach_packed_multidim;
mod lrm_audit_argument_passing;
mod mailbox_unpacked_struct;
mod mailbox_string_message;
mod queue_concat_index_prefilled_prefix;
mod std_randomize_multidim;
mod queue_struct_pop;
mod queue_of_fixed_rows_pop;
mod deferred_retsnap_slow_path;
mod assoc_locator_methods;
mod struct_dynamic_members;
mod typedef_and_fixed_collections;
mod block_local_shadow_module;
mod pattern_equality;
mod slice_equality;
mod array_members_of_local_structures;
mod compiled_string_queue_element_compare;
mod package_refs_in_subroutines;
mod nested_assoc_foreach;
mod assoc_formal_struct_elems;
mod function_collection_return;
mod struct_dynamic_members_instances;
mod typedef_alias_dims;
mod declarator_typedef_dims;
mod package_var_collisions;
mod foreach_typedef_neighbours_312;

mod member_stream_340;

#[path = "declaration_patterns_365.rs"]
mod next_twelve_declaration_patterns_365;

#[path = "whole_array_nba_381.rs"]
mod next_rest_whole_array_nba_381;

mod collection_returns_387;

mod unpacked_row_nonblocking_assign;

mod review_package_collection_aliases;

mod foreach_omitted_var_before_collection;
mod assoc_select_write_and_return;
mod foreach_subarray;
mod assoc_coll_rows;
mod local_array_write_bounds;
mod dyn_rows_copy_595;
mod dyn_rows_output_formal;
mod dyn_row_print_order_597;

mod row_of_2d_array_assign;
mod row_value_into_collection_rows;

mod conditional_aggregate_659;
mod conditional_struct_operands_1688;

mod assoc_key_enumeration_cache;
mod hierarchical_whole_array_assign;
mod inside_associative_values;

mod foreach_indexed_receiver;

mod enclosing_value_parameter_specialization;

mod lexical_value_parameter_specialization;

mod parameterized_vif_specialization_cast;

mod coll_rows_typed_by_declaration;

mod coll_shape_iteration;

mod review_coll_shape_rows;
mod review_aggregate_unknown_compare_1043;
mod review_packed_pattern_compare_1043;
mod review_packed_struct_member_select_1046;

mod string_key_escaping;

mod assoc_locator_keys;

mod review_wide_assoc_keys;

mod numeric_string_keys_781;

mod locator_result_size_779;

mod nested_row_locators_780;

mod enum_locator_p_782;
mod assoc_store_context_width;
mod assoc_method_scope_store;
mod locator_result_methods;

mod last_index_of_member_row;
mod nested_row_locators;

mod string_key_order;

mod review_real_assoc_store;

mod reduction_with_struct_field;

mod compiled_queue_last_index;
mod local_multidim_element_width;
mod unpacked_2d_element_width;
mod assoc_pattern_ident_key;
mod review_940_exists_rows;
mod review_959_assoc_part_selects;
mod review_queue_read_past_size_948;

mod dyn_collection_compiled_read;
mod dyn_collection_compiled_read_live;
mod dyn_row_array_queries;
mod element_array_queries;
mod dyn_row_sized_new_copy;

mod assoc_elem_select_read;
mod assoc_part_select_create;
mod assoc_packed_elem;
mod packed_struct_member_idx_select;
mod real_unpacked_concat_items;
mod review_unpacked_concat_1322;
mod unpacked_case_compare;
mod unpacked_concat_fixed_row;
mod unpacked_concat_typed_pattern_bounds;
mod unpacked_row_pattern_store;
mod unpacked_row_pattern_followups;
mod unpacked_row_whole_array_store;
mod unpacked_row_nd_array_store;

mod concat_actual_queue_formal;

mod concat_actual_fixed_array_formal;
mod parameter_sized_array_formal;

mod unpacked_packed_elem_pattern;

mod package_array_operand_in_method;

mod unpacked_struct_concat_1035;
mod struct_concat_registered;

mod call_returned_array_whole_value_1036;

mod struct_array_shape_copies_1057;

mod queue_sort_packed_members_1059;

mod paren_aggregate_compare_1085;
mod queue_of_queues_push_concat;
mod typedef_row_queue_of_queues_locals;
mod review_queue_of_queues_push_1086;

mod assoc_struct_delete_1124;
mod review_typedef_row_class_properties_216;
mod queue_of_fixed_rows_dollar_foreach;

mod dyn_array_of_dyn_array_rows;

mod pattern_array_items;
mod pattern_replication_evaluated_once;
mod pattern_struct_array_and_slice_items;
mod pattern_struct_element_items;
mod struct_concat_forms;
mod queue_front_shift;
mod stream_with_range_1197;
mod stream_with_range_unpack;
mod pattern_self_read;
mod pattern_self_read_dynamic;
mod pattern_self_read_scopes;
mod queue_pop_drain_loop_1210;
mod unpacked_concat_targets;
mod concat_operand_effects;
mod review_queue_rows_dollar_pop;
mod real_reduction_with;
mod local_coll_elem_compare_1497;

mod row_read_operands;

mod dynamic_row_input_foreach;

mod compiled_dyn_elem_store;
mod collection_stream;
mod class_collection_stream_ranges;
mod stream_unpack_range_past_stream;

mod unpacked_concat_neighbours;
mod push_back_function_queue_into_queue_of_queues;

mod local_queue_of_queues_row_argument;

mod fixed_array_arg_selected_actual;

mod struct_formal_array_member_to_dynamic;

mod function_return_2d_unpacked;
mod bounded_queue_short_return;
mod queue_initializer_braces;
mod empty_braces_default_of_handle_queue;

mod foreach_index_of_handle_array;

mod queue_delete_rows;
mod formal_shape_queries;

mod assoc_struct_whole_write_entry;
mod assoc_struct_array_member_entry;
mod struct_array_member_single_bit_write;
mod struct_array_select_member;

mod assoc_handle_long_keys;
mod part_select_element_index;
mod push_row_sources;
mod queue_element_semantics;
mod queue_of_queues_concat;
mod three_level_member_patterns;
mod queue_of_struct_arrays;
mod dynamic_to_fixed_row;

mod declaration_and_selects;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
