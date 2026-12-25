//! Integration-test group: perf.
//!
//! Guards against PERFORMANCE regressions using deterministic work counters
//! rather than wall-clock, which would flake. See the module below.

#[path = "perf/work_counters.rs"]
mod work_counters;

#[path = "perf/bench_host_workloads.rs"]
mod bench_host_workloads;

#[path = "perf/report_stats.rs"]
mod report_stats;

#[path = "perf/packed_matrix_workload.rs"]
mod packed_matrix_workload;

#[path = "perf/design_shape_regression.rs"]
mod design_shape_regression;
#[path = "perf/front_end_levers.rs"]
mod front_end_levers;
#[path = "perf/comb_fixed_bit.rs"]
mod comb_fixed_bit;
#[path = "perf/loop_block_counters.rs"]
mod loop_block_counters;
#[path = "perf/packed_record_edge_loop.rs"]
mod packed_record_edge_loop;
#[path = "perf/packed_member_path_store.rs"]
mod packed_member_path_store;
#[path = "perf/wide_block_counters.rs"]
mod wide_block_counters;
#[path = "perf/x_plane_executor.rs"]
mod x_plane_executor;

#[path = "perf/case_fusion.rs"]
mod case_fusion;

#[path = "perf/cmp_branch_const.rs"]
mod cmp_branch_const;

#[path = "perf/named_event_intern.rs"]
mod named_event_intern;

#[path = "perf/direct_scoped_calls.rs"]
mod direct_scoped_calls;

#[path = "perf/direct_ref_formal_calls.rs"]
mod direct_ref_formal_calls;
#[path = "perf/condition_waiter_gate.rs"]
mod condition_waiter_gate;
#[path = "perf/delay_loop_compiled.rs"]
mod delay_loop_compiled;
#[path = "perf/impure_call_delegated.rs"]
mod impure_call_delegated;
#[path = "perf/review_impure_call_single_assign.rs"]
mod review_impure_call_single_assign;

#[path = "perf/eqc_branch.rs"]
mod eqc_branch;

#[path = "perf/struct_resolver_compiled.rs"]
mod struct_resolver_compiled;

#[path = "perf/displaced_local_meta_reapply.rs"]
mod displaced_local_meta_reapply;

#[path = "perf/same_name_live_frames_943.rs"]
mod same_name_live_frames_943;

#[path = "perf/const_index_array_arming.rs"]
mod const_index_array_arming;

#[path = "perf/class_aggregate_resolution.rs"]
mod class_aggregate_resolution;

#[path = "perf/parked_waiter_index.rs"]
mod parked_waiter_index;
#[path = "perf/delayed_queue_scans.rs"]
mod delayed_queue_scans;
#[path = "perf/timescale_scope_memo.rs"]
mod timescale_scope_memo;
#[path = "perf/queue_shift_counters.rs"]
mod queue_shift_counters;
#[path = "perf/select_store_counters.rs"]
mod select_store_counters;
#[path = "perf/timing_check_conditions.rs"]
mod timing_check_conditions;
#[path = "perf/struct_formal_member_calls.rs"]
mod struct_formal_member_calls;
#[path = "perf/struct_formal_named_like_local.rs"]
mod struct_formal_named_like_local;
#[path = "perf/static_local_select_cover.rs"]
mod static_local_select_cover;

#[path = "perf/static_block_cells_1649.rs"]
mod static_block_cells_1649;
#[path = "perf/local_select_width_chain.rs"]
mod local_select_width_chain;

#[path = "perf/fallback_hotspots.rs"]
mod fallback_hotspots;
#[path = "perf/process_memory_paths.rs"]
mod process_memory_paths;
#[path = "perf/packed_member_path_read.rs"]
mod packed_member_path_read;
#[path = "perf/decl_param_scope_scaling.rs"]
mod decl_param_scope_scaling;
#[path = "perf/scoped_package_calls.rs"]
mod scoped_package_calls;

#[path = "perf/queue_capture_loop.rs"]
mod queue_capture_loop;
#[path = "perf/sva_idle_sites.rs"]
mod sva_idle_sites;
#[path = "perf/class_spec_caching.rs"]
mod class_spec_caching;
#[path = "perf/struct_operand_type_probe.rs"]
mod struct_operand_type_probe;
#[path = "perf/struct_member_read_copies.rs"]
mod struct_member_read_copies;
#[path = "perf/release_idle_state.rs"]
mod release_idle_state;
#[path = "perf/release_without_overrides.rs"]
mod release_without_overrides;
#[path = "perf/instance_packed_member_reads.rs"]
mod instance_packed_member_reads;
#[path = "perf/array_elem_dyn_bit_store.rs"]
mod array_elem_dyn_bit_store;
#[path = "perf/sva_packed_member_clocks.rs"]
mod sva_packed_member_clocks;

#[path = "perf/class_param_dims_sharing.rs"]
mod class_param_dims_sharing;

#[path = "perf/runtime_delay_ca_compiled.rs"]
mod runtime_delay_ca_compiled;

#[path = "perf/queue_delete_row_keys.rs"]
mod queue_delete_row_keys;

#[path = "perf/rooted_member_read.rs"]
mod rooted_member_read;

#[path = "perf/packed_elem_member_store.rs"]
mod packed_elem_member_store;

#[path = "perf/formal_struct_elem_member.rs"]
mod formal_struct_elem_member;

#[path = "perf/formal_struct_elem_operands.rs"]
mod formal_struct_elem_operands;

#[path = "perf/case_paren_selector.rs"]
mod case_paren_selector;

#[path = "perf/formal_struct_elem_selects.rs"]
mod formal_struct_elem_selects;

#[path = "perf/pkg_call_loop.rs"]
mod pkg_call_loop;

#[path = "perf/pkg_call_scope.rs"]
mod pkg_call_scope;

#[path = "perf/ascending_select_stores.rs"]
mod ascending_select_stores;
#[path = "perf/inlined_name_widths.rs"]
mod inlined_name_widths;
#[path = "perf/local_stores_keep_z.rs"]
mod local_stores_keep_z;

#[path = "perf/hier_array_query_fold.rs"]
mod hier_array_query_fold;

#[path = "perf/ascending_elem_selects.rs"]
mod ascending_elem_selects;
#[path = "perf/ascending_inlined_selects.rs"]
mod ascending_inlined_selects;
#[path = "perf/type_param_new_compiled.rs"]
mod type_param_new_compiled;
#[path = "perf/unpacked_array_copy_compiled.rs"]
mod unpacked_array_copy_compiled;
#[path = "perf/two_state_x_const_join.rs"]
mod two_state_x_const_join;
#[path = "perf/package_purity.rs"]
mod package_purity;

#[path = "perf/inside_purity.rs"]
mod inside_purity;
#[path = "perf/packed_local_chain_stores.rs"]
mod packed_local_chain_stores;
#[path = "perf/packed_local_element_stores.rs"]
mod packed_local_element_stores;
#[path = "perf/two_state_results_and_arrays.rs"]
mod two_state_results_and_arrays;
#[path = "perf/local_array_element_kinds.rs"]
mod local_array_element_kinds;
#[path = "perf/reused_register_marks.rs"]
mod reused_register_marks;
#[path = "perf/block_array_two_state_elements.rs"]
mod block_array_two_state_elements;
#[path = "perf/real_subroutines_compiled.rs"]
mod real_subroutines_compiled;
#[path = "perf/impure_inline_shadow_locals.rs"]
mod impure_inline_shadow_locals;
