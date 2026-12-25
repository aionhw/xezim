//! Integration-test group: gates.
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

#[path = "gates/assign_pattern_aggregate.rs"]
mod assign_pattern_aggregate;
#[path = "gates/bare_gate_delay_value.rs"]
mod bare_gate_delay_value;
#[path = "gates/const_cont_assign_time0_seed.rs"]
mod const_cont_assign_time0_seed;
#[path = "gates/cont_assign_packed2d_unit_inner.rs"]
mod cont_assign_packed2d_unit_inner;
#[path = "gates/cont_assign_packed_multid_wide_elem.rs"]
mod cont_assign_packed_multid_wide_elem;
#[path = "gates/ctl_mask_gates.rs"]
mod ctl_mask_gates;
#[path = "gates/drive_strength_pull.rs"]
mod drive_strength_pull;
#[path = "gates/dump_formats_agree.rs"]
mod dump_formats_agree;
#[path = "gates/dump_merged_sv.rs"]
mod dump_merged_sv;
#[path = "gates/dump_qualified_parameters.rs"]
mod dump_qualified_parameters;
#[path = "gates/dumpflush.rs"]
mod dumpflush;
#[path = "gates/enum_continuous_delay.rs"]
mod enum_continuous_delay;

#[path = "gates/dumpvars_generate_scope.rs"]
mod dumpvars_generate_scope;
#[path = "gates/dumpvars_repeated_calls.rs"]
mod dumpvars_repeated_calls;
#[path = "gates/dumpvars_cross_top_scope.rs"]
mod dumpvars_cross_top_scope;
#[path = "gates/fn_return_member_inlines.rs"]
mod fn_return_member_inlines;
#[path = "gates/fst_roundtrip.rs"]
mod fst_roundtrip;
#[path = "gates/fst_scope_design_unit.rs"]
mod fst_scope_design_unit;
#[path = "gates/fst_time_table_breakeven.rs"]
mod fst_time_table_breakeven;
#[path = "gates/interrupt_finalizes_dumps.rs"]
mod interrupt_finalizes_dumps;
#[path = "gates/interrupt_fst_tail.rs"]
mod interrupt_fst_tail;
#[path = "gates/multi_driver_contention.rs"]
mod multi_driver_contention;
#[path = "gates/nameless_udp_instance.rs"]
mod nameless_udp_instance;
#[path = "gates/net_array_cell_drivers.rs"]
mod net_array_cell_drivers;
#[path = "gates/net_declaration_delay.rs"]
mod net_declaration_delay;
#[path = "gates/zero_rise_gate_net_delay.rs"]
mod zero_rise_gate_net_delay;
#[path = "gates/opt_pass_equivalence.rs"]
mod opt_pass_equivalence;
#[path = "gates/packed_member_nba_compiles.rs"]
mod packed_member_nba_compiles;
#[path = "gates/packed_member_nesting_compiles.rs"]
mod packed_member_nesting_compiles;
#[path = "gates/review_instance_strengths_and_selects.rs"]
mod review_instance_strengths_and_selects;
#[path = "gates/specify_flags.rs"]
mod specify_flags;
#[path = "gates/specify_path_delays.rs"]
mod specify_path_delays;
#[path = "gates/delay_mode_directives.rs"]
mod delay_mode_directives;
#[path = "gates/specify_pulse_control.rs"]
mod specify_pulse_control;
#[path = "gates/streaming_op_compiles.rs"]
mod streaming_op_compiles;
#[path = "gates/submodule_gate_net_delays.rs"]
mod submodule_gate_net_delays;
#[path = "gates/timing_checks_kinds.rs"]
mod timing_checks_kinds;
#[path = "gates/timing_check_condition_x.rs"]
mod timing_check_condition_x;
#[path = "gates/timing_checks_notifier.rs"]
mod timing_checks_notifier;
#[path = "gates/tran_and_implicit_nets.rs"]
mod tran_and_implicit_nets;
#[path = "gates/two_d_array_store_compiles.rs"]
mod two_d_array_store_compiles;
#[path = "gates/udp_instance_delays.rs"]
mod udp_instance_delays;
#[path = "gates/udp_primitives.rs"]
mod udp_primitives;
#[path = "gates/udp_table_entry_shape.rs"]
mod udp_table_entry_shape;
#[path = "gates/vcd_lrm_compliance.rs"]
mod vcd_lrm_compliance;
#[path = "gates/wave_flag_gates_dumping.rs"]
mod wave_flag_gates_dumping;
#[path = "gates/zero_delay_path_edge_ordering.rs"]
mod zero_delay_path_edge_ordering;
#[path = "gates/wave_suppress.rs"]
mod wave_suppress;
#[path = "gates/udp_unnamed_after_delay_579.rs"]
mod udp_unnamed_after_delay_579;
#[path = "gates/udp_delay_forms.rs"]
mod udp_delay_forms;
#[path = "gates/udp_instance_delay_units.rs"]
mod udp_instance_delay_units;

