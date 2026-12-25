//! Integration-test group: strings.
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

#[path = "strings/assoc_in_always_ff_and_string_element_methods.rs"]
mod assoc_in_always_ff_and_string_element_methods;
#[path = "strings/batch20_string_fixes.rs"]
mod batch20_string_fixes;
#[path = "strings/call_time_defaults_and_string_queries.rs"]
mod call_time_defaults_and_string_queries;
#[path = "strings/class_member_string_queue_element_via_path.rs"]
mod class_member_string_queue_element_via_path;
#[path = "strings/class_member_string_queue_element_bytecode_compare.rs"]
mod class_member_string_queue_element_bytecode_compare;
#[path = "strings/compiled_sformatf_native.rs"]
mod compiled_sformatf_native;
#[path = "strings/display_only_always.rs"]
mod display_only_always;
#[path = "strings/dpi_actual_context_width.rs"]
mod dpi_actual_context_width;
#[path = "strings/dpi_c_sources.rs"]
mod dpi_c_sources;
#[path = "strings/dpi_child_module_import.rs"]
mod dpi_child_module_import;
#[path = "strings/dpi_export_task_waits.rs"]
mod dpi_export_task_waits;
#[path = "strings/dpi_export_types.rs"]
mod dpi_export_types;
#[path = "strings/dpi_integration_tests.rs"]
mod dpi_integration_tests;
#[path = "strings/dpi_libc_import.rs"]
mod dpi_libc_import;
#[path = "strings/dpi_library_loading.rs"]
mod dpi_library_loading;
#[path = "strings/dpi_real_int_conversion.rs"]
mod dpi_real_int_conversion;
#[path = "strings/dpi_semantics.rs"]
mod dpi_semantics;
#[path = "strings/dpi_unit_scope.rs"]
mod dpi_unit_scope;
#[path = "strings/fixed_string_array_dims.rs"]
mod fixed_string_array_dims;
#[path = "strings/format_lrm_compliance.rs"]
mod format_lrm_compliance;
#[path = "strings/format_decimal_zero_pad.rs"]
mod format_decimal_zero_pad;
#[path = "strings/format_real_integral_889.rs"]
mod format_real_integral_889;
#[path = "strings/format_sibling_fixes.rs"]
mod format_sibling_fixes;
#[path = "strings/fscanf_whitespace_directive_eof.rs"]
mod fscanf_whitespace_directive_eof;
#[path = "strings/fwrite_buffered_flush_points.rs"]
mod fwrite_buffered_flush_points;
#[path = "strings/fwrite_mcd_fd.rs"]
mod fwrite_mcd_fd;
#[path = "strings/hierarchical_string_method.rs"]
mod hierarchical_string_method;
#[path = "strings/interface_event_and_submodule_string.rs"]
mod interface_event_and_submodule_string;
#[path = "strings/issue548_unescaped_percent.rs"]
mod issue548_unescaped_percent;
#[path = "strings/local_string_array_init.rs"]
mod local_string_array_init;
#[path = "strings/local_string_dynamic.rs"]
mod local_string_dynamic;
#[path = "strings/lrm_string_methods.rs"]
mod lrm_string_methods;
#[path = "strings/native_string_ops.rs"]
mod native_string_ops;
#[path = "strings/nba_last_write_wins_elision.rs"]
mod nba_last_write_wins_elision;
#[path = "strings/nested_fork_shared_write.rs"]
mod nested_fork_shared_write;
#[path = "strings/nonfinite_zero_pad.rs"]
mod nonfinite_zero_pad;
#[path = "strings/nonzero_lsb_part_select_write.rs"]
mod nonzero_lsb_part_select_write;
#[path = "strings/output_array_formal_default_writeback.rs"]
mod output_array_formal_default_writeback;
#[path = "strings/p_format_assoc.rs"]
mod p_format_assoc;
#[path = "strings/p_format_named.rs"]
mod p_format_named;
#[path = "strings/p_format_recursive.rs"]
mod p_format_recursive;
#[path = "strings/p_format_string_parameter.rs"]
mod p_format_string_parameter;
#[path = "strings/percent_p_string_values.rs"]
mod percent_p_string_values;
#[path = "strings/port_net_release.rs"]
mod port_net_release;
#[path = "strings/ref_arg_assoc_writeback.rs"]
mod ref_arg_assoc_writeback;
#[path = "strings/ref_arg_collection_writeback.rs"]
mod ref_arg_collection_writeback;
#[path = "strings/review_vpi_unlabelled_block_data.rs"]
mod review_vpi_unlabelled_block_data;
#[path = "strings/scan_real_field_end.rs"]
mod scan_real_field_end;
#[path = "strings/scan_time.rs"]
mod scan_time;
#[path = "strings/scanf_four_state_digits.rs"]
mod scanf_four_state_digits;
#[path = "strings/string_eq_relational_2state.rs"]
mod string_eq_relational_2state;
#[path = "strings/string_index_write_frame_local.rs"]
mod string_index_write_frame_local;
#[path = "strings/string_char_index_write_followups.rs"]
mod string_char_index_write_followups;
#[path = "strings/string_char_receiver_shapes.rs"]
mod string_char_receiver_shapes;
#[path = "strings/task_string_formal_scope.rs"]
mod task_string_formal_scope;
#[path = "strings/string_flag_not_clobbered_by_samed_name_local.rs"]
mod string_flag_not_clobbered_by_samed_name_local;
#[path = "strings/string_index_ref_queue.rs"]
mod string_index_ref_queue;
#[path = "strings/string_is_dynamic.rs"]
mod string_is_dynamic;
#[path = "strings/string_methods_lrm.rs"]
mod string_methods_lrm;
#[path = "strings/string_parameter_format.rs"]
mod string_parameter_format;
#[path = "strings/string_parameter_constant_select.rs"]
mod string_parameter_constant_select;
#[path = "strings/string_property_shadowed_by_local.rs"]
mod string_property_shadowed_by_local;
#[path = "strings/string_returning_fn_inline.rs"]
mod string_returning_fn_inline;
#[path = "strings/struct_elem_string_member_format.rs"]
mod struct_elem_string_member_format;
#[path = "strings/system_task_gaps.rs"]
mod system_task_gaps;
#[path = "strings/uvm_dpi_driver_linkage.rs"]
mod uvm_dpi_driver_linkage;
#[path = "strings/uvm_dpi_user_library_wins.rs"]
mod uvm_dpi_user_library_wins;
#[path = "strings/vpi_array_elem_range.rs"]
mod vpi_array_elem_range;
#[path = "strings/vpi_array_ports.rs"]
mod vpi_array_ports;
#[path = "strings/vpi_interface_array.rs"]
mod vpi_interface_array;
#[path = "strings/vpi_assertion_controls.rs"]
mod vpi_assertion_controls;
#[path = "strings/vpi_callbacks.rs"]
mod vpi_callbacks;
#[path = "strings/vpi_save_restart.rs"]
mod vpi_save_restart;
#[path = "strings/vpi_statements.rs"]
mod vpi_statements;
#[path = "strings/vpi_thread_callbacks.rs"]
mod vpi_thread_callbacks;
#[path = "strings/vpi_deposit_unchanged_driver.rs"]
mod vpi_deposit_unchanged_driver;
#[path = "strings/vpi_deposit_sticky_net.rs"]
mod vpi_deposit_sticky_net;
#[path = "strings/vpi_mcd_and_time_queries.rs"]
mod vpi_mcd_and_time_queries;
#[path = "strings/vpi_net_kinds.rs"]
mod vpi_net_kinds;
#[path = "strings/vpi_object_model_walk.rs"]
mod vpi_object_model_walk;
#[path = "strings/vpi_other_thread.rs"]
mod vpi_other_thread;
#[path = "strings/vpi_package_resolver_deposit.rs"]
mod vpi_package_resolver_deposit;
#[path = "strings/vpi_put_value_delay.rs"]
mod vpi_put_value_delay;
#[path = "strings/vpi_put_value_param.rs"]
mod vpi_put_value_param;
#[path = "strings/vpi_routines.rs"]
mod vpi_routines;
#[path = "strings/vpi_sva_sampling.rs"]
mod vpi_sva_sampling;
#[path = "strings/vpi_sva_time0.rs"]
mod vpi_sva_time0;
#[path = "strings/vpi_start_sampled_defaults.rs"]
mod vpi_start_sampled_defaults;
#[path = "strings/vpi_typed_port_kinds.rs"]
mod vpi_typed_port_kinds;
#[path = "strings/wide_string2num.rs"]
mod wide_string2num;
#[path = "strings/dpi_typedef_return.rs"]
mod dpi_typedef_return;
#[path = "classes/compiled_method_test_env.rs"]
mod compiled_method_test_env;
#[path = "strings/string_char_select_signed.rs"]
mod string_char_select_signed;
#[path = "strings/string_raw_bytes.rs"]
mod string_raw_bytes;

