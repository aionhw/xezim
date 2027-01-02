//! Integration-test group: misc.

mod control_socket;
mod always_process_identity;
mod elab_system_tasks;
mod process_kill_finished;
mod process_state_enum;
mod always_timing_lint_forms;
mod language_and_upf_regressions;
mod batch20_standalone_fixes;
mod stop_batch_exit_and_message;
mod cache_scope_regressions;
mod bits_of_array_query_width;
mod non_ansi_output_port_initializer;
mod ansi_net_port_procedural_assign;
mod argument_binding;
mod artifact_compression_modes;
mod assign_z_passthrough;
mod assignment_compatibility;
mod assignment_pattern_counts;
mod assoc_class_new_stores_instance;
mod audit_round46_finds;
mod audit_sibling_fixes;
mod automatic_and_procedural_assign;
mod bare_method_call_returns;
mod bare_randomize_solver;
mod base1_packed_index;
mod begin_keywords_noconfig;
mod bind_upward_refs;
mod blocking_task_call;
mod broken_pipe_exit_status;
mod c910_create_en_cont_assign;
mod c910_create_en_full_path;
mod case_default_arm;
mod case_constant_labels;
mod casez_signed_narrow_selector;
mod chained_member_access;
mod child_decl_init_and_wide_rand;
mod cli_files;
mod cli_max_time_units;
mod cli_version;
mod max_time_end_time;
mod command_file_runtime_argv;
mod clocked_loop_case_nest_compiled;
mod code_coverage;
mod macro_argument_escapes;
mod extended_vcd;
mod condition_coverage;
mod expression_coverage;
mod fsm_coverage;
mod ucis_export;
mod comb_regvar_loop_fallback;
mod compiled_delayed_nba;
#[cfg(feature = "jit")]
mod jit_real_blocks;
mod compiled_real_conversions;
mod compiled_realtime_expr;
mod compiled_timed_loop;
mod compiled_write_path_gates;
mod compliance_tests;
mod const_chain_fold;
mod constant_expression_contexts;
mod constraint_issue_regressions;
mod constraint_select_regressions;
mod cont_assign_rhs_undeclared;
mod cov_assertion_basic;
mod cover_sequence;
mod coverage_db;
mod defparam_local_targets;
mod delay_precision;
mod dep_reg_entry_synth;
mod deposit_task;
mod disable_task_inside_foreach;
mod duplicate_decl_locations;
mod elaboration_runaway_guards;
mod escaped_identifier_matches_nonescaped;
mod event_argument;
mod flop_rearm;
mod interpreter_loop_limits;
mod for_loop_var_declaration;
mod force_assign_override_restore;
mod force_release_semantics;
mod force_select_of_element_member;
mod force_variable_part;
mod foreach_loop_variable_count;
mod forever_break_continue;
mod function_return_bit_select;
mod gate_terminal_counts;
mod generate_block_name_clash;
mod generate_item_restrictions;
mod generate_loop_genvar;
mod generate_region_contents;
mod generate_scope_param_sized_array;
mod iface_functions_and_vif_locals;
mod ifu_ibuf_casez_dispatch_c910;
mod ifu_ibuf_create_ptr_rotate;
mod ifu_ibuf_entry_pop_c910;
mod ifu_precode_c910_pc710;
mod implicit_scalar_formals;
mod implicit_static_diagnostic;
mod include_path_from_function_macro;
mod init_reg_seed;
mod inlined_call_caller_loop_constant;
mod inspect_types;
mod integral_time;
mod review_exact_time_reads;
mod interconnect_and_var_ports;
mod issue30_runner;
mod issue_cases_runner;
mod ivtest_ce_cluster;
mod ivtest_misc_cluster;
mod ivtest_round55_pins;
mod ivtest_tail2_cluster;
mod ivtest_tail_cluster;
mod language_mode;
mod library_flags;
mod local_name_geometry_leak_916;
mod local_shadow_select;
mod log_redirect;
mod lrm_audit2_runner;
mod lrm_audit3_runner;
mod lrm_audit_runner;
mod lrm_clause10_patterns;
mod lrm_clause11_operators;
mod lrm_clause13_subroutines;
mod lrm_pattern_matching;
mod macro_default_after_string_actual;
mod mailbox_method_blocking;
mod method_call_chaining;
mod min_typ_max_delays;
mod monitor_on_change;
mod monitor_large_array_perf;
mod monitor_percent_m_scope;
mod named_block_hierarchical_name;
mod nba_array_read_x_index;
mod negative_lsb_range_select;
mod net_class_data_type;
mod net_declaration_delay;
mod net_dynamic_array;
mod nonansi_function_args;
mod nonansi_ranged_subroutine_port;
mod nonzero_lsb_indexed_part_select;
mod obj_assocd_event_disable_fork;
mod operators_11_select_reduce;
mod override_timescale;
mod package_exports;
mod package_qualified_access_in_subroutine;
mod package_reexport_explicit_import;
mod package_scope_and_call_kind;
mod packed_mem_arena;
mod param_class_cast_type_args;
mod param_pair_this_type_cast;
mod parameter_override_legality;
mod parameter_port_keyword;
mod parameter_value_references;
mod parser_gaps2;
mod parser_stmt_gaps;
mod part_force_on_variable_storage;
mod part_select_constant_bounds;
mod part_select_negative_bound_compiled;
mod placeholder_parameter_replication;
mod port_conn_width_after_index;
mod port_width_mismatch_explains;
mod readmem_associative_array;
mod readmem_hierarchical_target;
mod readmem_multidim;
mod real_call_bytecode;
mod reduce_loop_unroll;
mod repeat_real_count;
mod replication_and_cast_operands;
mod runtime_error_exit_status;
mod select_depth;
mod select_semantics_11_5_1;
mod sens_check_reruns;
mod shadow_name_matrix;
mod simulation_version_banner;
mod spec_static_and_pkg_queue;
mod struct_member_unselected_generate;
mod struct_members_and_constant_targets;
mod subroutine_body_port_packed_user_type;
mod subroutine_port_redeclaration;
mod subroutine_port_type;
mod subroutine_range_identifiers;
mod svtb_suite;
mod system_task_value;
mod time0_x_defaults;
mod unelaborated_top_port_connections;
mod unnamed_block_end_label;
mod unsized_decimal_wrap_warning;
mod uvm_agent_active_config;
mod uvm_dir_env;
mod uvm_dpi_builtins;
mod value_trace;
mod wide_change_masks;
// The AOT backend only exists in --features jit builds; without it the
// binary ignores XEZIM_AOT and the coverage assertion can never hold.
mod aligned_lane_coalescing;
#[cfg(feature = "jit")]
mod aot_native_paths;
mod assoc_dotted_key;
mod call_returned_handle_assoc;
mod edge_and_delay_select_fixes;
mod edge_task_call_process;
mod factory_register_reentrant;
mod fallback_carried_locals;
mod new_ctor_vs_shallow_copy;
mod packed_elem_fn_inline;
mod param_dim_array_nba;
mod pattern_replication_and_extends_args;
mod proc_fsm;
mod program_block_reactive;
mod property_bare_new_initializer;
mod property_new_initializer;
mod prtest_runner;
mod randcase_randsequence_weights;
mod randsequence_join_recursion;
mod random_stability;
mod reg3456_pure_sv;
mod reg4712_visitor_traversal;
mod region_fusion;
mod repeat_blocking_call;
mod replicate_and_pattern;
mod resource_pool_fixes;
mod narrow_signed_index;
mod sanity_tests;
mod sim_tests;
mod single_eval;
mod size_test;
mod spec_canonical_keying;
mod specparam_in_parameter_init;
mod static_collection_per_spec;
mod static_init_sysfuncs;
mod static_local_per_spec;
mod static_local_select_write;
mod static_method_via_handle;
mod static_property_access;
mod stress_tests;
mod struct_arrays_and_interface_members;
mod super_method_dispatch;
mod sv2023_compliance_runner;
mod sv_compliance_runner;
mod sv_logic_implication;
mod sva_action_firing;
mod sva_named_property_in_instance;
mod sva_preponed_sampling;
mod sva_sampled_queue_delete;
mod timescale;
mod unpacked_struct_in_instance;
mod unsized_literal_keeps_its_digits;
mod void_cast_operand;
mod warm_cache_diag_replay;
mod wildcard_import_conflict;
mod writemem_data_lines;
mod x_warn_switch;
mod xselect_and_concat_flatten;