#[path = "gates/udp_adjacent_symbols_841.rs"]
mod udp_adjacent_symbols_841;
#[path = "gates/udp_output_reg_body_868.rs"]
mod udp_output_reg_body_868;

#[path = "gates/driver_transition_delays.rs"]
mod driver_transition_delays;

#[path = "gates/shared_net_driver_stages.rs"]
mod shared_net_driver_stages;
#[path = "gates/vector_continuous_delay.rs"]
mod vector_continuous_delay;
#[path = "gates/review_select_continuous_delay.rs"]
mod review_select_continuous_delay;

#[path = "gates/ascending_udp_port_1201.rs"]
mod ascending_udp_port_1201;
#[path = "gates/udp_initial_state.rs"]
mod udp_initial_state;
#[path = "gates/udp_const_index.rs"]
mod udp_const_index;
#[path = "gates/udp_force_leaf_clock.rs"]
mod udp_force_leaf_clock;
#[path = "gates/udp_instance_array_forms.rs"]
mod udp_instance_array_forms;
#[path = "gates/delayed_slice_ownership_1215.rs"]
mod delayed_slice_ownership_1215;
#[path = "gates/parameter_wave_scope_1213.rs"]
mod parameter_wave_scope_1213;
#[path = "gates/package_param_array_wave_scope_1213.rs"]
mod package_param_array_wave_scope_1213;

#[path = "gates/sdf_escaped_names.rs"]
mod sdf_escaped_names;
#[path = "gates/sdf_annotate_scaling.rs"]
mod sdf_annotate_scaling;
#[path = "gates/sdf_pathpulse.rs"]
mod sdf_pathpulse;
#[path = "gates/sdf_scond_ccond.rs"]
mod sdf_scond_ccond;

#[path = "gates/sdf_nothing_annotated.rs"]
mod sdf_nothing_annotated;

#[path = "gates/sdf_output_reg.rs"]
mod sdf_output_reg;

#[path = "gates/sdf_port_device_netdelay.rs"]
mod sdf_port_device_netdelay;
#[path = "gates/sdf_timing_check_instances.rs"]
mod sdf_timing_check_instances;
#[path = "gates/path_delay_output_reg.rs"]
mod path_delay_output_reg;
#[path = "gates/resistive_mos_strength.rs"]
mod resistive_mos_strength;
#[path = "gates/resistive_tran_strength.rs"]
mod resistive_tran_strength;
#[path = "gates/trireg_charge_decay.rs"]
mod trireg_charge_decay;
#[path = "gates/trireg_charge_strength.rs"]
mod trireg_charge_strength;
#[path = "gates/terminal_const_index.rs"]
mod terminal_const_index;

#[path = "gates/alias_implicit_net.rs"]
mod alias_implicit_net;
#[path = "gates/alias_select_terms.rs"]
mod alias_select_terms;
#[path = "gates/alias_validations.rs"]
mod alias_validations;
#[path = "gates/ch6_udn_interconnect_nets.rs"]
mod ch6_udn_interconnect_nets;
#[path = "gates/strength_display.rs"]
mod strength_display;