#[path = "strings/vpi_clocking_357.rs"]
mod vpi_clocking_357;

#[path = "strings/literal_order_360.rs"]
mod next_twelve_literal_order_360;

#[path = "strings/format_unknown_spec_no_eval.rs"]
mod format_unknown_spec_no_eval;

#[path = "strings/p_format_aggregates_566.rs"]
mod p_format_aggregates_566;

#[path = "strings/format_backslash_literal.rs"]
mod format_backslash_literal;
#[path = "strings/scan_zero_width.rs"]
mod scan_zero_width;
#[path = "strings/review_vpi_scoped_callee_deposit.rs"]
mod review_vpi_scoped_callee_deposit;
#[path = "strings/vpi_deferred_rw_writes.rs"]
mod vpi_deferred_rw_writes;

#[path = "strings/class_collection_row_format.rs"]
mod class_collection_row_format;

#[path = "strings/c_force_of_a_select.rs"]
mod c_force_of_a_select;

#[path = "strings/vpi_force_readers.rs"]
mod vpi_force_readers;

#[path = "strings/vpi_select_forces.rs"]
mod vpi_select_forces;

#[path = "strings/vpi_shortreal_force.rs"]
mod vpi_shortreal_force;

#[path = "strings/vpi_model_sources.rs"]
mod vpi_model_sources;

#[path = "strings/struct_string_member_whole_text.rs"]
mod struct_string_member_whole_text;

#[path = "strings/module_string_loop_index.rs"]
mod module_string_loop_index;

#[path = "strings/batch21_dpi_typedef_arrays.rs"]
mod batch21_dpi_typedef_arrays;

#[path = "strings/batch22_dpi_fixes.rs"]
mod batch22_dpi_fixes;

#[path = "strings/vpi_handle_safety.rs"]
mod vpi_handle_safety;

#[path = "strings/simulation_stack.rs"]
mod simulation_stack;
#[path = "strings/display_null_argument.rs"]
mod display_null_argument;

#[path = "strings/percent_p_string_property.rs"]
mod percent_p_string_property;
#[path = "strings/vpi_put_through_assign.rs"]
mod vpi_put_through_assign;
#[path = "strings/vpi_put_batch.rs"]
mod vpi_put_batch;

#[path = "strings/ch6_strings.rs"]
mod ch6_strings;
