//! Integration-test group: misc.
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

#[path = "misc/control_socket.rs"]
mod control_socket;
#[path = "misc/always_process_identity.rs"]
mod always_process_identity;
#[path = "misc/process_kill_finished.rs"]
mod process_kill_finished;
#[path = "misc/process_state_enum.rs"]
mod process_state_enum;
#[path = "misc/always_timing_lint_forms.rs"]
mod always_timing_lint_forms;
#[path = "misc/language_and_upf_regressions.rs"]
mod language_and_upf_regressions;
#[path = "misc/batch20_standalone_fixes.rs"]
mod batch20_standalone_fixes;
#[path = "misc/stop_batch_exit_and_message.rs"]
mod stop_batch_exit_and_message;
#[path = "misc/cache_scope_regressions.rs"]
mod cache_scope_regressions;
#[path = "misc/bits_of_array_query_width.rs"]
mod bits_of_array_query_width;
#[path = "misc/non_ansi_output_port_initializer.rs"]
mod non_ansi_output_port_initializer;
#[path = "misc/ansi_net_port_procedural_assign.rs"]
mod ansi_net_port_procedural_assign;
#[path = "misc/argument_binding.rs"]
mod argument_binding;
#[path = "misc/artifact_compression_modes.rs"]
mod artifact_compression_modes;
#[path = "misc/assign_z_passthrough.rs"]
mod assign_z_passthrough;
#[path = "misc/assignment_compatibility.rs"]
mod assignment_compatibility;
#[path = "misc/assignment_pattern_counts.rs"]
mod assignment_pattern_counts;
#[path = "misc/assoc_class_new_stores_instance.rs"]
mod assoc_class_new_stores_instance;
#[path = "misc/audit_round46_finds.rs"]
mod audit_round46_finds;
#[path = "misc/audit_sibling_fixes.rs"]
mod audit_sibling_fixes;
#[path = "misc/automatic_and_procedural_assign.rs"]
mod automatic_and_procedural_assign;
#[path = "misc/bare_method_call_returns.rs"]
mod bare_method_call_returns;
#[path = "misc/bare_randomize_solver.rs"]
mod bare_randomize_solver;
#[path = "misc/base1_packed_index.rs"]
mod base1_packed_index;
#[path = "misc/begin_keywords_noconfig.rs"]
mod begin_keywords_noconfig;
#[path = "misc/bind_upward_refs.rs"]
mod bind_upward_refs;
#[path = "misc/blocking_task_call.rs"]
mod blocking_task_call;
#[path = "misc/broken_pipe_exit_status.rs"]
mod broken_pipe_exit_status;
#[path = "misc/c910_create_en_cont_assign.rs"]
mod c910_create_en_cont_assign;
#[path = "misc/c910_create_en_full_path.rs"]
mod c910_create_en_full_path;
#[path = "misc/case_default_arm.rs"]
mod case_default_arm;
#[path = "misc/case_constant_labels.rs"]
mod case_constant_labels;
#[path = "misc/chained_member_access.rs"]
mod chained_member_access;
#[path = "misc/child_decl_init_and_wide_rand.rs"]
mod child_decl_init_and_wide_rand;
#[path = "misc/cli_files.rs"]
mod cli_files;
#[path = "misc/cli_max_time_units.rs"]
mod cli_max_time_units;
#[path = "misc/cli_version.rs"]
mod cli_version;
#[path = "misc/max_time_end_time.rs"]
mod max_time_end_time;
#[path = "misc/command_file_runtime_argv.rs"]
mod command_file_runtime_argv;
#[path = "misc/clocked_loop_case_nest_compiled.rs"]
mod clocked_loop_case_nest_compiled;
#[path = "misc/code_coverage.rs"]
mod code_coverage;
#[path = "misc/extended_vcd.rs"]
mod extended_vcd;
#[path = "misc/condition_coverage.rs"]
mod condition_coverage;
#[path = "misc/expression_coverage.rs"]
mod expression_coverage;
#[path = "misc/fsm_coverage.rs"]
mod fsm_coverage;
#[path = "misc/ucis_export.rs"]
mod ucis_export;
#[path = "misc/comb_regvar_loop_fallback.rs"]
mod comb_regvar_loop_fallback;
#[path = "misc/compiled_delayed_nba.rs"]
mod compiled_delayed_nba;
#[cfg(feature = "jit")]
#[path = "misc/jit_real_blocks.rs"]
mod jit_real_blocks;
#[path = "misc/compiled_realtime_expr.rs"]
mod compiled_realtime_expr;
#[path = "misc/compiled_timed_loop.rs"]
mod compiled_timed_loop;
#[path = "misc/compiled_write_path_gates.rs"]
mod compiled_write_path_gates;
#[path = "misc/compliance_tests.rs"]
mod compliance_tests;
#[path = "misc/const_chain_fold.rs"]
mod const_chain_fold;
#[path = "misc/constant_expression_contexts.rs"]
mod constant_expression_contexts;
#[path = "misc/constraint_issue_regressions.rs"]
mod constraint_issue_regressions;
#[path = "misc/constraint_select_regressions.rs"]
mod constraint_select_regressions;
#[path = "misc/cont_assign_rhs_undeclared.rs"]
mod cont_assign_rhs_undeclared;
#[path = "misc/cov_assertion_basic.rs"]
mod cov_assertion_basic;
#[path = "misc/cover_sequence.rs"]
mod cover_sequence;
#[path = "misc/coverage_db.rs"]
mod coverage_db;
#[path = "misc/defparam_local_targets.rs"]
mod defparam_local_targets;
#[path = "misc/delay_precision.rs"]
mod delay_precision;
#[path = "misc/dep_reg_entry_synth.rs"]
mod dep_reg_entry_synth;
#[path = "misc/deposit_task.rs"]
mod deposit_task;
#[path = "misc/disable_task_inside_foreach.rs"]
mod disable_task_inside_foreach;
#[path = "misc/duplicate_decl_locations.rs"]
mod duplicate_decl_locations;
#[path = "misc/elaboration_runaway_guards.rs"]
mod elaboration_runaway_guards;
#[path = "misc/escaped_identifier_matches_nonescaped.rs"]
mod escaped_identifier_matches_nonescaped;
#[path = "misc/event_argument.rs"]
mod event_argument;
#[path = "misc/flop_rearm.rs"]
mod flop_rearm;
#[path = "misc/interpreter_loop_limits.rs"]
mod interpreter_loop_limits;
#[path = "misc/for_loop_var_declaration.rs"]
mod for_loop_var_declaration;
#[path = "misc/force_assign_override_restore.rs"]
mod force_assign_override_restore;
#[path = "misc/force_release_semantics.rs"]
mod force_release_semantics;
#[path = "misc/force_select_of_element_member.rs"]
mod force_select_of_element_member;
#[path = "misc/force_variable_part.rs"]
mod force_variable_part;
#[path = "misc/foreach_loop_variable_count.rs"]
mod foreach_loop_variable_count;
#[path = "misc/forever_break_continue.rs"]
mod forever_break_continue;
#[path = "misc/function_return_bit_select.rs"]
mod function_return_bit_select;
#[path = "misc/gate_terminal_counts.rs"]
mod gate_terminal_counts;
#[path = "misc/generate_block_name_clash.rs"]
mod generate_block_name_clash;
#[path = "misc/generate_item_restrictions.rs"]
mod generate_item_restrictions;
#[path = "misc/generate_loop_genvar.rs"]
mod generate_loop_genvar;
#[path = "misc/generate_region_contents.rs"]
mod generate_region_contents;
#[path = "misc/generate_scope_param_sized_array.rs"]
mod generate_scope_param_sized_array;
#[path = "misc/iface_functions_and_vif_locals.rs"]
mod iface_functions_and_vif_locals;
#[path = "misc/ifu_ibuf_casez_dispatch_c910.rs"]
mod ifu_ibuf_casez_dispatch_c910;
#[path = "misc/ifu_ibuf_create_ptr_rotate.rs"]
mod ifu_ibuf_create_ptr_rotate;
#[path = "misc/ifu_ibuf_entry_pop_c910.rs"]
mod ifu_ibuf_entry_pop_c910;
#[path = "misc/ifu_precode_c910_pc710.rs"]
mod ifu_precode_c910_pc710;
#[path = "misc/implicit_static_diagnostic.rs"]
mod implicit_static_diagnostic;
#[path = "misc/include_path_from_function_macro.rs"]
mod include_path_from_function_macro;
#[path = "misc/init_reg_seed.rs"]
mod init_reg_seed;
#[path = "misc/inlined_call_caller_loop_constant.rs"]
mod inlined_call_caller_loop_constant;
#[path = "misc/inspect_types.rs"]
mod inspect_types;
#[path = "misc/integral_time.rs"]
mod integral_time;
#[path = "misc/review_exact_time_reads.rs"]
mod review_exact_time_reads;
#[path = "misc/interconnect_and_var_ports.rs"]
mod interconnect_and_var_ports;
#[path = "misc/issue30_runner.rs"]
mod issue30_runner;
#[path = "misc/issue_cases_runner.rs"]
mod issue_cases_runner;
#[path = "misc/ivtest_ce_cluster.rs"]
mod ivtest_ce_cluster;
#[path = "misc/ivtest_misc_cluster.rs"]
mod ivtest_misc_cluster;
#[path = "misc/ivtest_round55_pins.rs"]
mod ivtest_round55_pins;
#[path = "misc/ivtest_tail2_cluster.rs"]
mod ivtest_tail2_cluster;
#[path = "misc/ivtest_tail_cluster.rs"]
mod ivtest_tail_cluster;
#[path = "misc/language_mode.rs"]
mod language_mode;
#[path = "misc/library_flags.rs"]
mod library_flags;
#[path = "misc/local_name_geometry_leak_916.rs"]
mod local_name_geometry_leak_916;
#[path = "misc/local_shadow_select.rs"]
mod local_shadow_select;
#[path = "misc/log_redirect.rs"]
mod log_redirect;
#[path = "misc/lrm_audit2_runner.rs"]
mod lrm_audit2_runner;
#[path = "misc/lrm_audit3_runner.rs"]
mod lrm_audit3_runner;
#[path = "misc/lrm_audit_runner.rs"]
mod lrm_audit_runner;
#[path = "misc/lrm_clause10_patterns.rs"]
mod lrm_clause10_patterns;
#[path = "misc/lrm_clause11_operators.rs"]
mod lrm_clause11_operators;
#[path = "misc/lrm_clause13_subroutines.rs"]
mod lrm_clause13_subroutines;
#[path = "misc/lrm_pattern_matching.rs"]
mod lrm_pattern_matching;
#[path = "misc/macro_default_after_string_actual.rs"]
mod macro_default_after_string_actual;
#[path = "misc/mailbox_method_blocking.rs"]
mod mailbox_method_blocking;
#[path = "misc/method_call_chaining.rs"]
mod method_call_chaining;
#[path = "misc/min_typ_max_delays.rs"]
mod min_typ_max_delays;
#[path = "misc/monitor_on_change.rs"]
mod monitor_on_change;
#[path = "misc/monitor_large_array_perf.rs"]
mod monitor_large_array_perf;
#[path = "misc/monitor_percent_m_scope.rs"]
mod monitor_percent_m_scope;
#[path = "misc/named_block_hierarchical_name.rs"]
mod named_block_hierarchical_name;
#[path = "misc/nba_array_read_x_index.rs"]
mod nba_array_read_x_index;
#[path = "misc/negative_lsb_range_select.rs"]
mod negative_lsb_range_select;
#[path = "misc/net_class_data_type.rs"]
mod net_class_data_type;
#[path = "misc/net_declaration_delay.rs"]
mod net_declaration_delay;
#[path = "misc/net_dynamic_array.rs"]
mod net_dynamic_array;
#[path = "misc/nonansi_function_args.rs"]
mod nonansi_function_args;
#[path = "misc/nonansi_ranged_subroutine_port.rs"]
mod nonansi_ranged_subroutine_port;
#[path = "misc/nonzero_lsb_indexed_part_select.rs"]
mod nonzero_lsb_indexed_part_select;
#[path = "misc/obj_assocd_event_disable_fork.rs"]
mod obj_assocd_event_disable_fork;
#[path = "misc/operators_11_select_reduce.rs"]
mod operators_11_select_reduce;
#[path = "misc/override_timescale.rs"]
mod override_timescale;
#[path = "misc/package_exports.rs"]
mod package_exports;
#[path = "misc/package_qualified_access_in_subroutine.rs"]
mod package_qualified_access_in_subroutine;
#[path = "misc/package_reexport_explicit_import.rs"]
mod package_reexport_explicit_import;
#[path = "misc/package_scope_and_call_kind.rs"]
mod package_scope_and_call_kind;
#[path = "misc/packed_mem_arena.rs"]
mod packed_mem_arena;
#[path = "misc/param_class_cast_type_args.rs"]
mod param_class_cast_type_args;
#[path = "misc/param_pair_this_type_cast.rs"]
mod param_pair_this_type_cast;
#[path = "misc/parameter_override_legality.rs"]
mod parameter_override_legality;
#[path = "misc/parameter_port_keyword.rs"]
mod parameter_port_keyword;
#[path = "misc/parameter_value_references.rs"]
mod parameter_value_references;
#[path = "misc/parser_gaps2.rs"]
mod parser_gaps2;
#[path = "misc/parser_stmt_gaps.rs"]
mod parser_stmt_gaps;
#[path = "misc/part_force_on_variable_storage.rs"]
mod part_force_on_variable_storage;
#[path = "misc/part_select_constant_bounds.rs"]
mod part_select_constant_bounds;
#[path = "misc/part_select_negative_bound_compiled.rs"]
mod part_select_negative_bound_compiled;
#[path = "misc/placeholder_parameter_replication.rs"]
mod placeholder_parameter_replication;
#[path = "misc/port_conn_width_after_index.rs"]
mod port_conn_width_after_index;
#[path = "misc/port_width_mismatch_explains.rs"]
mod port_width_mismatch_explains;
#[path = "misc/readmem_associative_array.rs"]
mod readmem_associative_array;
#[path = "misc/readmem_hierarchical_target.rs"]
mod readmem_hierarchical_target;
#[path = "misc/readmem_multidim.rs"]
mod readmem_multidim;
#[path = "misc/real_call_bytecode.rs"]
mod real_call_bytecode;
#[path = "misc/reduce_loop_unroll.rs"]
mod reduce_loop_unroll;
#[path = "misc/repeat_real_count.rs"]
mod repeat_real_count;
#[path = "misc/replication_and_cast_operands.rs"]
mod replication_and_cast_operands;
#[path = "misc/runtime_error_exit_status.rs"]
mod runtime_error_exit_status;
#[path = "misc/select_depth.rs"]
mod select_depth;
#[path = "misc/select_semantics_11_5_1.rs"]
mod select_semantics_11_5_1;
#[path = "misc/sens_check_reruns.rs"]
mod sens_check_reruns;
#[path = "misc/shadow_name_matrix.rs"]
mod shadow_name_matrix;
#[path = "misc/simulation_version_banner.rs"]
mod simulation_version_banner;
#[path = "misc/spec_static_and_pkg_queue.rs"]
mod spec_static_and_pkg_queue;
#[path = "misc/struct_member_unselected_generate.rs"]
mod struct_member_unselected_generate;
#[path = "misc/struct_members_and_constant_targets.rs"]
mod struct_members_and_constant_targets;
#[path = "misc/subroutine_body_port_packed_user_type.rs"]
mod subroutine_body_port_packed_user_type;
#[path = "misc/subroutine_port_redeclaration.rs"]
mod subroutine_port_redeclaration;
#[path = "misc/subroutine_port_type.rs"]
mod subroutine_port_type;
#[path = "misc/subroutine_range_identifiers.rs"]
mod subroutine_range_identifiers;
#[path = "misc/svtb_suite.rs"]
mod svtb_suite;
#[path = "misc/system_task_value.rs"]
mod system_task_value;
#[path = "misc/time0_x_defaults.rs"]
mod time0_x_defaults;
#[path = "misc/unelaborated_top_port_connections.rs"]
mod unelaborated_top_port_connections;
#[path = "misc/unnamed_block_end_label.rs"]
mod unnamed_block_end_label;
#[path = "misc/unsized_decimal_wrap_warning.rs"]
mod unsized_decimal_wrap_warning;
#[path = "misc/uvm_agent_active_config.rs"]
mod uvm_agent_active_config;
#[path = "misc/uvm_dir_env.rs"]
mod uvm_dir_env;
#[path = "misc/uvm_dpi_builtins.rs"]
mod uvm_dpi_builtins;
#[path = "misc/value_trace.rs"]
mod value_trace;
#[path = "misc/wide_change_masks.rs"]
mod wide_change_masks;
// The AOT backend only exists in --features jit builds; without it the
// binary ignores XEZIM_AOT and the coverage assertion can never hold.
#[path = "misc/aligned_lane_coalescing.rs"]
mod aligned_lane_coalescing;
#[cfg(feature = "jit")]
#[path = "misc/aot_native_paths.rs"]
mod aot_native_paths;
#[path = "misc/assoc_dotted_key.rs"]
mod assoc_dotted_key;
#[path = "misc/call_returned_handle_assoc.rs"]
mod call_returned_handle_assoc;
#[path = "misc/edge_and_delay_select_fixes.rs"]
mod edge_and_delay_select_fixes;
#[path = "misc/edge_task_call_process.rs"]
mod edge_task_call_process;
#[path = "misc/factory_register_reentrant.rs"]
mod factory_register_reentrant;
#[path = "misc/fallback_carried_locals.rs"]
mod fallback_carried_locals;
#[path = "misc/new_ctor_vs_shallow_copy.rs"]
mod new_ctor_vs_shallow_copy;
#[path = "misc/packed_elem_fn_inline.rs"]
mod packed_elem_fn_inline;
#[path = "misc/param_dim_array_nba.rs"]
mod param_dim_array_nba;
#[path = "misc/pattern_replication_and_extends_args.rs"]
mod pattern_replication_and_extends_args;
#[path = "misc/proc_fsm.rs"]
mod proc_fsm;
#[path = "misc/program_block_reactive.rs"]
mod program_block_reactive;
#[path = "misc/property_bare_new_initializer.rs"]
mod property_bare_new_initializer;
#[path = "misc/property_new_initializer.rs"]
mod property_new_initializer;
#[path = "misc/prtest_runner.rs"]
mod prtest_runner;
#[path = "misc/randcase_randsequence_weights.rs"]
mod randcase_randsequence_weights;
#[path = "misc/randsequence_join_recursion.rs"]
mod randsequence_join_recursion;
#[path = "misc/random_stability.rs"]
mod random_stability;
#[path = "misc/reg3456_pure_sv.rs"]
mod reg3456_pure_sv;
#[path = "misc/reg4712_visitor_traversal.rs"]
mod reg4712_visitor_traversal;
#[path = "misc/region_fusion.rs"]
mod region_fusion;
#[path = "misc/repeat_blocking_call.rs"]
mod repeat_blocking_call;
#[path = "misc/replicate_and_pattern.rs"]
mod replicate_and_pattern;
#[path = "misc/resource_pool_fixes.rs"]
mod resource_pool_fixes;
#[path = "misc/sanity_tests.rs"]
mod sanity_tests;
#[path = "misc/sim_tests.rs"]
mod sim_tests;
#[path = "misc/single_eval.rs"]
mod single_eval;
#[path = "misc/size_test.rs"]
mod size_test;
#[path = "misc/spec_canonical_keying.rs"]
mod spec_canonical_keying;
#[path = "misc/specparam_in_parameter_init.rs"]
mod specparam_in_parameter_init;
#[path = "misc/static_collection_per_spec.rs"]
mod static_collection_per_spec;
#[path = "misc/static_init_sysfuncs.rs"]
mod static_init_sysfuncs;
#[path = "misc/static_local_per_spec.rs"]
mod static_local_per_spec;
#[path = "misc/static_local_select_write.rs"]
mod static_local_select_write;
#[path = "misc/static_method_via_handle.rs"]
mod static_method_via_handle;
#[path = "misc/static_property_access.rs"]
mod static_property_access;
#[path = "misc/stress_tests.rs"]
mod stress_tests;
#[path = "misc/struct_arrays_and_interface_members.rs"]
mod struct_arrays_and_interface_members;
#[path = "misc/super_method_dispatch.rs"]
mod super_method_dispatch;
#[path = "misc/sv2023_compliance_runner.rs"]
mod sv2023_compliance_runner;
#[path = "misc/sv_compliance_runner.rs"]
mod sv_compliance_runner;
#[path = "misc/sv_logic_implication.rs"]
mod sv_logic_implication;
#[path = "misc/sva_action_firing.rs"]
mod sva_action_firing;
#[path = "misc/sva_named_property_in_instance.rs"]
mod sva_named_property_in_instance;
#[path = "misc/sva_preponed_sampling.rs"]
mod sva_preponed_sampling;
#[path = "misc/timescale.rs"]
mod timescale;
#[path = "misc/unpacked_struct_in_instance.rs"]
mod unpacked_struct_in_instance;
#[path = "misc/unsized_literal_keeps_its_digits.rs"]
mod unsized_literal_keeps_its_digits;
#[path = "misc/void_cast_operand.rs"]
mod void_cast_operand;
#[path = "misc/warm_cache_diag_replay.rs"]
mod warm_cache_diag_replay;
#[path = "misc/wildcard_import_conflict.rs"]
mod wildcard_import_conflict;
#[path = "misc/writemem_data_lines.rs"]
mod writemem_data_lines;
#[path = "misc/x_warn_switch.rs"]
mod x_warn_switch;
#[path = "misc/xselect_and_concat_flatten.rs"]
mod xselect_and_concat_flatten;

