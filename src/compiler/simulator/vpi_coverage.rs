//! IEEE 1800-2017 Clause 40.5.3 — the coverage operations of `vpi_control`.
//!
//! Start, stop, reset and check take a coverage type and an instance or
//! assertion handle; NULL selects the whole design. Merge and save take a
//! coverage type and database name instead. The argument shapes mirror the
//! SystemVerilog coverage tasks, but select scope through a VPI handle.

use super::*;
use libc::{c_char, c_int, c_void};
use std::ffi::CStr;

pub(super) const COVERAGE_START: c_int = 750;
pub(super) const COVERAGE_STOP: c_int = 751;
pub(super) const COVERAGE_RESET: c_int = 752;
pub(super) const COVERAGE_CHECK: c_int = 753;
pub(super) const COVERAGE_MERGE: c_int = 754;
pub(super) const COVERAGE_SAVE: c_int = 755;

pub(super) const ASSERT_COVERAGE: c_int = 760;
pub(super) const FSM_STATE_COVERAGE: c_int = 761;
pub(super) const STATEMENT_COVERAGE: c_int = 762;
pub(super) const TOGGLE_COVERAGE: c_int = 763;

pub(super) const COVERED: c_int = 765;
pub(super) const COVERED_MAX: c_int = 766;
pub(super) const COVERED_COUNT: c_int = 767;

#[derive(Clone, Debug)]
enum Scope {
    Global,
    Instance(String),
    Assertion(String, usize),
}

fn coverage_type(ty: c_int) -> i64 {
    match ty {
        ASSERT_COVERAGE => SV_COV_ASSERTION,
        FSM_STATE_COVERAGE => SV_COV_FSM_STATE,
        STATEMENT_COVERAGE => SV_COV_STATEMENT,
        TOGGLE_COVERAGE => SV_COV_TOGGLE,
        _ => ty as i64,
    }
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn xezim_vpi_control_coverage(
    op: c_int,
    ty: c_int,
    handle: *mut c_void,
    name: *const c_char,
) -> c_int {
    let ty = coverage_type(ty);
    let database = if name.is_null() {
        Ok("")
    } else {
        // SAFETY: the C caller supplies a NUL-terminated string or NULL.
        unsafe { CStr::from_ptr(name) }.to_str()
    };
    let Ok(database) = database else {
        vpi_error(
            vpi::ERROR,
            "vpi_control: invalid coverage database name".to_string(),
        );
        return 0;
    };

    let result = try_active_sim("vpi_control", |sim| {
        match op {
            COVERAGE_START | COVERAGE_STOP | COVERAGE_RESET | COVERAGE_CHECK => {
                let scope = if handle.is_null() {
                    Scope::Global
                } else {
                    let Some(handle) = vpi_lookup(handle) else {
                        return None;
                    };
                    if handle.kind == VpiKind::Module {
                        Scope::Instance(vpi_scope_path(sim, &handle))
                    } else {
                        let Some((_, assertion)) = vpi_model::assert_ref(sim, &handle) else {
                            return None;
                        };
                        if ty != SV_COV_ASSERTION {
                            return None;
                        }
                        let scope = vpi_strip_top(sim, &assertion.scope);
                        // The counter key includes the source file as well as
                        // the span. Prefer the bound site when it has run.
                        let key = sim
                            .vpi_assert_site_of(&assertion)
                            .map(|i| sim.sva_sites[i].stat_key)
                            .unwrap_or_else(|| {
                                Simulator::assert_stat_key(
                                    assertion.span_key,
                                    sim.scope_src_file(Some(sim.coverage_owner(scope))),
                                )
                            });
                        Scope::Assertion(scope.to_owned(), key)
                    }
                };
                let cmd = match op {
                    COVERAGE_START => SV_COV_START,
                    COVERAGE_STOP => SV_COV_STOP,
                    COVERAGE_RESET => SV_COV_RESET,
                    _ => SV_COV_CHECK,
                };
                let (mode, target) = match &scope {
                    Scope::Global => (0, None),
                    Scope::Instance(path) => (11, Some(path.as_str())),
                    Scope::Assertion(path, key) => {
                        return Some(sim.cov_assertion_control(cmd, path, *key));
                    }
                };
                Some(sim.cov_control_raw(cmd, ty, mode, target, false))
            }
            COVERAGE_MERGE => Some(
                sim.cov_load_raw(Some(ty), database)
                    .to_i64()
                    .unwrap_or(SV_COV_ERROR),
            ),
            COVERAGE_SAVE => Some(
                sim.cov_save_raw(ty, database)
                    .to_i64()
                    .unwrap_or(SV_COV_ERROR),
            ),
            _ => None,
        }
    });

    match result {
        Some(Some(status)) => status.clamp(SV_COV_ERROR, SV_COV_PARTIAL) as c_int,
        _ => {
            vpi_error(
                vpi::ERROR,
                format!("vpi_control: unsupported coverage operation {op}"),
            );
            0
        }
    }
}

/// Query a module/instance handle (or NULL for the design root) for the
/// generic coverage status properties. Assertion-specific covered counts use
/// the assertion properties handled by `vpi_assert`; signal and FSM handles are
/// not modeled as separate coverage objects yet.
pub(super) fn vpi_get_property(
    sim: &mut Simulator,
    property: c_int,
    handle: Option<&VpiHandle>,
) -> Option<c_int> {
    let target = match handle {
        None => None,
        Some(handle) if handle.kind == VpiKind::Module => {
            let path = vpi_scope_path(sim, handle);
            (!path.is_empty()).then_some(path)
        }
        _ => return None,
    };
    let occurrences = property == COVERED_COUNT;
    let max = property == COVERED_MAX;
    let kind = (ASSERT_COVERAGE..=TOGGLE_COVERAGE)
        .contains(&property)
        .then(|| coverage_type(property));
    sim.cov_query_scope_raw(target.as_deref(), max, occurrences, kind)
        .map(|count| count.clamp(i32::MIN as i64, i32::MAX as i64) as c_int)
}