mod array_elem_fast_write;
mod array_elem_indexed_part_select_target;
mod array_element_semantics;
mod audit_round45_finds;
mod class_collection_storage;
mod class_queue_locators;
mod cli_compat_args;
mod compat_defaults;
mod cross_checked_constructs;
mod dead_giant_declaration_elision;
mod diagnostic_locations;
mod elaboration_shape_fixes;
mod env_var_registry;
mod exit_codes;
mod force_through_scalar_buffer;
mod fresh_audit_finds;
mod hier_force_holds_against_drivers;
mod hier_iface_task_suspension;
mod hier_port_drive_and_collision;
mod indexed_event_roundtrip;
mod loop_body_inlines_pure_call;
mod loopvar_collision_child_leaf;
mod lrm_audit_force_net_select;
mod macro_directive_prefix_names;
mod nested_struct_string_member_display;
mod nettype_net_in_submodule;
mod package_const_fn_params;
mod package_property_assertions;
mod packed_mem_nba_region;
mod pragma_protect_begin;
mod pragma_protect_keywords;
mod preprocessor_directives;
mod process_status_name;
mod pure_fn_loops_compiled;
mod q_exam_longest_wait;
mod queue_ref_formal_shadowing;
mod ref_formal_actual_storage;
mod ref_formal_struct_union_elements;
mod rare_constraint_branches;
mod recursive_function_in_continuous_assign;
mod ref_args_alias;
mod ref_struct_queue_and_local_shadow;
mod sched_trace_orders_a_time_slot;
mod severity_exit_status;
mod sigterm_ends_stuck_runs;
mod static_local_scope_isolation;
mod stdout_flush_at_sim_finish;
mod struct_local_declinit_copy;
mod symbol_clash_checks;
mod trireg_charge_and_g_audit;
mod two_state_delayed_nba;
mod two_state_island_coverage;
mod two_state_lowering_shapes;
mod two_state_nba_x_select;
mod two_state_wide_reduction;
mod two_state_x_const_abort;
mod udn_resolver_compiled;
mod udn_struct_fast;
mod undeclared_in_subroutines;
mod uninstantiated_module_params;
mod virtual_array_names;
mod while_continue_final_iter;
mod x_propagation_assertions;
mod zero_width_select_unselected_generate;
mod let_declaration_scopes;
mod let_mintypmax_delay;
mod constraint_inside_wrap;
mod loop_var_scope_lint;

