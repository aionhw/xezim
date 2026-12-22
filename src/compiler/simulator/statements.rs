//! Simulator statements.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

mod execution;
mod foreach_loops;
mod local_decls;
mod sized_new;

/// Table keys `clear_dynamic_assoc_rows` visited while discarding the rows of
/// a collection, for the profile (`[PROF] row_clear_keys`).
pub(super) static ROW_CLEAR_KEYS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
