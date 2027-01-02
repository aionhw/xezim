//! Integration-test group: strings.

mod assoc_in_always_ff_and_string_element_methods;
mod batch20_string_fixes;
mod call_time_defaults_and_string_queries;
mod class_member_string_queue_element_via_path;
mod class_member_string_queue_element_bytecode_compare;
mod compiled_sformatf_native;
mod display_only_always;
mod dpi_actual_context_width;
mod dpi_c_sources;
mod dpi_child_module_import;
mod dpi_export_task_waits;
mod dpi_export_types;
mod dpi_integration_tests;
mod dpi_libc_import;
mod dpi_library_loading;
mod dpi_real_int_conversion;
mod dpi_semantics;
mod dpi_unit_scope;
mod fixed_string_array_dims;
mod format_lrm_compliance;
mod nonblocking_string_length;
mod swrite_byte_array_target;
mod format_decimal_zero_pad;
mod format_real_integral_889;
mod format_sibling_fixes;
mod fscanf_whitespace_directive_eof;
mod fwrite_buffered_flush_points;
mod fwrite_mcd_fd;
mod hierarchical_string_method;
mod interface_event_and_submodule_string;
mod issue548_unescaped_percent;
mod local_string_array_init;
mod local_string_dynamic;
mod lrm_string_methods;
mod native_string_ops;
mod nba_last_write_wins_elision;
mod nested_fork_shared_write;
mod nonfinite_zero_pad;
mod nonzero_lsb_part_select_write;
mod output_array_formal_default_writeback;
mod p_format_assoc;
mod p_format_named;
mod p_format_recursive;
mod p_format_string_parameter;
mod percent_p_string_values;
mod port_net_release;
mod ref_arg_assoc_writeback;
mod ref_arg_collection_writeback;
mod review_vpi_unlabelled_block_data;
mod scan_real_field_end;
mod scan_time;
mod scanf_four_state_digits;
mod string_eq_relational_2state;
mod string_index_write_frame_local;
mod string_char_index_write_followups;
mod string_char_receiver_shapes;
mod task_string_formal_scope;
mod string_flag_not_clobbered_by_samed_name_local;
mod string_index_ref_queue;
mod string_is_dynamic;
mod string_methods_lrm;
mod string_parameter_format;
mod string_parameter_constant_select;
mod string_property_shadowed_by_local;
mod string_returning_fn_inline;
mod struct_elem_string_member_format;
mod system_task_gaps;
mod uvm_dpi_driver_linkage;
mod uvm_dpi_user_library_wins;
mod vpi_array_compare;
mod vpi_array_elem_range;
mod vpi_array_ports;
mod vpi_interface_array;
mod vpi_assertion_controls;
mod vpi_callbacks;
mod vpi_chk_error_failed_calls;
mod vpi_deposit_unchanged_driver;
mod vpi_deposit_sticky_net;
mod vpi_mcd_and_time_queries;
mod vpi_net_kinds;
mod vpi_object_model_walk;
mod vpi_other_thread;
mod vpi_package_resolver_deposit;
mod vpi_put_value_delay;
mod vpi_put_value_param;
mod vpi_routines;
mod vpi_sva_sampling;
mod vpi_sva_time0;
mod vpi_start_sampled_defaults;
mod vpi_typed_port_kinds;
mod wide_string2num;
mod dpi_typedef_return;
#[path = "../classes/compiled_method_test_env.rs"]
mod compiled_method_test_env;
mod string_char_select_signed;
mod string_raw_bytes;

mod vpi_clocking_357;

#[path = "literal_order_360.rs"]
mod next_twelve_literal_order_360;

mod format_unknown_spec_no_eval;

mod p_format_aggregates_566;

mod format_backslash_literal;
mod scan_binary_and_eof;
mod scan_zero_width;
mod review_vpi_scoped_callee_deposit;
mod vpi_deferred_rw_writes;

mod class_collection_row_format;

mod c_force_of_a_select;

mod vpi_force_readers;

mod vpi_select_forces;

mod vpi_shortreal_force;

mod vpi_model_sources;

mod struct_string_member_whole_text;

mod module_string_loop_index;

mod batch21_dpi_typedef_arrays;

mod batch22_dpi_fixes;

mod vpi_handle_safety;

mod simulation_stack;
mod display_null_argument;

mod percent_p_string_property;
mod vpi_put_through_assign;
mod vpi_put_batch;

mod ch6_strings;
mod vpi_save_restart;
mod vpi_statements;
mod vpi_thread_callbacks;
mod vpi_coverage_controls;
mod vpi_coverage_control;
mod vpi_rw_write_inactive;
mod percent_p_string_expression;
mod string_method_default_display;
mod class_struct_string_member_length;
mod library_binding_info;
mod stdin_descriptor;
mod string_literal_byte_array;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