#[path = "misc/array_elem_fast_write.rs"]
mod array_elem_fast_write;
#[path = "misc/array_elem_indexed_part_select_target.rs"]
mod array_elem_indexed_part_select_target;
#[path = "misc/array_element_semantics.rs"]
mod array_element_semantics;
#[path = "misc/audit_round45_finds.rs"]
mod audit_round45_finds;
#[path = "misc/class_collection_storage.rs"]
mod class_collection_storage;
#[path = "misc/class_queue_locators.rs"]
mod class_queue_locators;
#[path = "misc/cli_compat_args.rs"]
mod cli_compat_args;
#[path = "misc/compat_defaults.rs"]
mod compat_defaults;
#[path = "misc/cross_checked_constructs.rs"]
mod cross_checked_constructs;
#[path = "misc/dead_giant_declaration_elision.rs"]
mod dead_giant_declaration_elision;
#[path = "misc/diagnostic_locations.rs"]
mod diagnostic_locations;
#[path = "misc/elaboration_shape_fixes.rs"]
mod elaboration_shape_fixes;
#[path = "misc/env_var_registry.rs"]
mod env_var_registry;
#[path = "misc/exit_codes.rs"]
mod exit_codes;
#[path = "misc/force_through_scalar_buffer.rs"]
mod force_through_scalar_buffer;
#[path = "misc/fresh_audit_finds.rs"]
mod fresh_audit_finds;
#[path = "misc/hier_force_holds_against_drivers.rs"]
mod hier_force_holds_against_drivers;
#[path = "misc/hier_iface_task_suspension.rs"]
mod hier_iface_task_suspension;
#[path = "misc/hier_port_drive_and_collision.rs"]
mod hier_port_drive_and_collision;
#[path = "misc/indexed_event_roundtrip.rs"]
mod indexed_event_roundtrip;
#[path = "misc/loop_body_inlines_pure_call.rs"]
mod loop_body_inlines_pure_call;
#[path = "misc/loopvar_collision_child_leaf.rs"]
mod loopvar_collision_child_leaf;
#[path = "misc/lrm_audit_force_net_select.rs"]
mod lrm_audit_force_net_select;
#[path = "misc/macro_directive_prefix_names.rs"]
mod macro_directive_prefix_names;
#[path = "misc/nested_struct_string_member_display.rs"]
mod nested_struct_string_member_display;
#[path = "misc/nettype_net_in_submodule.rs"]
mod nettype_net_in_submodule;
#[path = "misc/package_const_fn_params.rs"]
mod package_const_fn_params;
#[path = "misc/package_property_assertions.rs"]
mod package_property_assertions;
#[path = "misc/packed_mem_nba_region.rs"]
mod packed_mem_nba_region;
#[path = "misc/pragma_protect_begin.rs"]
mod pragma_protect_begin;
#[path = "misc/pragma_protect_keywords.rs"]
mod pragma_protect_keywords;
#[path = "misc/preprocessor_directives.rs"]
mod preprocessor_directives;
#[path = "misc/process_status_name.rs"]
mod process_status_name;
#[path = "misc/pure_fn_loops_compiled.rs"]
mod pure_fn_loops_compiled;
#[path = "misc/q_exam_longest_wait.rs"]
mod q_exam_longest_wait;
#[path = "misc/queue_ref_formal_shadowing.rs"]
mod queue_ref_formal_shadowing;
#[path = "misc/ref_formal_actual_storage.rs"]
mod ref_formal_actual_storage;
#[path = "misc/ref_formal_struct_union_elements.rs"]
mod ref_formal_struct_union_elements;
#[path = "misc/rare_constraint_branches.rs"]
mod rare_constraint_branches;
#[path = "misc/recursive_function_in_continuous_assign.rs"]
mod recursive_function_in_continuous_assign;
#[path = "misc/ref_args_alias.rs"]
mod ref_args_alias;
#[path = "misc/ref_struct_queue_and_local_shadow.rs"]
mod ref_struct_queue_and_local_shadow;
#[path = "misc/sched_trace_orders_a_time_slot.rs"]
mod sched_trace_orders_a_time_slot;
#[path = "misc/severity_exit_status.rs"]
mod severity_exit_status;
#[path = "misc/sigterm_ends_stuck_runs.rs"]
mod sigterm_ends_stuck_runs;
#[path = "misc/static_local_scope_isolation.rs"]
mod static_local_scope_isolation;
#[path = "misc/stdout_flush_at_sim_finish.rs"]
mod stdout_flush_at_sim_finish;
#[path = "misc/struct_local_declinit_copy.rs"]
mod struct_local_declinit_copy;
#[path = "misc/symbol_clash_checks.rs"]
mod symbol_clash_checks;
#[path = "misc/trireg_charge_and_g_audit.rs"]
mod trireg_charge_and_g_audit;
#[path = "misc/two_state_delayed_nba.rs"]
mod two_state_delayed_nba;
#[path = "misc/two_state_island_coverage.rs"]
mod two_state_island_coverage;
#[path = "misc/two_state_lowering_shapes.rs"]
mod two_state_lowering_shapes;
#[path = "misc/two_state_nba_x_select.rs"]
mod two_state_nba_x_select;
#[path = "misc/two_state_wide_reduction.rs"]
mod two_state_wide_reduction;
#[path = "misc/two_state_x_const_abort.rs"]
mod two_state_x_const_abort;
#[path = "misc/udn_resolver_compiled.rs"]
mod udn_resolver_compiled;
#[path = "misc/udn_struct_fast.rs"]
mod udn_struct_fast;
#[path = "misc/undeclared_in_subroutines.rs"]
mod undeclared_in_subroutines;
#[path = "misc/uninstantiated_module_params.rs"]
mod uninstantiated_module_params;
#[path = "misc/virtual_array_names.rs"]
mod virtual_array_names;
#[path = "misc/while_continue_final_iter.rs"]
mod while_continue_final_iter;
#[path = "misc/x_propagation_assertions.rs"]
mod x_propagation_assertions;
#[path = "misc/zero_width_select_unselected_generate.rs"]
mod zero_width_select_unselected_generate;
#[path = "misc/let_declaration_scopes.rs"]
mod let_declaration_scopes;
#[path = "misc/let_mintypmax_delay.rs"]
mod let_mintypmax_delay;
#[path = "misc/constraint_inside_wrap.rs"]
mod constraint_inside_wrap;
#[path = "misc/loop_var_scope_lint.rs"]
mod loop_var_scope_lint;

