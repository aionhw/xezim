//! Integration-test group: scheduling.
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

#[path = "scheduling/concurrent_struct_formal_geometry.rs"]
mod concurrent_struct_formal_geometry;
#[path = "scheduling/always_comb_mutual_default_settle.rs"]
mod always_comb_mutual_default_settle;
#[path = "scheduling/static_local_init_call_hoisted.rs"]
mod static_local_init_call_hoisted;

#[path = "scheduling/finite_zero_delay_phase.rs"]
mod finite_zero_delay_phase;

#[path = "scheduling/named_branch_frames.rs"]
mod named_branch_frames;

#[path = "scheduling/loop_frame_bail_rollback.rs"]
mod loop_frame_bail_rollback;
#[path = "scheduling/delayed_nba_order.rs"]
mod delayed_nba_order;
#[path = "scheduling/nba_region_waiter_order.rs"]
mod nba_region_waiter_order;
#[path = "scheduling/property_wait_shapes.rs"]
mod property_wait_shapes;
#[path = "scheduling/replicated_clock_edges.rs"]
mod replicated_clock_edges;
#[path = "scheduling/replicated_edges_forced.rs"]
mod replicated_edges_forced;

#[path = "scheduling/active_region_fifo.rs"]
mod active_region_fifo;
#[path = "scheduling/adaptive_edge_skip.rs"]
mod adaptive_edge_skip;
#[path = "scheduling/always_comb_sensitivity_audit.rs"]
mod always_comb_sensitivity_audit;
#[path = "scheduling/always_iff_guard.rs"]
mod always_iff_guard;
#[path = "scheduling/t0_comb_defer_start_batch_550.rs"]
mod t0_comb_defer_start_batch;
#[path = "scheduling/always_level_delay.rs"]
mod always_level_delay;
#[path = "scheduling/armed_array_element_inputs.rs"]
mod armed_array_element_inputs;
#[path = "scheduling/assign_wake_order.rs"]
mod assign_wake_order;
#[path = "scheduling/assoc_bracket_keys.rs"]
mod assoc_bracket_keys;
#[path = "scheduling/audit_ports_disable_drivers.rs"]
mod audit_ports_disable_drivers;
#[path = "scheduling/bare_clocking_event.rs"]
mod bare_clocking_event;
#[path = "scheduling/bit_sensitivity.rs"]
mod bit_sensitivity;
#[path = "scheduling/block_local_decl_ast_fallback.rs"]
mod block_local_decl_ast_fallback;
#[path = "scheduling/blocking_loop_break_continue.rs"]
mod blocking_loop_break_continue;
#[path = "scheduling/c910_biu_bresp_capture_race.rs"]
mod c910_biu_bresp_capture_race;
#[path = "scheduling/c910_settle_miri.rs"]
mod c910_settle_miri;
#[path = "scheduling/case_wait_in_task.rs"]
mod case_wait_in_task;
#[path = "scheduling/class_method_delay_timeunit.rs"]
mod class_method_delay_timeunit;
#[path = "scheduling/class_concat_event.rs"]
mod class_concat_event;
#[path = "scheduling/clock_gate_fanout.rs"]
mod clock_gate_fanout;
#[path = "scheduling/clock_t0_variable_delay_phase.rs"]
mod clock_t0_variable_delay_phase;
#[path = "scheduling/clockgen_x_clock_stays_x.rs"]
mod clockgen_x_clock_stays_x;
#[path = "scheduling/clocking_event_cycle_delay.rs"]
mod clocking_event_cycle_delay;
#[path = "scheduling/clocking_iff_samples_this_edge.rs"]
mod clocking_iff_samples_this_edge;
#[path = "scheduling/clocking_task_context.rs"]
mod clocking_task_context;
#[path = "scheduling/comb_collection_element_sensitivity.rs"]
mod comb_collection_element_sensitivity;
#[path = "scheduling/comb_cycle_cut_order.rs"]
mod comb_cycle_cut_order;
#[path = "scheduling/comb_cycle_driver_before_reader.rs"]
mod comb_cycle_driver_before_reader;
#[path = "scheduling/comb_member_write_sensitivity.rs"]
mod comb_member_write_sensitivity;
#[path = "scheduling/comb_result_clobbered_by_process.rs"]
mod comb_result_clobbered_by_process;
#[path = "scheduling/computed_edge_expressions.rs"]
mod computed_edge_expressions;
#[path = "scheduling/condition_waiter_name_gate.rs"]
mod condition_waiter_name_gate;
#[path = "scheduling/continuous_assign_time_unit.rs"]
mod continuous_assign_time_unit;
#[path = "scheduling/compiled_time_reads.rs"]
mod compiled_time_reads;
#[path = "scheduling/dead_clock_watchdog.rs"]
mod dead_clock_watchdog;
#[path = "scheduling/decl_init_time_literal_scaling.rs"]
mod decl_init_time_literal_scaling;
#[path = "scheduling/assertion_control.rs"]
mod assertion_control;
#[path = "scheduling/deferred_immediate_assertions.rs"]
mod deferred_immediate_assertions;
#[path = "scheduling/deferred_assertion_actions.rs"]
mod deferred_assertion_actions;
#[path = "scheduling/procedural_assert_after_delay.rs"]
mod procedural_assert_after_delay;
#[path = "scheduling/procedural_assert_per_instance.rs"]
mod procedural_assert_per_instance;
#[path = "scheduling/procedural_assert_woken_off_tick.rs"]
mod procedural_assert_woken_off_tick;
#[path = "scheduling/wait_released_by_edge_woken_writer.rs"]
mod wait_released_by_edge_woken_writer;
#[path = "scheduling/observer_after_carry_chain_settles.rs"]
mod observer_after_carry_chain_settles;
#[path = "scheduling/delay_lands_on_clock_edge.rs"]
mod delay_lands_on_clock_edge;
#[path = "scheduling/delay_spike_warning.rs"]
mod delay_spike_warning;
#[path = "scheduling/determinism_and_stall.rs"]
mod determinism_and_stall;
#[path = "scheduling/disable_loop_label.rs"]
mod disable_loop_label;
#[path = "scheduling/disable_own_block_and_loop_jumps.rs"]
mod disable_own_block_and_loop_jumps;
#[path = "scheduling/disable_same_named_blocks.rs"]
mod disable_same_named_blocks;
#[path = "scheduling/edge_delivery.rs"]
mod edge_delivery;
#[path = "scheduling/edge_event_lsb.rs"]
mod edge_event_lsb;
#[path = "scheduling/element_sensitivity_after_large_array.rs"]
mod element_sensitivity_after_large_array;
#[path = "scheduling/event_control_iff_guard.rs"]
mod event_control_iff_guard;
#[path = "scheduling/event_features_15_5.rs"]
mod event_features_15_5;
#[path = "scheduling/event_triggered_in_event_control.rs"]
mod event_triggered_in_event_control;
#[path = "scheduling/event_wait_same_time.rs"]
mod event_wait_same_time;
#[path = "scheduling/expect_statement_blocks.rs"]
mod expect_statement_blocks;
#[path = "scheduling/explicit_level_suspend.rs"]
mod explicit_level_suspend;
#[path = "scheduling/explicit_sensitivity_and_delay_task.rs"]
mod explicit_sensitivity_and_delay_task;
#[path = "scheduling/for_decl_signed_across_wait.rs"]
mod for_decl_signed_across_wait;
#[path = "scheduling/forever_break_and_disable_fork_label.rs"]
mod forever_break_and_disable_fork_label;
#[path = "scheduling/fork_automatic_capture.rs"]
mod fork_automatic_capture;
#[path = "scheduling/fork_children_start_in_spawn_slot.rs"]
mod fork_children_start_in_spawn_slot;
#[path = "scheduling/fork_intra_assignment_child_start.rs"]
mod fork_intra_assignment_child_start;
#[path = "scheduling/fork_join_edge.rs"]
mod fork_join_edge;
#[path = "scheduling/fork_join_none_await_context.rs"]
mod fork_join_none_await_context;
#[path = "scheduling/fork_var_activation_isolation.rs"]
mod fork_var_activation_isolation;
#[path = "scheduling/fork_var_sharing.rs"]
mod fork_var_sharing;
#[path = "scheduling/forked_package_task_suspends.rs"]
mod forked_package_task_suspends;
#[path = "scheduling/gap_fixes_scoping_and_nba.rs"]
mod gap_fixes_scoping_and_nba;
#[path = "scheduling/gate_rise_fall_delay.rs"]
mod gate_rise_fall_delay;
#[path = "scheduling/iff_guard_module_scope.rs"]
mod iff_guard_module_scope;
#[path = "scheduling/intra_assignment_array_capture.rs"]
mod intra_assignment_array_capture;
#[path = "scheduling/intra_assignment_delay.rs"]
mod intra_assignment_delay;
#[path = "scheduling/intra_assignment_event_identifier.rs"]
mod intra_assignment_event_identifier;
#[path = "scheduling/intra_event_list_multiterm.rs"]
mod intra_event_list_multiterm;
#[path = "scheduling/intra_delay_assignment_pattern.rs"]
mod intra_delay_assignment_pattern;
#[path = "scheduling/intra_delay_unpacked_array_shapes.rs"]
mod intra_delay_unpacked_array_shapes;
#[path = "scheduling/issue_237_mixed_clock_configs.rs"]
mod issue_237_mixed_clock_configs;
#[path = "scheduling/ivtest_always_cluster.rs"]
mod ivtest_always_cluster;
#[path = "scheduling/large_array_element_events.rs"]
mod large_array_element_events;
#[path = "scheduling/local_arrays_and_edge_always.rs"]
mod local_arrays_and_edge_always;
#[path = "scheduling/loop_control_and_oob_index.rs"]
mod loop_control_and_oob_index;
#[path = "scheduling/lrm_disable.rs"]
mod lrm_disable;
#[path = "scheduling/lrm_name_collapse_and_delay.rs"]
mod lrm_name_collapse_and_delay;
#[path = "scheduling/mailbox_blocking_processes.rs"]
mod mailbox_blocking_processes;
#[path = "scheduling/mailbox_fork_phase_hop.rs"]
mod mailbox_fork_phase_hop;
#[path = "scheduling/multidim_assoc_struct_copy.rs"]
mod multidim_assoc_struct_copy;
#[path = "scheduling/named_event_identity.rs"]
mod named_event_identity;
#[path = "scheduling/nba_after_zero_delay.rs"]
mod nba_after_zero_delay;
#[path = "scheduling/nba_fast_vs_queue_order.rs"]
mod nba_fast_vs_queue_order;
#[path = "scheduling/nba_index_freeze_and_elem_selects.rs"]
mod nba_index_freeze_and_elem_selects;
#[path = "scheduling/nba_intra_event_control.rs"]
mod nba_intra_event_control;
#[path = "scheduling/nonblocking_update_rewakes_star_block.rs"]
mod nonblocking_update_rewakes_star_block;
#[path = "scheduling/nba_leak_waiter_active_region.rs"]
mod nba_leak_waiter_active_region;
#[path = "scheduling/nba_region_join_none_order.rs"]
mod nba_region_join_none_order;
#[path = "scheduling/nba_region_not_flushed_mid_edge.rs"]
mod nba_region_not_flushed_mid_edge;
#[path = "scheduling/null_mailbox_and_stall_location.rs"]
mod null_mailbox_and_stall_location;
#[path = "scheduling/oracle_timing_semantics.rs"]
mod oracle_timing_semantics;
#[path = "scheduling/parallel_dispatch_expr_fallback.rs"]
mod parallel_dispatch_expr_fallback;
#[path = "scheduling/unit_assertion_contexts_721.rs"]
mod unit_assertion_contexts_721;
#[path = "scheduling/preprocessor_diagnostic_location.rs"]
mod preprocessor_diagnostic_location;
#[path = "scheduling/preprocessor_github_issues.rs"]
mod preprocessor_github_issues;
#[path = "scheduling/procedural_loop_stall.rs"]
mod procedural_loop_stall;
#[path = "scheduling/process_block_local_shadowing.rs"]
mod process_block_local_shadowing;

