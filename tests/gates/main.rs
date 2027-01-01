//! Integration-test group: gates.

mod assign_pattern_aggregate;
mod bare_gate_delay_value;
mod const_cont_assign_time0_seed;
mod cont_assign_packed2d_unit_inner;
mod cont_assign_packed_multid_wide_elem;
mod ctl_mask_gates;
mod drive_strength_pull;
mod dump_formats_agree;
mod dump_merged_sv;
mod dump_qualified_parameters;
mod dumpflush;
mod enum_continuous_delay;

mod dumpvars_generate_scope;
mod dumpvars_repeated_calls;
mod dumpvars_cross_top_scope;
mod fn_return_member_inlines;
mod fst_roundtrip;
mod fst_scope_design_unit;
mod fst_time_table_breakeven;
mod interrupt_finalizes_dumps;
mod interrupt_fst_tail;
mod multi_driver_contention;
mod nameless_udp_instance;
mod net_array_cell_drivers;
mod net_declaration_delay;
mod zero_rise_gate_net_delay;
mod opt_pass_equivalence;
mod packed_member_nba_compiles;
mod packed_member_nesting_compiles;
mod review_instance_strengths_and_selects;
mod udp_terminal_expressions;
mod specify_flags;
mod specify_path_delays;
mod delay_mode_directives;
mod specify_pulse_control;
mod streaming_op_compiles;
mod submodule_gate_net_delays;
mod timing_checks_kinds;
mod timing_check_condition_x;
mod timing_checks_notifier;
mod tran_and_implicit_nets;
mod two_d_array_store_compiles;
mod udp_instance_delays;
mod udp_primitives;
mod udp_table_entry_shape;
mod vcd_lrm_compliance;
mod wave_flag_gates_dumping;
mod zero_delay_path_edge_ordering;
mod wave_suppress;
mod udp_unnamed_after_delay_579;
mod udp_delay_forms;
mod udp_instance_delay_units;

mod udp_adjacent_symbols_841;
mod udp_output_reg_body_868;

mod driver_transition_delays;

mod shared_net_driver_stages;
mod vector_continuous_delay;
mod review_select_continuous_delay;

mod ascending_udp_port_1201;
mod udp_initial_state;
mod udp_const_index;
mod udp_force_leaf_clock;
mod udp_instance_array_forms;
mod delayed_slice_ownership_1215;
mod parameter_wave_scope_1213;
mod package_param_array_wave_scope_1213;

mod sdf_escaped_names;
mod sdf_annotate_scaling;
mod sdf_pathpulse;
mod sdf_scond_ccond;

mod sdf_nothing_annotated;

mod sdf_output_reg;
mod path_condition_terms;
mod specify_shared_cells;

mod sdf_hierarchical_port_aliases;
mod sdf_net_delay_drivers;
mod sdf_port_device_netdelay;
mod sdf_timing_check_instances;
mod path_delay_output_reg;
mod resistive_mos_strength;
mod resistive_tran_strength;
mod specify_logic_output_path;
mod trireg_charge_decay;
mod trireg_charge_strength;
mod terminal_const_index;

mod alias_implicit_net;
mod alias_select_terms;
mod alias_validations;
mod ch6_udn_interconnect_nets;
mod strength_display;
mod skew_check_conditions;
mod negative_timing_checks;
mod path_delay_bit_drivers;
mod path_and_distributed_delays;
mod pass_switch_array_slices;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
