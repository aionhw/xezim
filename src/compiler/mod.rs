//! SystemVerilog bytecode interpreter.
//!
//! Shared elaboration/value/sdf/sinks live in `xezim-core` — re-exported
//! here for backwards compatibility so existing `xezim::compiler::...`
//! paths keep resolving.

#[cfg(feature = "jit")]
pub mod aot;
pub mod arena;
pub mod bytecode;
pub mod dispatch;
mod fb_scan;
pub mod fst_sink;
mod interrupt;
pub mod jit;
#[cfg(feature = "jit")]
pub(crate) mod jit_real;
pub(crate) mod packed_assignment_pattern_plan;
pub mod prof_sampler;
pub(crate) mod scoped_arrays;
pub mod simulator;
pub(crate) mod struct_block_locals;
pub(crate) mod struct_formal_leaves;
pub(crate) mod struct_layout;
pub(crate) mod struct_sra;
pub(crate) mod temp_build_dir;
pub mod ts_jit;

pub use arena::{Arena, ArenaGuard, ArenaVec};
pub use dispatch::{DispatchTable, NUM_OPCODES, Opcode, get_dispatch_table};
pub use interrupt::{interrupted_exit_status, set_signal_waiter};
pub use simulator::Simulator;
pub use xezim_core::Value;
pub use xezim_core::elaborate;
pub use xezim_core::elaborate::{ElaboratedModule, elaborate_module};
pub use xezim_core::sdf;
pub use xezim_core::stdout_sink;
pub use xezim_core::value;
pub use xezim_core::vcd_sink;