#[path = "misc/cli_transcript_347.rs"]
mod cli_transcript_347;

#[path = "misc/relaxed_static_initializers_351.rs"]
mod relaxed_static_initializers_351;

#[path = "misc/string_casts_391.rs"]
mod string_casts_391;
#[path = "misc/undefined_macro_recovery.rs"]
mod undefined_macro_recovery;

#[path = "misc/constant_scopes_488.rs"]
mod constant_scopes_488;
#[path = "misc/imported_enum_name_collision.rs"]
mod imported_enum_name_collision;

#[path = "misc/named_block_struct_member.rs"]
mod named_block_struct_member;

#[path = "misc/include_intra_delay_567.rs"]
mod include_intra_delay_567;

#[path = "misc/override_timescale_package_delay_571.rs"]
mod override_timescale_package_delay_571;
#[path = "misc/macro_args_next_line_578.rs"]
mod macro_args_next_line_578;
#[path = "misc/annex_n_random.rs"]
mod annex_n_random;
#[path = "misc/array_pattern_and_monitor_errors.rs"]
mod array_pattern_and_monitor_errors;
#[path = "misc/resetall_after_one_line_module_600.rs"]
mod resetall_after_one_line_module_600;
#[path = "misc/args_file_bare_top_601.rs"]
mod args_file_bare_top_601;
#[path = "misc/macro_formals_multiline_606.rs"]
mod macro_formals_multiline_606;
#[path = "misc/until_with_604.rs"]
mod until_with_604;
#[path = "misc/cover_bin_iff_605.rs"]
mod cover_bin_iff_605;
#[path = "misc/config_declaration_603.rs"]
mod config_declaration_603;
#[path = "misc/sva_delay_count_609.rs"]
mod sva_delay_count_609;
#[path = "misc/cover_bin_with_611.rs"]
mod cover_bin_with_611;
#[path = "misc/restrict_property_614.rs"]
mod restrict_property_614;
#[path = "misc/sva_local_array_618.rs"]
mod sva_local_array_618;
#[path = "misc/macro_usage_before_paste_616.rs"]
mod macro_usage_before_paste_616;
#[path = "misc/undef_followed_by_text_619.rs"]
mod undef_followed_by_text_619;
#[path = "misc/opt_in_relaxations.rs"]
mod opt_in_relaxations;
#[path = "misc/parser_gaps_651_658.rs"]
mod parser_gaps_651_658;
#[path = "misc/macro_empty_actual.rs"]
mod macro_empty_actual;
#[path = "misc/package_ref_signature.rs"]
mod package_ref_signature;
#[path = "misc/always_star_spacing.rs"]
mod always_star_spacing;
#[path = "misc/artifact_with_sources_738.rs"]
mod artifact_with_sources_738;
#[path = "misc/checkpoint_save_restore.rs"]
mod checkpoint_save_restore;
#[path = "misc/checkpoint_forked_process_bodies.rs"]
mod checkpoint_forked_process_bodies;
#[path = "misc/checkpoint_jit_display.rs"]
mod checkpoint_jit_display;

