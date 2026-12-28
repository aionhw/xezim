//! IEEE 1801 (UPF) power-intent simulation: `--upf`.
mod example_flow;
mod upf_flow;

mod root_scope_206;
mod unknown_supply_error_326;

mod supply_set_primary;

mod isolation_root_domain;

mod corruption_boundaries;
mod isolation_inputs;

mod retention_variable_exempt;

mod retention_write_while_off;

mod retention_hold_while_off;

mod sibling_regressions;

mod state_and_isolation;

mod retention_save_restore_reads;

mod retention_uncontrolled;
mod retention_save_while_off;
mod power_up_reeval;
mod power_switch_ack;
