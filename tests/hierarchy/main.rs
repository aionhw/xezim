//! Integration-test group: hierarchy.

mod absolute_path_writes_in_subroutines;
mod array_of_module_instances;
mod bind_audit;
mod bind_directive_basic;
mod bound_instance_scope_args;
mod bind_static_init_syscall_scope;
mod bind_in_module;
mod bind_into_interface;
mod bind_path_through_library_module;
mod bind_through_nested_part_select;
mod bind_upward_refs;
mod block_subroutines_take_time_and_clocking_from_their_instance;
mod c910_scoped_cont_assign;
mod class_method_hier_subroutine_calls;
mod colliding_actual_child_body;
mod constant_inside_generate;
mod default_nettype_inferred_ports;
mod defparam_upward_paths;
mod disable_targets;
mod downward_hier_refs_in_siblings;
mod downward_write_with_live_objects;
mod dump_merged_sv_adopted_primary;
mod dump_merged_sv_library_dedup;
mod dump_merged_sv_top_pruning;
mod duplicate_package_definition;
mod duplicate_definition_warning;
mod expression_port_actuals;
mod final_blocks_hierarchy;
mod flat_actual_struct_port;
mod foreach_in_inlined_child;
mod foreach_over_submodule_array;
mod gated_clk_cell_by_body;
mod genblk_dotted_ref_nettype_none;
mod genblk_cont_assign;
mod generate_block_data_hiding;
mod generate_block_data_scopes;
mod generate_block_hiding;
mod generate_block_positions;
mod generate_block_subroutine_scopes;
mod generate_block_subroutines;
mod generate_block_type_scopes;
mod generate_genvar_substitution;
mod generate_label_hier_roots;
mod generate_rename_by_binding;
mod generate_scope_names;
mod generate_scope_tree;
mod generate_scope_subroutine_calls;
mod generic_interface_ports;
mod ifu_ibuf_32_instances_c910;
mod implicit_net_gate_port;
mod implicit_net_name_collision;
mod implicit_net_submodule;
mod imported_name_hier_ref;
mod inout_concat_port_selects;
mod inout_port_default;
mod instance_var_init_signedness;
mod interface_array_element_ports;
mod interface_array_whole_ports;
mod lookup_keeps_scope;
mod interface_default_clocking;
mod interface_exported_tasks;
mod interface_forkjoin_disable;
mod interface_forkjoin_tasks;
mod ivtest_port_cluster;
mod local_method_static_binding;
mod member_access_roots;
mod mixed_port_connections;
mod module_class_bare_names;
mod module_timescale_cli;
mod multi_instance_scope;
mod multi_top_paths;
mod multiple_top_modules;
mod nested_cross_module_call;
mod nested_interface_struct_ports;
mod nested_member_in_instance;
mod nonansi_port_completion;
mod nonansi_port_declarations;
mod nonansi_port_expressions;
mod nonansi_port_redeclaration;
mod nonansi_ports_and_vif_accessors;
mod nonansi_struct_port_member_select;
mod nonansi_wildcard_placeholders;
mod nonzero_lsb_port_select;
mod null_ports_lib_defines_nowarn;
mod omitted_port_warning;
mod review_omitted_port_warning;
mod own_name_after_hierarchical_reference;
mod package_scoped_vars_and_methods;
mod packed_port_formal_type;
mod packed_port_offset_select;
mod packed_record_output_chain;
mod param_typedef_instance_isolation;
mod parameter_override_identifiers;
mod parenless_task_enables;
mod pct_m_block_scope;
mod percent_m_declaring_scope;
mod percent_m_module_init_scope;
mod percent_m_scope;
mod pkg_subroutines_and_unit_scope;
mod port_actual_legality;
mod port_actual_packed_shape;
mod port_default_child_scope;
mod port_net_driven_from_inside;
mod port_net_pull_resolution;
mod prepared_body_key;
mod repro_import;
mod resource_pool_scope_lookup;
mod review_block_array_queries;
mod review_block_implicit_nets;
mod review_disable_block_paths;
mod review_disable_nested_block_paths;
mod review_generate_struct_arrays;
mod review_generate_typedef_in_instance;
mod review_implicit_net_scope;
mod review_unit_names_in_blocks;
mod same_name_port_hop;
mod signed_literal_port_actuals;
mod review_port_assignment_conversion;
mod submodule_array_element_assigns;
mod submodule_net_array_shapes;
mod submodule_two_dim_array_element;
mod t_bound_generic_value_param_argument;
mod t_bound_member_collection_registration;
mod t_bound_queue_member_storage;
mod t_bound_queue_value_param_chain;
mod t_nested_value_param_in_type_arg;
mod t_no_parens_static_method;
mod typedef_array_ports_in_children;
mod undeclared_names_by_binding;
mod undefined_call_in_instance;
mod undriven_implicit_output_is_z;
mod unpacked_port_param_slice;
mod unpacked_struct_port;
mod unresolved_hier_refs;
mod upward_subroutine_calls;
mod vif_arrays_and_null_default;
mod vif_clocking_in_methods;
mod vif_hierarchical_instance_path;
mod vif_in_subroutines;
mod vif_typedef_null_default;
mod wildcard_import_shadow;
mod wildcard_to_implicit_nets;

mod nested_modules_and_zpad;

mod bind_grid_module_name_refs;
mod bind_with_parameters;
mod formal_shadows_instance_signal;
mod iface_port_params;
mod inlined_interface_array_member_refs;
mod instance_block_locals_shadow_module_names;
mod instance_clocking_block_event;
mod instance_collections_resolve_by_scope;
mod instance_loop_local_shadows_module_var;
mod instance_task_in_forever_loop;
mod interface_port_inside;
mod interface_same_name_drive_1123;

