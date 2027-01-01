//! Integration-test group: IEEE 1800-2023 conformance.
//!
//! One module per LRM clause. Each test runs one audit probe or finding
//! (`tests/lrm/sv/`) and compares the `T|` lines it prints with the lines
//! the reference simulator printed for the same file, embedded as the
//! expected value. Where xezim still differs, the differing lines are left
//! out of the comparison and listed in a `Known gap` comment at the test;
//! lines whose value is implementation-defined, or where the reference
//! departs from the LRM, are marked `Not compared`.
//!
//! To add a case: put the fixture in `tests/lrm/sv/`, run it on the
//! reference simulator, and add a test that embeds its `T|` lines.

mod annex_d_e;
mod ch03_building_blocks;
mod ch04_scheduling;
mod ch05_lexical;
mod ch06_data_types;
mod ch07_aggregates;
mod ch08_classes;
mod ch09_processes;
mod ch10_assignments;
mod ch11_operators;
mod ch11_8_sign_extension;
mod ch11_4_const_bounds;
mod ch11_5_const_oob;
mod ch11_illegal_real_and_continuous;
mod ch12_procedural;
mod ch13_subroutines;
mod ch14_clocking;
mod ch15_interprocess_sync;
mod ch16_assertions;
mod ch17_checkers;
mod ch18_constrained_random;
mod ch19_coverage;
mod ch20_system_tasks;
mod ch21_input_output;
mod ch22_directives;
mod ch23_hierarchy;
mod ch24_programs;
mod ch25_interfaces;
mod ch26_packages;
mod ch27_generate;
mod ch28_gates;
mod ch29_udps;
mod ch30_specify;
mod ch31_timing_checks;
mod ch32_sdf;
mod ch34_protected_envelopes;
mod ch35_dpi;
mod semantic_leading_clock;
mod ch36_vpi;
mod constraint_real_bounds;
mod harness;
mod imm_assert_compiled;
mod implicit_static_subroutines_keep_their_variables_when_compiled;
mod output_formals_start_at_their_default;
mod review_970_static_task_inline;

mod compiled_local_part_select_incdec;

mod review_declarations_and_assignments;

mod sva_signed_operands;

#[path = "../fixtures/sim_output.rs"]
mod sim_output;
