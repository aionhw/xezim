//! Integration-test group: scheduling.

fn clocking_lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 100_000)
        .expect("simulate clocking block")
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

mod concurrent_struct_formal_geometry;
mod always_comb_mutual_default_settle;
mod always_event_collection_method;
mod static_local_init_call_hoisted;

mod finite_zero_delay_phase;

mod named_branch_frames;

mod loop_frame_bail_rollback;
mod delayed_nba_order;
mod nba_region_waiter_order;
mod property_wait_shapes;
mod replicated_clock_edges;
mod replicated_edges_forced;

mod active_region_fifo;
mod adaptive_edge_skip;
mod always_comb_sensitivity_audit;
mod always_iff_guard;
#[path = "t0_comb_defer_start_batch_550.rs"]
mod t0_comb_defer_start_batch;
mod sva_event_actual_argument;
mod always_level_delay;
mod armed_array_element_inputs;
mod assign_wake_order;
mod assoc_bracket_keys;
mod audit_ports_disable_drivers;
mod bare_clocking_event;
mod clocking_hierarchical_refs;
mod bit_sensitivity;
mod block_local_decl_ast_fallback;
mod blocking_loop_break_continue;
mod sampled_static_properties;
mod c910_biu_bresp_capture_race;
mod c910_settle_miri;
mod case_wait_in_task;
mod class_method_delay_timeunit;
mod class_concat_event;
mod clock_gate_fanout;
mod clock_t0_variable_delay_phase;
mod clocking_member_chains;
mod clockgen_x_clock_stays_x;
mod clocking_event_cycle_delay;
mod clocking_iff_samples_this_edge;
mod clocking_port_member_assertions;
mod clocking_task_context;
mod comb_collection_element_sensitivity;
mod sequences_of_instances;
mod comb_cycle_cut_order;
mod comb_cycle_driver_before_reader;
mod comb_member_write_sensitivity;
mod comb_result_clobbered_by_process;
mod computed_edge_expressions;
mod condition_waiter_name_gate;
mod continuous_assign_time_unit;
mod compiled_time_reads;
mod dead_clock_watchdog;
mod decl_init_time_literal_scaling;
mod assertion_control;
mod assertion_clocking_block_clock;
mod deferred_immediate_assertions;
mod deferred_assertion_actions;
mod procedural_assert_after_delay;
mod procedural_assert_per_instance;
mod procedural_assert_woken_off_tick;
mod wait_released_by_edge_woken_writer;
mod observer_after_carry_chain_settles;
mod delay_lands_on_clock_edge;
mod delay_spike_warning;
mod determinism_and_stall;
mod disable_loop_label;
mod disable_own_block_and_loop_jumps;
mod disable_same_named_blocks;
mod edge_delivery;
mod edge_event_lsb;
mod element_sensitivity_after_large_array;
mod event_control_iff_guard;
mod event_features_15_5;
mod event_triggered_in_event_control;
mod event_wait_same_time;
mod expect_statement_blocks;
mod explicit_level_suspend;
mod explicit_sensitivity_and_delay_task;
mod for_decl_signed_across_wait;
mod forever_break_and_disable_fork_label;
mod fork_automatic_capture;
mod fork_children_start_in_spawn_slot;
mod fork_intra_assignment_child_start;
mod fork_join_edge;
mod fork_join_none_await_context;
mod fork_var_activation_isolation;
mod fork_var_sharing;
mod forked_package_task_suspends;
mod gap_fixes_scoping_and_nba;
mod gate_rise_fall_delay;
mod iff_guard_module_scope;
mod intra_assignment_array_capture;
mod intra_assignment_delay;
mod intra_zero_delay_inactive;
mod intra_assignment_event_identifier;
mod intra_event_list_multiterm;
mod event_formal_actuals;
mod intra_delay_assignment_pattern;
mod intra_delay_unpacked_array_shapes;
mod issue_237_mixed_clock_configs;
mod ivtest_always_cluster;
mod large_array_element_events;
mod local_arrays_and_edge_always;
mod loop_control_and_oob_index;
mod property_operator_precedence;
mod lrm_disable;
mod lrm_name_collapse_and_delay;
mod mailbox_blocking_processes;
mod mailbox_fork_phase_hop;
mod multidim_assoc_struct_copy;
mod named_event_identity;
mod nba_after_zero_delay;
mod nba_fast_vs_queue_order;
mod nba_index_freeze_and_elem_selects;
mod nba_intra_event_control;
mod nonblocking_update_rewakes_star_block;
mod nba_leak_waiter_active_region;
mod nba_region_join_none_order;
mod nba_region_not_flushed_mid_edge;
mod null_mailbox_and_stall_location;
mod oracle_timing_semantics;
mod parallel_dispatch_expr_fallback;
mod unit_assertion_contexts_721;
mod preprocessor_diagnostic_location;
mod preprocessor_github_issues;
mod procedural_loop_stall;
mod process_block_local_shadowing;

