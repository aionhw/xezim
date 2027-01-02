//! Integration-test group: perf.
//!
//! Guards against PERFORMANCE regressions using deterministic work counters
//! rather than wall-clock, which would flake. See the module below.

mod work_counters;

mod specify_memory;

mod bench_host_workloads;

mod report_stats;

mod packed_matrix_workload;

mod design_shape_regression;
mod front_end_levers;
mod comb_fixed_bit;
mod late_default_disable;
mod loop_block_counters;
mod packed_record_edge_loop;
mod packed_member_path_store;
mod wide_block_counters;
mod x_plane_executor;

mod case_fusion;

mod cmp_branch_const;

mod named_event_intern;

mod direct_scoped_calls;

mod direct_ref_formal_calls;
mod condition_waiter_gate;
mod delay_loop_compiled;
mod impure_call_delegated;
mod ref_local_actual_inline;
mod proc_fsm_report_abort;
mod review_impure_call_single_assign;

mod eqc_branch;

mod struct_resolver_compiled;

mod displaced_local_meta_reapply;

mod same_name_live_frames_943;

mod const_index_array_arming;

mod class_aggregate_resolution;

mod parked_waiter_index;
mod cascade_state_hash;
mod delayed_queue_scans;
mod timescale_scope_memo;
mod queue_shift_counters;
mod whole_collection_copies;
mod struct_member_receivers;
mod select_store_counters;
mod timing_check_conditions;
mod struct_formal_member_calls;
mod struct_formal_named_like_local;
mod static_local_select_cover;

mod static_block_cells_1649;
mod local_select_width_chain;

mod fallback_hotspots;
mod process_memory_paths;
mod packed_member_path_read;
mod decl_param_scope_scaling;
mod local_name_search;
mod scoped_package_calls;

mod queue_capture_loop;
mod sva_idle_sites;
mod sva_clock_cell_scan;
mod sva_rooted_guards;
mod sva_preponed_writes;
mod sva_leaf_code;
mod sva_leaf_names;
mod sampled_operand_code;
mod sampled_operand_gates;
mod sampled_operand_names;
mod sva_package_names;
mod class_spec_caching;
mod struct_operand_type_probe;
mod struct_member_read_copies;
mod release_idle_state;
mod release_without_overrides;
mod fallback_table_profiling_only;
mod release_idle_compiled;
mod instance_packed_member_reads;
mod array_elem_dyn_bit_store;
mod sva_packed_member_clocks;

mod class_param_dims_sharing;

mod runtime_delay_ca_compiled;

mod queue_delete_row_keys;

mod rooted_member_read;

mod packed_elem_member_store;

mod formal_struct_elem_member;

mod formal_struct_elem_operands;

mod case_paren_selector;

mod formal_struct_elem_selects;

mod pkg_call_loop;

mod pkg_call_scope;

mod ascending_select_stores;
mod inlined_name_widths;
mod local_stores_keep_z;

mod hier_array_query_fold;

mod ascending_elem_selects;
mod ascending_inlined_selects;
mod type_param_new_compiled;
mod unpacked_array_copy_compiled;
mod two_state_x_const_join;
mod package_purity;

mod inside_purity;
mod packed_local_chain_stores;
mod packed_local_element_stores;
mod two_state_results_and_arrays;
mod local_array_element_kinds;
mod reused_register_marks;
mod block_array_two_state_elements;
mod real_subroutines_compiled;
mod impure_inline_in_casts;
mod frame_array_calls;
mod struct_calls;
mod impure_inline_shadow_locals;
mod module_helper_compile;
mod interpreted_statement_probes;
mod bits_sized_at_run_time;
mod size_constants_compiled;
mod target_and_cast_widths;
mod virtual_interface_reads;
mod compiled_aggregates;
mod loop_block_variables;
mod loop_two_d_element_stores;
mod loop_urandom_calls;
mod local_typedef_table_edits;
mod class_table_scans;
mod spec_width_param_copies;
mod parked_wait_gate;

mod rnm_natural_forms;
mod hidden_parameter_names;
mod member_constant_names;
mod member_index_dependency;
mod connected_signal_names;
mod fork_frame_sync;
mod formal_two_state_selects;
mod packed_elem_member_assigns;
mod const_left_operands;
mod wide_constant_selects;
mod deferred_reads_listed_once;
mod process_block_locals;