#[path = "scheduling/generate_block_procedures_1651.rs"]
mod generate_block_procedures_1651;
#[path = "scheduling/pure_inline_loop_body.rs"]
mod pure_inline_loop_body;
#[path = "scheduling/randcase_blocking_branch.rs"]
mod randcase_blocking_branch;
#[path = "scheduling/ranged_port_connections_and_nba_freeze.rs"]
mod ranged_port_connections_and_nba_freeze;
#[path = "scheduling/sampled_value_inferred_clock.rs"]
mod sampled_value_inferred_clock;
#[path = "scheduling/sampled_value_per_instance.rs"]
mod sampled_value_per_instance;
#[path = "scheduling/select_event_terms.rs"]
mod select_event_terms;
#[path = "scheduling/sequential_event_waits.rs"]
mod sequential_event_waits;
#[path = "scheduling/shared_edge_outputs.rs"]
mod shared_edge_outputs;
#[path = "scheduling/shared_task_frames.rs"]
mod shared_task_frames;
#[path = "scheduling/specify_delays_and_event_list.rs"]
mod specify_delays_and_event_list;
#[path = "scheduling/star_sensitivity_and_implicit_port_net.rs"]
mod star_sensitivity_and_implicit_port_net;
#[path = "scheduling/static_local_nba_per_instance.rs"]
mod static_local_nba_per_instance;
#[path = "scheduling/struct_member_read_sensitivity.rs"]
mod struct_member_read_sensitivity;
#[path = "scheduling/suspending_loop_depth_and_continue.rs"]
mod suspending_loop_depth_and_continue;
#[path = "scheduling/sva_delay_operand_forms.rs"]
mod sva_delay_operand_forms;
#[path = "scheduling/sva_multiclock_delay_then_clock.rs"]
mod sva_multiclock_delay_then_clock;
#[path = "scheduling/multiclock_sequence.rs"]
mod multiclock_sequence;
#[path = "scheduling/sva_time0_default_samples.rs"]
mod sva_time0_default_samples;
#[path = "scheduling/task_body_delay_scaling.rs"]
mod task_body_delay_scaling;
#[path = "scheduling/task_delay_stimulus_fsm.rs"]
mod task_delay_stimulus_fsm;
#[path = "scheduling/time0_process_order.rs"]
mod time0_process_order;
#[path = "scheduling/timing_check_delayed_nets_singlelimit.rs"]
mod timing_check_delayed_nets_singlelimit;
#[path = "scheduling/typeparam_pool_wait.rs"]
mod typeparam_pool_wait;
#[path = "scheduling/unbased_unsized_fill.rs"]
mod unbased_unsized_fill;
#[path = "scheduling/vardelay_clock_period.rs"]
mod vardelay_clock_period;
#[path = "scheduling/wait_fork_immediate_children.rs"]
mod wait_fork_immediate_children;
#[path = "scheduling/wait_in_foreach_blocks.rs"]
mod wait_in_foreach_blocks;
#[path = "scheduling/wait_named_event_retrigger.rs"]
mod wait_named_event_retrigger;
#[path = "scheduling/wait_satisfaction_order.rs"]
mod wait_satisfaction_order;
#[path = "scheduling/waiter_edge_ordering.rs"]
mod waiter_edge_ordering;
#[path = "scheduling/xtrace_conformance.rs"]
mod xtrace_conformance;
#[path = "scheduling/zero_delay_inactive_region.rs"]
mod zero_delay_inactive_region;
#[path = "scheduling/zero_delay_task_recursion.rs"]
mod zero_delay_task_recursion;