#[path = "misc/block_local_array_for_loop.rs"]
mod block_local_array_for_loop;
#[path = "misc/array_formal_element_types.rs"]
mod array_formal_element_types;

#[path = "misc/struct_resolver_scalarized.rs"]
mod struct_resolver_scalarized;

#[path = "misc/packed_comb_cache_844.rs"]
mod packed_comb_cache_844;
#[path = "misc/prepared_scope_memory_721.rs"]
mod prepared_scope_memory_721;

#[path = "misc/read_before_decl_819.rs"]
mod read_before_decl_819;
#[path = "misc/relaxed_declaration_order.rs"]
mod relaxed_declaration_order;

#[path = "misc/nonvhdl_issue_regressions.rs"]
mod nonvhdl_issue_regressions;

#[path = "misc/import_sized_dimension_895.rs"]
mod import_sized_dimension_895;
#[path = "misc/macro_actual_count_888.rs"]
mod macro_actual_count_888;
#[path = "misc/typed_localparam_dimension_894.rs"]
mod typed_localparam_dimension_894;
#[path = "misc/review_class_param_undeclared_888.rs"]
mod review_class_param_undeclared_888;
#[path = "misc/preprocessor_closed_pipe.rs"]
mod preprocessor_closed_pipe;
#[path = "misc/review_interconnect_element_types.rs"]
mod review_interconnect_element_types;

