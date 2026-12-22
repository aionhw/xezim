//! IEEE 1801 (UPF) power-intent simulation: `--upf`.
#[path = "upf/example_flow.rs"]
mod example_flow;
#[path = "upf/upf_flow.rs"]
mod upf_flow;

#[path = "upf/root_scope_206.rs"]
mod root_scope_206;
#[path = "upf/unknown_supply_error_326.rs"]
mod unknown_supply_error_326;

#[path = "upf/supply_set_primary.rs"]
mod supply_set_primary;

#[path = "upf/isolation_root_domain.rs"]
mod isolation_root_domain;

#[path = "upf/corruption_boundaries.rs"]
mod corruption_boundaries;
#[path = "upf/isolation_inputs.rs"]
mod isolation_inputs;

#[path = "upf/retention_variable_exempt.rs"]
mod retention_variable_exempt;

#[path = "upf/retention_write_while_off.rs"]
mod retention_write_while_off;

#[path = "upf/retention_hold_while_off.rs"]
mod retention_hold_while_off;

#[path = "upf/sibling_regressions.rs"]
mod sibling_regressions;

#[path = "upf/state_and_isolation.rs"]
mod state_and_isolation;