#[path = "scheduling/compiled_for_loops.rs"]
mod compiled_for_loops;

#[path = "scheduling/always_value_change_after_edge_continuation.rs"]
mod always_value_change_after_edge_continuation;
#[path = "scheduling/bare_randomize_in_method.rs"]
mod bare_randomize_in_method;
#[path = "scheduling/class_event_member_wait.rs"]
mod class_event_member_wait;
#[path = "scheduling/class_event_parked_watchers.rs"]
mod class_event_parked_watchers;
#[path = "scheduling/class_nonevent_prop_wait.rs"]
mod class_nonevent_prop_wait;
#[path = "scheduling/clock_gen_dotted_target.rs"]
mod clock_gen_dotted_target;
#[path = "scheduling/clock_gen_fifo_rank.rs"]
mod clock_gen_fifo_rank;
#[path = "scheduling/clocking_cont_trigger_same_step.rs"]
mod clocking_cont_trigger_same_step;
#[path = "scheduling/comb_packed_element_sensitivity.rs"]
mod comb_packed_element_sensitivity;
#[path = "scheduling/comb_sens_param_range.rs"]
mod comb_sens_param_range;
#[path = "scheduling/comb_self_member_sensitivity.rs"]
mod comb_self_member_sensitivity;
#[path = "scheduling/delay_always_compound_body.rs"]
mod delay_always_compound_body;
#[path = "scheduling/delayed_struct_array_member.rs"] mod delayed_struct_array_member;
#[path = "scheduling/delayed_write_pending_semantics.rs"]
mod delayed_write_pending_semantics;
#[path = "scheduling/select_driver_pulses.rs"]
mod select_driver_pulses;
#[path = "scheduling/edge_skip_shared_output.rs"]
mod edge_skip_shared_output;
#[path = "scheduling/finish_with_live_fork_child.rs"]
mod finish_with_live_fork_child;
#[path = "scheduling/hierarchical_event_wait.rs"]
mod hierarchical_event_wait;
#[path = "scheduling/inlined_call_rollback.rs"]
mod inlined_call_rollback;
#[path = "scheduling/intra_assignment_delay_in_always.rs"]
mod intra_assignment_delay_in_always;
#[path = "scheduling/labeled_block_local_hier_ref.rs"]
mod labeled_block_local_hier_ref;
#[path = "scheduling/lrm_audit_clocking_skew.rs"]
mod lrm_audit_clocking_skew;
#[path = "scheduling/lrm_audit_disable_from_fork.rs"]
mod lrm_audit_disable_from_fork;
#[path = "scheduling/lrm_audit_sva.rs"]
mod lrm_audit_sva;
#[path = "scheduling/nba_array_elem_last_write_wins.rs"]
mod nba_array_elem_last_write_wins;
#[path = "scheduling/seq_grant_nba_region_order.rs"]
mod seq_grant_nba_region_order;
#[path = "scheduling/nba_wait_for_region_yield.rs"]
mod nba_wait_for_region_yield;
#[path = "scheduling/nested_delay_slot_servicing.rs"]
mod nested_delay_slot_servicing;
#[path = "scheduling/object_event_paths.rs"]
mod object_event_paths;
#[path = "scheduling/package_and_unit_delays_scale_by_timescale.rs"]
mod package_and_unit_delays_scale_by_timescale;
#[path = "scheduling/package_cli_timescale_delay.rs"]
mod package_cli_timescale_delay;
#[path = "scheduling/phase_jump_static_latch.rs"]
mod phase_jump_static_latch;
#[path = "scheduling/release_constant_driver_from_always.rs"]
mod release_constant_driver_from_always;
#[path = "scheduling/release_redrive_writers_each_clock.rs"]
mod release_redrive_writers_each_clock;
#[path = "scheduling/partial_force_redrive_each_clock.rs"]
mod partial_force_redrive_each_clock;
#[path = "scheduling/release_from_level_sensitive_block.rs"]
mod release_from_level_sensitive_block;
#[path = "scheduling/release_keeps_copy_edges.rs"]
mod release_keeps_copy_edges;
#[path = "scheduling/static_recursion_shared_cell.rs"]
mod static_recursion_shared_cell;
#[path = "scheduling/sva_context_width.rs"]
mod sva_context_width;
#[path = "scheduling/sva_instances_and_sequences.rs"]
mod sva_instances_and_sequences;
#[path = "scheduling/sva_local_diagnostics.rs"]
mod sva_local_diagnostics;
#[path = "scheduling/sva_past_first_tick.rs"]
mod sva_past_first_tick;
#[path = "scheduling/sva_nested_past.rs"]
mod sva_nested_past;
#[path = "scheduling/sva_semantics_reference.rs"]
mod sva_semantics_reference;
#[path = "scheduling/waiter_cont_anyedge_wake.rs"]
mod waiter_cont_anyedge_wake;