mod generate_block_procedures_1651;
mod pure_inline_loop_body;
mod randcase_blocking_branch;
mod ranged_port_connections_and_nba_freeze;
mod sampled_value_inferred_clock;
mod sampled_value_per_instance;
mod select_event_terms;
mod sequential_event_waits;
mod shared_edge_outputs;
mod shared_task_frames;
mod specify_delays_and_event_list;
mod star_sensitivity_and_implicit_port_net;
mod static_local_nba_per_instance;
mod struct_member_read_sensitivity;
mod suspending_loop_depth_and_continue;
mod sva_delay_operand_forms;
mod sva_multiclock_delay_then_clock;
mod multiclock_sequence;
mod juxtaposed_clock;
mod multiclock_local_init;
mod procedural_static_local_sampled;
mod sva_time0_default_samples;
mod task_body_delay_scaling;
mod task_delay_stimulus_fsm;
mod time0_process_order;
mod timing_check_delayed_nets_singlelimit;
mod typeparam_pool_wait;
mod unbased_unsized_fill;
mod vardelay_clock_period;
mod wait_fork_immediate_children;
mod wait_in_foreach_blocks;
mod wait_named_event_retrigger;
mod wait_satisfaction_order;
mod wait_order_triggered_entry;
mod waiter_edge_ordering;
mod xtrace_conformance;
mod zero_delay_inactive_region;
mod zero_delay_task_recursion;

mod compiled_for_loops;

mod always_value_change_after_edge_continuation;
mod bare_randomize_in_method;
mod class_event_member_wait;
mod class_event_parked_watchers;
mod class_nonevent_prop_wait;
mod clock_gen_dotted_target;
mod clock_gen_fifo_rank;
mod clocking_cont_trigger_same_step;
mod comb_packed_element_sensitivity;
mod comb_sens_param_range;
mod comb_self_member_sensitivity;
mod delay_always_compound_body;
mod delayed_struct_array_member;
mod delayed_write_pending_semantics;
mod select_driver_pulses;
mod edge_skip_shared_output;
mod finish_with_live_fork_child;
mod hierarchical_event_wait;
mod inlined_call_rollback;
mod intra_assignment_delay_in_always;
mod labeled_block_local_hier_ref;
mod lrm_audit_clocking_skew;
mod lrm_audit_disable_from_fork;
mod lrm_audit_sva;
mod nba_array_elem_last_write_wins;
mod seq_grant_nba_region_order;
mod nba_wait_for_region_yield;
mod nested_delay_slot_servicing;
mod object_event_paths;
mod package_and_unit_delays_scale_by_timescale;
mod package_cli_timescale_delay;
mod phase_jump_static_latch;
mod release_constant_driver_from_always;
mod release_redrive_writers_each_clock;
mod partial_force_redrive_each_clock;
mod release_from_level_sensitive_block;
mod release_keeps_copy_edges;
mod static_recursion_shared_cell;
mod sva_context_width;
mod sva_instances_and_sequences;
mod sva_local_diagnostics;
mod sva_past_first_tick;
mod sva_nested_past;
mod sva_semantics_reference;
mod waiter_cont_anyedge_wake;