#[path = "misc/cli_worker_stack_1055.rs"]
mod cli_worker_stack_1055;

#[path = "misc/cli_address_space.rs"]
mod cli_address_space;

#[path = "misc/prepared_cache_driven_init.rs"]
mod prepared_cache_driven_init;
#[path = "misc/urandom_seed_input_1058.rs"]
mod urandom_seed_input_1058;
#[path = "misc/oom_trace.rs"]
mod oom_trace;
#[path = "misc/scope_randomize_without_std.rs"]
mod scope_randomize_without_std;
#[path = "misc/interconnect_array_drivers_1098.rs"]
mod interconnect_array_drivers_1098;
#[path = "misc/signed_array_cells.rs"]
mod signed_array_cells;
#[path = "misc/replication_signedness_1095.rs"]
mod replication_signedness_1095;
#[path = "misc/localparam_self_determined_1143.rs"]
mod localparam_self_determined_1143;
#[path = "misc/comb_timescale.rs"]
mod comb_timescale;
#[path = "misc/comb_batch_branches_1284.rs"]
mod comb_batch_branches_1284;

#[path = "misc/declaration_order_snapshots.rs"]
mod declaration_order_snapshots;

#[path = "misc/shared_procedural_bodies.rs"]
mod shared_procedural_bodies;
#[path = "misc/deferred_assertion_counts.rs"]
mod deferred_assertion_counts;