#[path = "scheduling/clocking_delivery_356.rs"]
mod clocking_delivery_356;

#[path = "scheduling/sampled_history_363.rs"]
mod next_twelve_sampled_history_363;

#[path = "scheduling/sequence_counts_367.rs"]
mod next_twelve_sequence_counts_367;

#[path = "scheduling/finish_barrier_371.rs"]
mod next_twelve_finish_barrier_371;

#[path = "scheduling/generated_assertions_374.rs"]
mod next_rest_generated_assertions_374;

#[path = "scheduling/followed_by_375.rs"]
mod next_rest_followed_by_375;

#[path = "scheduling/loop_scope_379.rs"]
mod next_rest_loop_scope_379;

#[path = "scheduling/clock_edges_385.rs"]
mod clock_edges_385;

#[path = "scheduling/action_scopes_386.rs"]
mod action_scopes_386;

#[path = "scheduling/pending_negation_393.rs"]
mod pending_negation_393;
#[path = "scheduling/or_end_of_sim_compose_420.rs"]
mod or_end_of_sim_compose_420;
#[path = "scheduling/sampled_preponed_421.rs"]
mod sampled_preponed_421;
#[path = "scheduling/assertion_m_scope_419.rs"]
mod assertion_m_scope_419;
#[path = "scheduling/followed_vacuity_395.rs"]
mod followed_vacuity_395;