mod clocking_delivery_356;

#[path = "sampled_history_363.rs"]
mod next_twelve_sampled_history_363;

#[path = "sequence_counts_367.rs"]
mod next_twelve_sequence_counts_367;

#[path = "finish_barrier_371.rs"]
mod next_twelve_finish_barrier_371;

#[path = "generated_assertions_374.rs"]
mod next_rest_generated_assertions_374;

#[path = "followed_by_375.rs"]
mod next_rest_followed_by_375;

#[path = "loop_scope_379.rs"]
mod next_rest_loop_scope_379;

mod clock_edges_385;

mod action_scopes_386;

mod pending_negation_393;
mod or_end_of_sim_compose_420;
mod sampled_preponed_421;
mod assertion_m_scope_419;
mod followed_vacuity_395;

mod sva_array_sampling;

mod sva_named_property_hier_sampling;

mod array_port_connection_timing;
mod sva_event_lists;

mod nested_vacuity_445;

mod sampled_action_468;

mod sampled_action_array_509;

mod sva_abort_properties;
mod sva_local_output_increment;
mod sva_until_properties;

mod or_vacuity_508;

mod or_settles_early_533;
mod sva_or_settle_early;

mod until_folding_510;

mod review_assertion_vacuity;

mod review_action_sampling;

mod review_package_event_scopes;
mod function_formal_not_in_sensitivity;

mod port_handshake_t0_550;
mod armed_edge_dynamic_offset_read;
mod clocking_output_clockvar_read;
mod comb_sensitivity_591_592;
mod one_step_delay_615;
mod clocking_array_inputs;
mod clocking_first_clock_level;
mod clocking_input_clocks;
mod clocking_select_clockvars;

mod always_property;
mod class_collection_named_wait;

mod class_or_value_change;
mod event_control_class_prop_expr;

mod preprocessor_linear_join;

mod review_parked_wait_writes;

mod labeled_block_local_events;

mod program_implicit_finish;

mod delay_always_constant_scaled_delay;

mod packed_comb_sensitivity_844;
mod packed_struct_member_event;

mod review_fork_baseline_935;

mod review_watchdog_drivers_938;

mod fork_child_hidden_locals_943;

mod unpacked_struct_copy_chain;
mod unpacked_struct_array_sens;

mod clocking_edge_regressions;

mod static_local_in_clocked_call;

mod hierarchical_subroutine_static;
mod review_loop_jumps_and_block_disables;
mod nba_partial_commit_order;
mod wait_then_event_control;
mod finished_process_metadata;
mod review_intra_delay_capture_1162;
mod review_sva_abort_order_1155;
mod review_sva_property_operators_220;
mod review_sva_abort_first_tick_1155;
mod deferred_assign_reads_1149;
mod edge_before_slot_nba;
mod function_call_assign_reads_1126;
mod instance_array_member_reads_1108;
mod instance_array_member_arrays_1108;
mod edge_on_concatenation_bit;
mod struct_array_actual_paths_1110;

mod pattern_nba_1199;
mod event_call_operands_1205;
mod event_call_struct_arguments;

mod array_capture_1217;
mod intra_delay_pattern_item_width;
mod sva_array_sampled_fns;

mod parked_waiter_signal_index;
mod replication_pattern_capture;
mod nettype_relay_chain_1239;
mod sva_whole_array_sampled;
mod time_literal_exact_1299;
mod for_init_hides_static;
mod intra_delay_array_items;
mod review_intra_delay_array_items;
mod time0_effect_entries_1314;
mod sva_default_actuals_1309;
mod sva_empty_antecedent_match;
mod sva_repetition_precedence_1692;
mod indexed_member_event;

mod variable_assign_delay;
mod packed_struct_elem_member_event;
mod clocking_overlapping_drives;
mod frame_local_event_selects;
mod clocking_select_drive_bits;
mod fork_children_before_nba;
mod settle_edges_before_nba;
mod level_always_waits_for_writer;
mod review_sva_whole_array_shapes;
mod review_foreach_hides_static;
mod forced_partial_stores;
mod array_write_feedback;