#[path = "misc/stringify_macro_chain.rs"]
mod stringify_macro_chain;

#[path = "misc/default_nettype_1635.rs"]
mod default_nettype_1635;

#[path = "misc/ferror_status.rs"]
mod ferror_status;

#[path = "misc/power_negative_exp.rs"]
mod power_negative_exp;
#[path = "misc/string_line_cont.rs"]
mod string_line_cont;

#[path = "misc/string_line_cont_macros.rs"]
mod string_line_cont_macros;

#[path = "misc/ifdef_boolean_expr_1758.rs"]
mod ifdef_boolean_expr_1758;

#[path = "misc/batch21_standalone_fixes.rs"]
mod batch21_standalone_fixes;

#[path = "misc/batch22_core_and_sva_fixes.rs"]
mod batch22_core_and_sva_fixes;

#[path = "misc/process_await_and_suspend.rs"]
mod process_await_and_suspend;

#[path = "misc/process_illegal_new_and_extends.rs"]
mod process_illegal_new_and_extends;

#[path = "misc/fork_scale_perf.rs"]
mod fork_scale_perf;

#[path = "misc/proc_fsm_general_initial.rs"]
mod proc_fsm_general_initial;

#[path = "misc/sreadmem_strings.rs"]
mod sreadmem_strings;