#[path = "scheduling/sva_array_sampling.rs"]
mod sva_array_sampling;

#[path = "scheduling/sva_named_property_hier_sampling.rs"]
mod sva_named_property_hier_sampling;

#[path = "scheduling/array_port_connection_timing.rs"]
mod array_port_connection_timing;
#[path = "scheduling/sva_event_lists.rs"]
mod sva_event_lists;

#[path = "scheduling/nested_vacuity_445.rs"]
mod nested_vacuity_445;

#[path = "scheduling/sampled_action_468.rs"]
mod sampled_action_468;

#[path = "scheduling/sampled_action_array_509.rs"]
mod sampled_action_array_509;

#[path = "scheduling/sva_abort_properties.rs"]
mod sva_abort_properties;
#[path = "scheduling/sva_until_properties.rs"]
mod sva_until_properties;

#[path = "scheduling/or_vacuity_508.rs"]
mod or_vacuity_508;

#[path = "scheduling/or_settles_early_533.rs"]
mod or_settles_early_533;
#[path = "scheduling/sva_or_settle_early.rs"]
mod sva_or_settle_early;

#[path = "scheduling/until_folding_510.rs"]
mod until_folding_510;

#[path = "scheduling/review_assertion_vacuity.rs"]
mod review_assertion_vacuity;

#[path = "scheduling/review_action_sampling.rs"]
mod review_action_sampling;

#[path = "scheduling/review_package_event_scopes.rs"]
mod review_package_event_scopes;
#[path = "scheduling/function_formal_not_in_sensitivity.rs"]
mod function_formal_not_in_sensitivity;

#[path = "scheduling/port_handshake_t0_550.rs"]
mod port_handshake_t0_550;
#[path = "scheduling/armed_edge_dynamic_offset_read.rs"]
mod armed_edge_dynamic_offset_read;
#[path = "scheduling/clocking_output_clockvar_read.rs"]
mod clocking_output_clockvar_read;
#[path = "scheduling/comb_sensitivity_591_592.rs"]
mod comb_sensitivity_591_592;
#[path = "scheduling/one_step_delay_615.rs"]
mod one_step_delay_615;
#[path = "scheduling/clocking_select_clockvars.rs"]
mod clocking_select_clockvars;

#[path = "scheduling/always_property.rs"]
mod always_property;
#[path = "scheduling/class_collection_named_wait.rs"]
mod class_collection_named_wait;

#[path = "scheduling/class_or_value_change.rs"]
mod class_or_value_change;
#[path = "scheduling/event_control_class_prop_expr.rs"]
mod event_control_class_prop_expr;

#[path = "scheduling/preprocessor_linear_join.rs"]
mod preprocessor_linear_join;

#[path = "scheduling/review_parked_wait_writes.rs"]
mod review_parked_wait_writes;

#[path = "scheduling/labeled_block_local_events.rs"]
mod labeled_block_local_events;

#[path = "scheduling/program_implicit_finish.rs"]
mod program_implicit_finish;