mod comb_indexed_member_writes;

mod delayed_unpacked_array_drive;

mod timed_star_and_time_zero;

mod runtime_var_init_no_time0_event_1533;

mod star_timing_and_self_read_1539;
mod time0_always_event_prearm_1545;

mod delayed_nested_collections;

mod unpacked_slice_nba_1644;

mod intra_delay_signed_exponent;

mod delayed_generate_and_compound_lhs;

mod suspended_task_local_name_1727;
mod scope_time_positions;
mod sva_idle_guard_exactness;

mod sequence_event_local_variables;
mod procedural_timing_controls_1717;
mod pending_intra_write_checkpoint;

mod checker_event_formal_edge_actual;

mod attached_call_multiplicity;
mod sva_past_automatic;
mod first_match_match_items;

mod program_exit_24_7;

mod sequence_triggered_matched;
mod clocking_block_property;

mod sva_empty_repetition;

mod inferred_clock_default_argument;

mod global_clocking_event;
mod global_clocking_future_functions;
mod global_clocking_sampled_functions;

mod checker_free_variable;
mod always_comb_time0_no_events;

mod release_always_comb_variable_holds;

mod final_block_m_scope;

mod virtual_interface_rebinding;
mod vif_operator_event_expr;

mod semaphore_put_after_wait_wakeup;

mod armed_shadow_wide_read;

mod property_local_variables;
mod sva_match_item_scope;
mod sva_local_var_sampled_rhs;

mod event_alias_decl_init;

mod always_own_write_no_retrigger;

mod program_zero_delay_reinactive;

mod time0_arm_all_roots_first;
mod comb_whole_struct_read_sensitivity;
mod function_callee_read_beside_formal;
mod observer_runs_after_settle;
mod star_suspending_body;
mod lazy_initial_order;
mod lazy_initial_unrolled_1056;
mod star_dead_branch_writes;
mod process_condition_effects;
mod static_task_locals_across_waits;
mod port_packed_comb_sensitivity;
mod always_star_const_port_time0;

mod self_latching_star;
mod blocked_process_wakeups;
mod compiled_prop_store_wakes_waiter;

mod assignment_runner;
mod ch6_events;
mod ch9_blocks;
mod cont_assign_delayed_1875;
mod cont_assign_untyped_patterns_1875;
mod net_array_delay;
mod wait_order_hierarchical_events;
mod proc_assign_concat_lhs;
mod proc_assign_concat_lhs_tracking;
mod proc_assign_force_constant_fastpath;
mod proc_assign_force_relaxed_fast_paths;
mod proc_assign_force_release_edge_invalidate;
mod proc_assign_force_release_undriven;
mod proc_assign_force_two_layer;
mod proc_assign_force_width_settle;
mod proc_assign_intra_event_nba;
mod proc_assign_legality_checks;
mod proc_assign_lvalue_freeze;
mod proc_assign_nba_fifo;
mod proc_assign_nba_fit;
mod proc_assign_nba_freeze;
mod proc_assign_nba_illegal_target;
mod proc_assign_nba_mask;
mod proc_assign_nba_packed_wide;
mod proc_assign_nba_wide_partial;
mod event_double_trigger_wakeup;
mod assertion_action_writes;
mod procedural_assert_action_locals;
mod sampled_procedural_preponed;

mod elaboration_runtime;
mod lean_fsm_resume;
mod compiled_stimulus_replay;
mod explicit_zero_delay;
mod delayed_targets;
mod loops_run_on;
mod zero_delay_loops;
mod events_on_object_state;
mod delayed_two_state;
mod edge_wake_beside_wait;
mod sampled_static_property;
mod inferred_clock_scopes;
mod clocking_input_edges;
mod clocking_event_forms;
mod clocking_output_skew_scopes;
mod vif_arrays_and_nonblocking;
mod struct_member_read_deps;
mod sampled_own_clock;
mod default_disable_nested;

mod declaration_and_selects;
mod process_suspend_resume_event;
mod expect_range_actions;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