mod explicit_dollar_root_read_1124;
mod interface_task_lexical_scope;
mod library_dir_on_demand;
mod library_file_macro_carry;
mod library_file_macros;
mod library_file_shared_guarded_header;
mod library_file_latin1;
mod library_module_colliding_package_typedef;
mod library_forward_typedef_imports;
mod library_unit_import_colliding_package;
mod lrm_package_variable_scoping;
mod lrm_audit_time0_port_event;
mod modport_expression_ports;
mod modport_shape_battery;
mod multi_top_typedef_packed_dims;
mod nonansi_modport_port_decl;
mod ref_formal_same_name;
mod single_element_instance_array;
mod unit_scope_library_subroutine;
mod unobserved_port_elision;
mod vif_packed_array_elem_nba;
mod named_block_hier_names;

mod instance_array_342;

#[path = "positional_ports_358.rs"]
mod next_twelve_positional_ports_358;

#[path = "generate_names_380.rs"]
mod next_rest_generate_names_380;

mod package_virtual_interfaces;

mod vif_associative_bindings;
mod vif_hierarchical_variable;

mod vif_returned_receivers;

mod vif_specialized_collections;

mod vif_null_binding_copies;

mod bind_generate_paths;

mod signed_generate_instances;

mod vif_sibling_regressions;

mod bind_sibling_regressions;

mod vif_sibling_neighbors;

mod bind_sibling_neighbors;

mod interface_static_initializers;

mod bare_bind_targets;

mod pr_core_followups;

mod interface_array_slices;

mod static_vif_specialization_audit;

mod static_vif_scope_audit;

mod interface_port_hierarchy;

mod package_array_params;

mod vif_defaults_469;

mod static_init_dependency_order;
mod review_static_init_dependencies;
mod descending_array_port_inside_instance_keeps_index;

mod port_fill_literal_width;

mod upward_module_name_actual_561;

mod upward_name_resolution_890;

mod nested_iface_write_after_sync_568;

mod vif_nested_instance_570;

mod nonansi_child_port_width_572;

mod clocking_unpacked_array_input;
mod clock_read_as_data_gating;
mod nested_iface_vif_612;
mod own_definition_name_assign_target;

mod generate_nested_instance_port;

mod prepared_body_shared_across_ancestors;

mod param_port_actual_no_implicit_net;
mod enum_label_port_actual_no_implicit_net;

mod generate_region_parameter_override;

mod param_override_lists;

mod static_memory_member_paths;

mod issue721_callable_body_sharing;
mod issue721_prepared_process_ownership;

mod module_local_names;

mod indexed_scope_cont_assign;

mod indexed_scope_edge_sensitivity;

mod review_indexed_scope_selects;

mod time0_port_edge;

mod child_constant_checks_893;
mod child_constant_package_scope_721;
mod const_fn_imported_param_actual;
mod const_function_instance_scope_721;
mod declared_type_sharing_721;

mod generate_rename_scope;

mod generate_array_localparam;
mod generate_localparam_packed_pattern;
mod generate_genvar_local_width;

mod instance_array_struct_ports;

mod struct_member_actuals;

mod package_header_shadow_995;

mod generate_child_label_refs;
mod review_tri_port_net_types;
mod modport_qualified_access;
mod defparam_targets_core_199;
mod bind_instance_lists_core_200;
mod bind_instance_names_core_201;
mod instance_struct_members_root_1046;
mod root_member_after_element_select;
mod root_select_before_last_select;
mod shared_net_initializer_targets;
mod negative_genvar_cached;
mod unit_storage_one_object_721;
mod unit_storage_shared_bodies_721;
mod net_alias_groups_1092;
mod generate_net_port_actuals_1093;
mod generate_real_struct_members_1099;
mod struct_array_localparam_generate;

mod rooted_packed_scope;
mod clog2_port_connection_select;
mod nettype_input_port_actuals_1280;
mod prepared_body_release_721;
mod parameter_type_sharing_721;
mod assignment_origin_sharing_721;
mod upward_scope_sharing_721;
mod vif_whole_unpacked_1311;
mod clocking_blocks_per_scope;
mod scope_named_like_a_package;
mod generate_if_package_param_member;
mod bind_target_order_194;
mod deferred_callable_paths_193;
mod two_state_scalar_targets;
mod top_ansi_packed_ports;
mod signed_port_unsigned_actual;
mod generate_nettype_drivers;
mod generate_output_port_drivers;
mod instance_array_packed_actual_slices_1488;
mod package_imports_in_instances_1530;
mod time0_constant_port_update;
mod identity_net_time0_update_1532;
mod struct_array_variable_ports;
mod typedef_instance_scope;
mod modport_omitted_signal_1759;
mod non_ansi_shared_inout_net_316;
mod sibling_wildcard_import_enum_318;
mod nested_generate_scope_read_sensitivity;
mod generate_implicit_port_connections;
mod outside_top_generate_branch_unchecked;

mod case_enum_label_instance_scope;

mod array_query_instance_param_range;

mod module_class_upward_task_call;

mod generate_instance_bad_named_port;

mod qualified_collection_selects;

mod wreal_port_time0_no_change_2285;

mod inout_part_select_port_selects;
mod typed_array_ports;

mod package_body_names;
mod packed_member_port_actuals;

mod config_declarations;

mod upward_path_heads;
mod ordered_and_named_defaults;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