#[path = "scheduling/delay_always_constant_scaled_delay.rs"]
mod delay_always_constant_scaled_delay;

#[path = "scheduling/packed_comb_sensitivity_844.rs"]
mod packed_comb_sensitivity_844;
#[path = "scheduling/packed_struct_member_event.rs"]
mod packed_struct_member_event;

#[path = "scheduling/review_fork_baseline_935.rs"]
mod review_fork_baseline_935;

#[path = "scheduling/review_watchdog_drivers_938.rs"]
mod review_watchdog_drivers_938;

#[path = "scheduling/fork_child_hidden_locals_943.rs"]
mod fork_child_hidden_locals_943;

#[path = "scheduling/unpacked_struct_copy_chain.rs"]
mod unpacked_struct_copy_chain;
#[path = "scheduling/unpacked_struct_array_sens.rs"]
mod unpacked_struct_array_sens;

#[path = "scheduling/clocking_edge_regressions.rs"]
mod clocking_edge_regressions;

#[path = "scheduling/static_local_in_clocked_call.rs"]
mod static_local_in_clocked_call;

#[path = "scheduling/hierarchical_subroutine_static.rs"]
mod hierarchical_subroutine_static;
#[path = "scheduling/review_loop_jumps_and_block_disables.rs"]
mod review_loop_jumps_and_block_disables;
#[path = "scheduling/nba_partial_commit_order.rs"]
mod nba_partial_commit_order;
#[path = "scheduling/wait_then_event_control.rs"]
mod wait_then_event_control;
#[path = "scheduling/finished_process_metadata.rs"]
mod finished_process_metadata;
#[path = "scheduling/review_intra_delay_capture_1162.rs"]
mod review_intra_delay_capture_1162;
#[path = "scheduling/review_sva_abort_order_1155.rs"]
mod review_sva_abort_order_1155;
#[path = "scheduling/review_sva_property_operators_220.rs"]
mod review_sva_property_operators_220;
#[path = "scheduling/review_sva_abort_first_tick_1155.rs"]
mod review_sva_abort_first_tick_1155;
#[path = "scheduling/deferred_assign_reads_1149.rs"]
mod deferred_assign_reads_1149;
#[path = "scheduling/edge_before_slot_nba.rs"]
mod edge_before_slot_nba;
#[path = "scheduling/function_call_assign_reads_1126.rs"]
mod function_call_assign_reads_1126;
#[path = "scheduling/instance_array_member_reads_1108.rs"]
mod instance_array_member_reads_1108;
#[path = "scheduling/instance_array_member_arrays_1108.rs"]
mod instance_array_member_arrays_1108;
#[path = "scheduling/edge_on_concatenation_bit.rs"]
mod edge_on_concatenation_bit;
#[path = "scheduling/struct_array_actual_paths_1110.rs"]
mod struct_array_actual_paths_1110;

#[path = "scheduling/pattern_nba_1199.rs"]
mod pattern_nba_1199;
#[path = "scheduling/event_call_operands_1205.rs"]
mod event_call_operands_1205;
#[path = "scheduling/event_call_struct_arguments.rs"]
mod event_call_struct_arguments;

#[path = "scheduling/array_capture_1217.rs"]
mod array_capture_1217;
#[path = "scheduling/intra_delay_pattern_item_width.rs"]
mod intra_delay_pattern_item_width;
#[path = "scheduling/sva_array_sampled_fns.rs"]
mod sva_array_sampled_fns;

#[path = "scheduling/parked_waiter_signal_index.rs"]
mod parked_waiter_signal_index;
#[path = "scheduling/replication_pattern_capture.rs"]
mod replication_pattern_capture;
#[path = "scheduling/nettype_relay_chain_1239.rs"]
mod nettype_relay_chain_1239;
#[path = "scheduling/sva_whole_array_sampled.rs"]
mod sva_whole_array_sampled;
#[path = "scheduling/time_literal_exact_1299.rs"]
mod time_literal_exact_1299;
#[path = "scheduling/for_init_hides_static.rs"]
mod for_init_hides_static;
#[path = "scheduling/intra_delay_array_items.rs"]
mod intra_delay_array_items;
#[path = "scheduling/review_intra_delay_array_items.rs"]
mod review_intra_delay_array_items;
#[path = "scheduling/time0_effect_entries_1314.rs"]
mod time0_effect_entries_1314;
#[path = "scheduling/sva_default_actuals_1309.rs"]
mod sva_default_actuals_1309;
#[path = "scheduling/sva_empty_antecedent_match.rs"]
mod sva_empty_antecedent_match;
#[path = "scheduling/sva_repetition_precedence_1692.rs"]
mod sva_repetition_precedence_1692;
#[path = "scheduling/indexed_member_event.rs"]
mod indexed_member_event;