#[path = "misc/timing_scope_issue_regressions.rs"]
mod timing_scope_issue_regressions;
#[path = "misc/part_select_cast_bounds_lhs.rs"]
mod part_select_cast_bounds_lhs;

#[path = "misc/elided_port_task_local_no_warning.rs"]
mod elided_port_task_local_no_warning;

#[path = "misc/percent_t_default_units.rs"]
mod percent_t_default_units;
#[path = "misc/sdf_receiver_bits_hdl_delay.rs"]
mod sdf_receiver_bits_hdl_delay;
#[path = "misc/continuous_assign_time_scope.rs"]
mod continuous_assign_time_scope;
#[path = "misc/release_member_of_packed_element.rs"]
mod release_member_of_packed_element;
#[path = "misc/lifetime_virtual_interface.rs"]
mod lifetime_virtual_interface;
#[path = "misc/loop_const_range_store_compiled.rs"]
mod loop_const_range_store_compiled;

#[path = "misc/non_ascii_source.rs"]
mod non_ascii_source;

#[path = "misc/unrolled_loop_after_jump.rs"]
mod unrolled_loop_after_jump;

#[path = "misc/scope_and_array_regressions.rs"]
mod scope_and_array_regressions;

#[path = "misc/comb_qualified_branches.rs"]
mod comb_qualified_branches;

#[path = "misc/vhdl_opt_in.rs"]
mod vhdl_opt_in;