mod cli_transcript_347;

mod relaxed_static_initializers_351;

mod string_casts_391;
mod undefined_macro_recovery;

mod constant_scopes_488;
mod imported_enum_name_collision;

mod named_block_struct_member;

mod include_intra_delay_567;

mod override_timescale_package_delay_571;
mod macro_args_next_line_578;
mod annex_n_random;
mod array_pattern_and_monitor_errors;
mod resetall_after_one_line_module_600;
mod args_file_bare_top_601;
mod macro_formals_multiline_606;
mod until_with_604;
mod cover_bin_iff_605;
mod config_declaration_603;
mod sva_delay_count_609;
mod cover_bin_with_611;
mod restrict_property_614;
mod sva_local_array_618;
mod macro_usage_before_paste_616;
mod undef_followed_by_text_619;
mod opt_in_relaxations;
mod parser_gaps_651_658;
mod macro_empty_actual;
mod package_ref_signature;
mod always_star_spacing;
mod artifact_with_sources_738;
mod checkpoint_save_restore;
mod checkpoint_forked_process_bodies;
mod checkpoint_jit_display;

mod block_local_array_for_loop;
mod case_matches_first_match;
mod array_formal_element_types;

mod struct_resolver_scalarized;

mod packed_comb_cache_844;
mod prepared_scope_memory_721;

mod read_before_decl_819;
mod relaxed_declaration_order;

mod nonvhdl_issue_regressions;

mod import_sized_dimension_895;
mod macro_actual_count_888;
mod typed_localparam_dimension_894;
mod review_class_param_undeclared_888;
mod preprocessor_closed_pipe;
mod review_interconnect_element_types;

mod cli_worker_stack_1055;

mod cli_address_space;

mod prepared_cache_driven_init;
mod urandom_seed_input_1058;
mod oom_trace;
mod scope_randomize_without_std;
mod interconnect_array_drivers_1098;
mod scanf_end_of_input;
mod signed_array_cells;
mod multidim_variable_index_element_sign;
mod signed_named_packed_array_elements;
mod replication_signedness_1095;
mod localparam_self_determined_1143;
mod comb_timescale;
mod comb_batch_branches_1284;

mod declaration_order_snapshots;

mod shared_procedural_bodies;
mod deferred_assertion_counts;
mod procedural_assertion_flush_disable;
mod deferred_assertion_disable_flush;

mod stringify_macro_chain;

mod default_nettype_1635;

mod ferror_status;
mod fgets_destination_capacity;
mod fseek_positioning;

mod power_negative_exp;
mod string_line_cont;

mod string_line_cont_macros;

mod ifdef_boolean_expr_1758;

mod batch21_standalone_fixes;

mod batch22_core_and_sva_fixes;

mod process_await_and_suspend;

mod process_illegal_new_and_extends;

mod fork_scale_perf;

mod proc_fsm_general_initial;

mod sreadmem_strings;

mod timing_scope_issue_regressions;
mod part_select_cast_bounds_lhs;

mod elided_port_task_local_no_warning;

mod percent_t_default_units;
mod sdf_receiver_bits_hdl_delay;
mod continuous_assign_time_scope;
mod percent_p_of_class_state;
mod release_member_of_packed_element;
mod lifetime_virtual_interface;
mod loop_const_range_store_compiled;

mod non_ascii_source;

mod unrolled_loop_after_jump;

mod scope_and_array_regressions;

mod comb_qualified_branches;

mod vhdl_opt_in;
mod scoped_timescale_wakes;
mod two_state_integer_delay_loop;
mod two_state_negative_const;
mod jit_shared_bodies;
#[cfg(feature = "jit")]
mod jit_signed_select;
mod ts_native_bodies;
mod ts_journaled_arrays;
mod two_state_real;
mod delay_stage_listings;
mod coverage_access;
mod coverage_db_load;
mod pla_tasks;
mod coverage_ignored_transitions;
mod session_files;
mod printtimescale_hierarchical_scope;

mod block_static_loop_locals;
mod dependency_and_scope;
mod semantic_edges;
mod return_variable_default;
mod return_variable_scope;
mod scoped_timing_regressions;
mod readmem_value_checks;
mod fmonitor_multiple_and_closed_write;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
mod scoped_language;

mod semantics;

mod reviewed_elaboration;