#[path = "scheduling/variable_assign_delay.rs"]
mod variable_assign_delay;
#[path = "scheduling/explicit_zero_delay.rs"]
mod explicit_zero_delay;
#[path = "scheduling/delayed_targets.rs"]
mod delayed_targets;
#[path = "scheduling/zero_delay_loops.rs"]
mod zero_delay_loops;
#[path = "scheduling/delayed_two_state.rs"]
mod delayed_two_state;
#[path = "scheduling/packed_struct_elem_member_event.rs"]
mod packed_struct_elem_member_event;
#[path = "scheduling/clocking_overlapping_drives.rs"]
mod clocking_overlapping_drives;
#[path = "scheduling/frame_local_event_selects.rs"]
mod frame_local_event_selects;
#[path = "scheduling/clocking_select_drive_bits.rs"]
mod clocking_select_drive_bits;
#[path = "scheduling/fork_children_before_nba.rs"]
mod fork_children_before_nba;
#[path = "scheduling/settle_edges_before_nba.rs"]
mod settle_edges_before_nba;
#[path = "scheduling/level_always_waits_for_writer.rs"]
mod level_always_waits_for_writer;
#[path = "scheduling/review_sva_whole_array_shapes.rs"]
mod review_sva_whole_array_shapes;
#[path = "scheduling/review_foreach_hides_static.rs"]
mod review_foreach_hides_static;
#[path = "scheduling/forced_partial_stores.rs"]
mod forced_partial_stores;
#[path = "scheduling/array_write_feedback.rs"]
mod array_write_feedback;

#[path = "scheduling/comb_indexed_member_writes.rs"]
mod comb_indexed_member_writes;

#[path = "scheduling/delayed_unpacked_array_drive.rs"]
mod delayed_unpacked_array_drive;

#[path = "scheduling/timed_star_and_time_zero.rs"]
mod timed_star_and_time_zero;

#[path = "scheduling/runtime_var_init_no_time0_event_1533.rs"]
mod runtime_var_init_no_time0_event_1533;

#[path = "scheduling/star_timing_and_self_read_1539.rs"]
mod star_timing_and_self_read_1539;
#[path = "scheduling/time0_always_event_prearm_1545.rs"]
mod time0_always_event_prearm_1545;

#[path = "scheduling/delayed_nested_collections.rs"]
mod delayed_nested_collections;

#[path = "scheduling/unpacked_slice_nba_1644.rs"]
mod unpacked_slice_nba_1644;

#[path = "scheduling/intra_delay_signed_exponent.rs"]
mod intra_delay_signed_exponent;

#[path = "scheduling/delayed_generate_and_compound_lhs.rs"]
mod delayed_generate_and_compound_lhs;

#[path = "scheduling/suspended_task_local_name_1727.rs"]
mod suspended_task_local_name_1727;
#[path = "scheduling/scope_time_positions.rs"]
mod scope_time_positions;
#[path = "scheduling/sva_idle_guard_exactness.rs"]
mod sva_idle_guard_exactness;

#[path = "scheduling/sequence_event_local_variables.rs"]
mod sequence_event_local_variables;
#[path = "scheduling/procedural_timing_controls_1717.rs"]
mod procedural_timing_controls_1717;
#[path = "scheduling/pending_intra_write_checkpoint.rs"]
mod pending_intra_write_checkpoint;

#[path = "scheduling/checker_event_formal_edge_actual.rs"]
mod checker_event_formal_edge_actual;

#[path = "scheduling/first_match_match_items.rs"]
mod first_match_match_items;

#[path = "scheduling/program_exit_24_7.rs"]
mod program_exit_24_7;

#[path = "scheduling/sequence_triggered_matched.rs"]
mod sequence_triggered_matched;
#[path = "scheduling/clocking_block_property.rs"]
mod clocking_block_property;

#[path = "scheduling/sva_empty_repetition.rs"]
mod sva_empty_repetition;

#[path = "scheduling/inferred_clock_default_argument.rs"]
mod inferred_clock_default_argument;

#[path = "scheduling/global_clocking_future_functions.rs"]
mod global_clocking_future_functions;
#[path = "scheduling/global_clocking_sampled_functions.rs"]
mod global_clocking_sampled_functions;

#[path = "scheduling/checker_free_variable.rs"]
mod checker_free_variable;
#[path = "scheduling/always_comb_time0_no_events.rs"]
mod always_comb_time0_no_events;

#[path = "scheduling/release_always_comb_variable_holds.rs"]
mod release_always_comb_variable_holds;

#[path = "scheduling/final_block_m_scope.rs"]
mod final_block_m_scope;

#[path = "scheduling/vif_operator_event_expr.rs"]
mod vif_operator_event_expr;

#[path = "scheduling/semaphore_put_after_wait_wakeup.rs"]
mod semaphore_put_after_wait_wakeup;

#[path = "scheduling/armed_shadow_wide_read.rs"]
mod armed_shadow_wide_read;

#[path = "scheduling/property_local_variables.rs"]
mod property_local_variables;
#[path = "scheduling/sva_match_item_scope.rs"]
mod sva_match_item_scope;
#[path = "scheduling/sva_local_var_sampled_rhs.rs"]
mod sva_local_var_sampled_rhs;

#[path = "scheduling/event_alias_decl_init.rs"]
mod event_alias_decl_init;

#[path = "scheduling/always_own_write_no_retrigger.rs"]
mod always_own_write_no_retrigger;

#[path = "scheduling/program_zero_delay_reinactive.rs"]
mod program_zero_delay_reinactive;

#[path = "scheduling/time0_arm_all_roots_first.rs"]
mod time0_arm_all_roots_first;
#[path = "scheduling/comb_whole_struct_read_sensitivity.rs"]
mod comb_whole_struct_read_sensitivity;
#[path = "scheduling/function_callee_read_beside_formal.rs"]
mod function_callee_read_beside_formal;
#[path = "scheduling/observer_runs_after_settle.rs"]
mod observer_runs_after_settle;
#[path = "scheduling/star_suspending_body.rs"]
mod star_suspending_body;
#[path = "scheduling/lazy_initial_order.rs"]
mod lazy_initial_order;
#[path = "scheduling/lazy_initial_unrolled_1056.rs"]
mod lazy_initial_unrolled_1056;
#[path = "scheduling/star_dead_branch_writes.rs"]
mod star_dead_branch_writes;
#[path = "scheduling/process_condition_effects.rs"]
mod process_condition_effects;
#[path = "scheduling/static_task_locals_across_waits.rs"]
mod static_task_locals_across_waits;
#[path = "scheduling/port_packed_comb_sensitivity.rs"]
mod port_packed_comb_sensitivity;
#[path = "scheduling/always_star_const_port_time0.rs"]
mod always_star_const_port_time0;

#[path = "scheduling/self_latching_star.rs"]
mod self_latching_star;
#[path = "scheduling/compiled_prop_store_wakes_waiter.rs"]
mod compiled_prop_store_wakes_waiter;

#[path = "scheduling/assignment_runner.rs"]
mod assignment_runner;
#[path = "scheduling/ch6_events.rs"]
mod ch6_events;
#[path = "scheduling/ch9_blocks.rs"]
mod ch9_blocks;
#[path = "scheduling/cont_assign_delayed_1875.rs"]
mod cont_assign_delayed_1875;
#[path = "scheduling/cont_assign_untyped_patterns_1875.rs"]
mod cont_assign_untyped_patterns_1875;
#[path = "scheduling/net_array_delay.rs"]
mod net_array_delay;
#[path = "scheduling/proc_assign_concat_lhs.rs"]
mod proc_assign_concat_lhs;
#[path = "scheduling/proc_assign_concat_lhs_tracking.rs"]
mod proc_assign_concat_lhs_tracking;
#[path = "scheduling/proc_assign_force_constant_fastpath.rs"]
mod proc_assign_force_constant_fastpath;
#[path = "scheduling/proc_assign_force_relaxed_fast_paths.rs"]
mod proc_assign_force_relaxed_fast_paths;
#[path = "scheduling/proc_assign_force_release_edge_invalidate.rs"]
mod proc_assign_force_release_edge_invalidate;
#[path = "scheduling/proc_assign_force_release_undriven.rs"]
mod proc_assign_force_release_undriven;
#[path = "scheduling/proc_assign_force_two_layer.rs"]
mod proc_assign_force_two_layer;
#[path = "scheduling/proc_assign_force_width_settle.rs"]
mod proc_assign_force_width_settle;
#[path = "scheduling/proc_assign_intra_event_nba.rs"]
mod proc_assign_intra_event_nba;
#[path = "scheduling/proc_assign_legality_checks.rs"]
mod proc_assign_legality_checks;
#[path = "scheduling/proc_assign_lvalue_freeze.rs"]
mod proc_assign_lvalue_freeze;
#[path = "scheduling/proc_assign_nba_fifo.rs"]
mod proc_assign_nba_fifo;
#[path = "scheduling/proc_assign_nba_fit.rs"]
mod proc_assign_nba_fit;
#[path = "scheduling/proc_assign_nba_freeze.rs"]
mod proc_assign_nba_freeze;
#[path = "scheduling/proc_assign_nba_illegal_target.rs"]
mod proc_assign_nba_illegal_target;
#[path = "scheduling/proc_assign_nba_mask.rs"]
mod proc_assign_nba_mask;
#[path = "scheduling/proc_assign_nba_packed_wide.rs"]
mod proc_assign_nba_packed_wide;
#[path = "scheduling/proc_assign_nba_wide_partial.rs"]
mod proc_assign_nba_wide_partial;
#[path = "scheduling/event_double_trigger_wakeup.rs"]
mod event_double_trigger_wakeup;
#[path = "scheduling/assertion_action_writes.rs"]
mod assertion_action_writes;
#[path = "scheduling/procedural_assert_action_locals.rs"]
mod procedural_assert_action_locals;
#[path = "scheduling/sampled_procedural_preponed.rs"]
mod sampled_procedural_preponed;

#[path = "scheduling/elaboration_runtime.rs"]
mod elaboration_runtime;
