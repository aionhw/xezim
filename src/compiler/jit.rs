//! Cranelift-backed JIT for bytecode blocks.
//!
//! Feature-gated behind `jit`. When enabled, xezim attempts to compile
//! each `CompiledBlock`'s `Insn[]` to native code at elaboration time.
//! At VM-dispatch time, `exec_bytecode` calls the JIT'd function if
//! present; otherwise falls back to the interpreter. Blocks containing
//! any unsupported Insn are left un-JIT'd (the compiler returns None).
//!
//! # Design
//!
//! ## Register / signal model
//!
//! The interpreter stores VM registers as `Vec<Value>` — a struct with
//! an enum `storage` field that the JIT can't cheaply manipulate. To
//! bridge this:
//!
//!   - VM registers → Cranelift stack slots: each `RegId` in an Insn
//!     stream maps to a function-local 8-byte stack slot holding a
//!     `u64` val_bits. On function entry all slots start uninitialized
//!     (zeroed); VM bytecode is SSA-ish — every Insn writes its
//!     destination before later Insns read it, so no cross-block reg
//!     state is needed.
//!
//!   - Signal reads / writes: FFI bridge calls into Rust code that
//!     handles all the Value-struct plumbing (dirty bits, widths,
//!     is_signed). The JIT pays ~10-20ns of FFI overhead per call
//!     but saves the ~40-50ns of interpreter dispatch + Value
//!     marshalling on every arithmetic op between loads/stores.
//!
//! ## Supported Insn variants (phase plan)
//!
//! Phase 1 (MVP, implemented here): LoadConst, LoadSignal, Move,
//!   BlockingAssign, Add, Sub, BitAnd, BitOr, BitXor, BitNot, Nop.
//! Phase 2: Eq, Neq, Lt, Leq, Gt, Geq (comparisons).
//! Phase 3: Shl, Shr, AShr, reductions.
//! Phase 4: BranchIfFalse / Jump (control flow).
//! Phase 5: NbaAssign*, BlockingAssignRange*, LoadArrayElem.
//!
//! Any block touching an unsupported Insn returns None from
//! `try_compile` → interpreter runs the whole block.

#![allow(dead_code)]
#![allow(unused_imports)]

use super::bytecode::Insn;

#[cfg(feature = "jit")]
pub use enabled::*;
#[cfg(not(feature = "jit"))]
pub use stub::*;

/// The JIT'd function signature: takes a pointer to the `Simulator`
/// (opaque to generated code) and runs the compiled block. Returns
/// 0 on success, non-zero to request interpreter re-run for this
/// block (e.g. if a runtime check found a Wide value).
pub type JitFn = unsafe extern "C" fn(sim: *mut u8) -> u32;

// ---------------------------------------------------------------------
// Bridge functions — exposed to JIT code as `extern "C"` imports.
//
// These are the only way the JIT interacts with `Simulator` state.
// They look up signals, apply writes (with dirty tracking), and fall
// back cleanly on X/Z or Wide values.
// ---------------------------------------------------------------------

/// Read `signal_table[id]` as a u64. If the Value is 4-state (has
/// X/Z bits set) or Wide (> 64 bits), sets the Simulator's
/// `jit_fallback_flag` so the caller knows to re-run via the
/// interpreter. Returns the best-effort `val_bits` anyway so the JIT
/// can keep executing without branching per load.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_load_signal(sim: *mut u8, id: u64) -> u64 {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_load_signal(id as usize)
    }
}

/// Write `signal_table[id] = val_bits` (width-masked) with full
/// dirty-tracking and mark_dirty_id behavior — i.e. matches
/// `Insn::BlockingAssign` semantics. Returns nothing; caller trusts
/// the bridge to propagate correctly.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_store_signal(sim: *mut u8, id: u64, val_bits: u64, width: u32) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_store_signal(id as usize, val_bits, width);
    }
}

/// 4-STATE load: the X/Z plane of `signal_table[id]`.
///
/// The JIT used to be 2-state only and bailed whenever any input carried X/Z.
/// On real 4-state RTL that bail fired on the overwhelming majority of
/// executions (96.6% of eligible comb evaluations on the C906 SoC), so the
/// block paid a call plus a pre-check and then ran interpreted anyway.
/// Carrying a second plane per register removes the bail entirely.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_load_signal_xz(sim: *mut u8, id: u64) -> u64 {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_load_signal_xz(id as usize)
    }
}

/// AST-statement escape hatch: run ONE fallback statement (a $display /
/// $error / other non-compilable stmt) through the interpreter from JIT'd
/// code, with the owning block's scope hint applied around it exactly like
/// the interpreter's fallback path (timescale for %t, %m instance naming,
/// bare-name resolution). `stmt` is the Arc payload baked into the block's
/// StmtFallback insn — the CompiledBlock outlives the JIT fn, keeping it
/// alive. `hint` is a leaked per-block scope string (may be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_stmt_fallback(
    sim: *mut u8,
    stmt: *const crate::ast::stmt::Statement,
    hint_ptr: *const u8,
    hint_len: usize,
) -> u32 {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        let hint = if hint_ptr.is_null() || hint_len == 0 {
            None
        } else {
            std::str::from_utf8(std::slice::from_raw_parts(hint_ptr, hint_len)).ok()
        };
        sim.jit_exec_fallback_stmt(&*stmt, hint) as u32
    }
}

/// A loop back-edge in JIT'd code saw the Ctrl-C flag: stop the run the way
/// the interpreter's back-edges do (`Simulator::take_interrupt`). The JIT'd
/// function then returns as if the block had completed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_take_interrupt(sim: *mut u8) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.take_interrupt();
    }
}

/// Fused two-plane load: writes val/xz planes of `signal_table[id]`
/// through out-pointers (the JIT passes its register stack-slot
/// addresses), replacing two bridge calls per signal read with one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_load_signal2(
    sim: *mut u8,
    id: u64,
    out_v: *mut u64,
    out_x: *mut u64,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        let (v, x) = sim.jit_load_signal2(id as usize);
        *out_v = v;
        *out_x = x;
    }
}

/// Slice load: value plane of `signal_table[id][lo +: w]` (any signal width,
/// w <= 64). Wide-signal escape hatch for `LoadSignalRange`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_load_signal_slice(
    sim: *mut u8,
    id: u64,
    lo: u32,
    w: u32,
) -> u64 {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_load_signal_slice(id as usize, lo, w)
    }
}

/// Slice load: xz plane sibling of `xezim_jit_load_signal_slice`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_load_signal_slice_xz(
    sim: *mut u8,
    id: u64,
    lo: u32,
    w: u32,
) -> u64 {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_load_signal_slice_xz(id as usize, lo, w)
    }
}

/// 4-STATE store: write both planes, with the same dirty-tracking and
/// `mark_dirty_id` behaviour as `Insn::BlockingAssign`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_store_signal_4s(
    sim: *mut u8,
    id: u64,
    val_bits: u64,
    xz_bits: u64,
    width: u32,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_store_signal_4s(id as usize, val_bits, xz_bits, width);
    }
}

/// 4-STATE non-blocking schedule (see `jit_schedule_nba_4s`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_schedule_nba_4s(
    sim: *mut u8,
    id: u64,
    val_bits: u64,
    xz_bits: u64,
    width: u32,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_schedule_nba_4s(id as usize, val_bits, xz_bits, width);
    }
}

/// Schedule a non-blocking assign: push `(signal_id, value)` to
/// `nba_fast` so the next `apply_nba` pass writes `signal_table[id]`.
/// Mirrors `Insn::NbaAssign` semantics.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_schedule_nba(sim: *mut u8, id: u64, val_bits: u64, width: u32) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_schedule_nba(id as usize, val_bits, width);
    }
}

/// JIT Stage 4 Tier A — leaner NBA schedule variant.  Caller (JIT
/// codegen) emits a call to this only when:
///   - `id` is in range (validated at JIT-compile time)
///   - `val_bits` is already masked to `signal_widths[id]`
///     (the Insn::NbaAssign width arg matched signal_widths[id])
///
/// Skips: bounds check, width compare, Value::resize.  Still uses
/// the same nba_fast / nba_fast_index path so partial-bit NBAs to
/// the same signal merge correctly.  Net per-call saving: ~3-5 ns
/// (the bulk of NBA cost — HashMap insert + Vec push — remains in
/// Tier B/C territory).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_schedule_nba_fast(sim: *mut u8, id: u64, val_bits: u64) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_schedule_nba_fast(id as usize, val_bits);
    }
}

/// Schedule a non-blocking assign to a dynamic bit-range: merges `val_bits`
/// at bits `[hi_bits:lo_bits]` into the current signal value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_schedule_nba_range_dyn(
    sim: *mut u8,
    id: u64,
    hi_bits: u64,
    lo_bits: u64,
    val_bits: u64,
    xz_bits: u64,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_schedule_nba_range(
            id as usize,
            hi_bits as u32,
            lo_bits as u32,
            val_bits,
            xz_bits,
        );
    }
}

/// Schedule a non-blocking assign to a dynamic bit-index.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_schedule_nba_bit_dyn(
    sim: *mut u8,
    id: u64,
    idx: u64,
    val_bits: u64,
    xz_bits: u64,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_schedule_nba_bit(id as usize, idx as usize, val_bits, xz_bits);
    }
}

/// Perform a blocking assign to a dynamic bit-range.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_blocking_assign_range_dyn(
    sim: *mut u8,
    id: u64,
    hi_bits: u64,
    lo_bits: u64,
    val_bits: u64,
    xz_bits: u64,
) {
    // §11.5.1: a bit index outside the destination range cannot write.
    // The bit-store paths pass a full word to this range bridge, including
    // the sentinel for an unknown index. Never wrap that word onto a bit.
    let (Ok(hi), Ok(lo)) = (u32::try_from(hi_bits), u32::try_from(lo_bits)) else {
        return;
    };
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_blocking_assign_range(id as usize, hi, lo, val_bits, xz_bits);
    }
}

/// Load an array element value as u64.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_load_array_elem(
    sim: *mut u8,
    name_ptr: *const u8,
    idx: i64,
) -> u64 {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        let name = std::ffi::CStr::from_ptr(name_ptr as *const std::ffi::c_char).to_string_lossy();
        sim.jit_load_array_elem(&name, idx)
    }
}

/// Path B X/Z runtime pre-check. Reads the slice of `n` u32 sig_ids
/// pointed at by `ids_ptr` and returns 1 if ANY of those signals
/// currently have non-zero `xz_bits` (i.e. X/Z), else 0. Called from
/// the JIT prelude before any side-effecting Insn executes; the JIT
/// emits an `if (rc != 0) return 1` to bail out cleanly so the
/// interpreter can run the block safely. Keeps the JIT compatible
/// with NbaAssignRange et al. (which were previously OFF because
/// 2-state codegen mishandled X/Z).
///
/// SAFETY: caller must ensure `ids_ptr` points to `n` valid u32s for
/// the duration of the call. The Cranelift codegen materialises a
/// data symbol holding the per-block input list and passes it in,
/// satisfying this contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_inputs_have_xz(
    sim: *mut u8,
    ids_ptr: *const u32,
    n: u32,
) -> u32 {
    unsafe {
        let sim = &*(sim as *const crate::compiler::simulator::Simulator);
        let ids = std::slice::from_raw_parts(ids_ptr, n as usize);
        if sim.jit_inputs_have_xz(ids) { 1 } else { 0 }
    }
}

/// §6.12, §10.4.1: a blocking write of the real `bits` (an `f64` pattern) to
/// `signal_table[id]`, converted to the target's type as the VM's
/// `BlockingAssign` converts a real source (`fit_value_to_signal`). Native
/// code also uses it for an integral source to a real target, after
/// converting the source as `Value::to_f64` does.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_store_real(sim: *mut u8, id: u64, bits: u64) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_store_real(id as usize, bits);
    }
}

/// `xezim_jit_store_real` for a target known at compile time to be a `real`
/// (not a `shortreal`): the same result through a specialized common case
/// (`Simulator::jit_store_real_plain`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_store_real_plain(sim: *mut u8, id: u64, bits: u64) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        sim.jit_store_real_plain(id as usize, bits);
    }
}

/// What native code reads to store a plain `real` without a bridge call
/// (`Simulator::jit_plain_refresh` fills it before each native call).
/// `table` is `signal_table`'s base address; `gate` is nonzero while a store
/// may skip the general path and defer its bookkeeping
/// (`Simulator::jit_plain_gate`). A boxed field of the simulator, so its
/// address, baked into native code, stays put.
#[repr(C)]
#[derive(Default, Debug)]
pub struct JitPlainCtx {
    pub table: u64,
    pub gate: u64,
}

/// The deferred bookkeeping of native plain-real stores whose value
/// changed: `ids[..n]`, in the order each first changed
/// (`Simulator::jit_flush_plain_real`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_flush_plain_real(sim: *mut u8, ids: *const u32, n: u32) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        let ids = std::slice::from_raw_parts(ids, n as usize);
        sim.jit_flush_plain_real(ids);
    }
}

/// §11.4.3 `**` with a real operand: `Value::power`'s real arm.
#[unsafe(no_mangle)]
pub extern "C" fn xezim_jit_real_pow(a: f64, b: f64) -> f64 {
    a.powf(b)
}

/// §10.4.2: `sig <= v` with a real value or to a real target, the VM's
/// `NbaAssign` arm on the register value rebuilt from its static type `ty`
/// (bit 40: real; bit 32: signed; low bits: width), as `JitDelayedNba`
/// rebuilds one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_nba_typed(
    sim: *mut u8,
    id: u64,
    v: u64,
    x: u64,
    width: u32,
    ty: u64,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        let ty = ((ty >> 40) & 1 != 0, ty as u32, (ty >> 32) & 1 != 0);
        let value = JitDelayedNba::rebuild(ty, v, x);
        sim.jit_nba_value(id as usize, value, width);
    }
}

/// §20.3: `$time` (kind 0), `$stime` (1) or `$realtime` (2) in the executing
/// scope's time unit, as `Insn::TimeRead` reads it. The real form returns
/// the `f64` bit pattern.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_time_read(sim: *mut u8, kind: u32) -> u64 {
    unsafe {
        let sim = &*(sim as *const crate::compiler::simulator::Simulator);
        sim.jit_time_read(kind)
    }
}

/// §6.12.2: a real converted to a `w`-bit integer (1 <= w < 64) as
/// `Value::resize` converts it (`from_real_wrapped`: round half away from
/// zero, wrap; a NaN or infinity is 0). Returns the value plane.
#[unsafe(no_mangle)]
pub extern "C" fn xezim_jit_real_to_int(bits: u64, w: u32) -> u64 {
    xezim_core::Value::from_real_wrapped(f64::from_bits(bits), w)
        .raw_bits()
        .0
}

/// How native code hands one `Insn::NbaAssignDelayedReg` to the runtime:
/// the instruction's payload plus the static type of its value and delay
/// registers, from which the bridge rebuilds the `Value`s the VM would hold.
#[derive(Debug, Clone)]
pub struct JitDelayedNba {
    pub data: super::bytecode::NbaAssignDelayedRegData,
    /// (is_real, width, is_signed) of the value register.
    pub value_ty: (bool, u32, bool),
    /// (is_real, width, is_signed) of the delay register.
    pub delay_ty: (bool, u32, bool),
}

impl JitDelayedNba {
    /// The `Value` a register of type `ty` holds when its planes are (v, x).
    pub fn rebuild(ty: (bool, u32, bool), v: u64, x: u64) -> xezim_core::Value {
        let (real, w, signed) = ty;
        if real {
            return xezim_core::Value::from_f64(f64::from_bits(v));
        }
        let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
        let mut val = xezim_core::Value::from_inline(v & mask, x & mask, w);
        val.is_signed = signed;
        val
    }
}

/// §9.4.5, §10.4.2: `lhs <= #(d) rhs`, scheduled as the VM's
/// `NbaAssignDelayedReg` arm schedules it (`exec_compiled_delayed_nba`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_jit_nba_delayed(
    sim: *mut u8,
    desc: *const JitDelayedNba,
    val_v: u64,
    val_x: u64,
    dly_v: u64,
    dly_x: u64,
) {
    unsafe {
        let sim = &mut *(sim as *mut crate::compiler::simulator::Simulator);
        let d = &*desc;
        let delay = JitDelayedNba::rebuild(d.delay_ty, dly_v, dly_x);
        let value = JitDelayedNba::rebuild(d.value_ty, val_v, val_x);
        sim.jit_nba_delayed(&d.data, &delay, value);
    }
}

/// §20.8.2: one bridge per real math function that native code calls rather
/// than inlining, each computing exactly what `RealMathOp::apply` computes
/// (the same `f64` method, so the same libm routine) for the interpreter.
macro_rules! real_math_bridges {
    ($($op:ident => $name:ident),* $(,)?) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $name(a: f64, b: f64) -> f64 {
                super::bytecode::RealMathOp::$op.apply(a, b)
            }
        )*
        /// The bridge symbol and address for `op`; None for the operations
        /// native code computes inline (`$sqrt`, `$floor`, `$ceil`).
        pub fn real_math_bridge(op: super::bytecode::RealMathOp) -> Option<(&'static str, *const u8)> {
            match op {
                $(super::bytecode::RealMathOp::$op => Some((stringify!($name), $name as *const u8)),)*
                _ => None,
            }
        }
        /// Every real math bridge, for symbol registration.
        pub const REAL_MATH_BRIDGES: &[(&str, extern "C" fn(f64, f64) -> f64)] = &[
            $((stringify!($name), $name),)*
        ];
    };
}
real_math_bridges! {
    Ln => xezim_jit_rm_ln,
    Log10 => xezim_jit_rm_log10,
    Log2 => xezim_jit_rm_log2,
    Exp => xezim_jit_rm_exp,
    Sin => xezim_jit_rm_sin,
    Cos => xezim_jit_rm_cos,
    Tan => xezim_jit_rm_tan,
    Asin => xezim_jit_rm_asin,
    Acos => xezim_jit_rm_acos,
    Atan => xezim_jit_rm_atan,
    Sinh => xezim_jit_rm_sinh,
    Cosh => xezim_jit_rm_cosh,
    Tanh => xezim_jit_rm_tanh,
    Asinh => xezim_jit_rm_asinh,
    Acosh => xezim_jit_rm_acosh,
    Atanh => xezim_jit_rm_atanh,
    Pow => xezim_jit_rm_pow,
    Atan2 => xezim_jit_rm_atan2,
    Hypot => xezim_jit_rm_hypot,
    Itor => xezim_jit_rm_itor,
}

/// Stubs when the feature is disabled — everything is None / no-op so
/// `exec_bytecode` always falls through to the interpreter.
#[cfg(not(feature = "jit"))]
mod stub {
    use super::super::bytecode::Insn;
    use super::JitFn;

    pub fn first_unsupported(_insns: &[Insn]) -> Option<&'static str> {
        None
    }

    pub struct JitModule;
    impl JitModule {
        pub fn new() -> Option<Self> {
            None
        }
        pub fn try_compile(&mut self, _insns: &[Insn], _num_regs: u32) -> Option<JitFn> {
            None
        }
        pub fn try_compile_with_xz(
            &mut self,
            _insns: &[Insn],
            _num_regs: u32,
            _xz_ptr: u64,
            _xz_len: u32,
        ) -> Option<JitFn> {
            None
        }
        pub fn try_compile_with_xz_hint(
            &mut self,
            _insns: &[Insn],
            _num_regs: u32,
            _xz_ptr: u64,
            _xz_len: u32,
            _scope_hint: Option<&str>,
        ) -> Option<JitFn> {
            None
        }
        pub fn set_inline_bits_storage(&mut self, _ptr: u64, _len: u32) {}
        pub fn set_signal_widths(&mut self, _widths: Vec<u32>) {}
        pub fn set_signal_signed(&mut self, _signed: Vec<bool>) {}
        pub fn set_signal_real(&mut self, _real: Vec<bool>) {}
        pub fn set_signal_shortreal(&mut self, _shortreal: Vec<bool>) {}
        pub fn set_real_typing(&mut self, _on: bool) {}
        pub fn set_nba_side_queue(&mut self, _base_ptr: u64, _len_ptr: u64, _cap: u32) {}
        pub fn set_plain_ctx(&mut self, _ptr: u64) {}
        pub fn plain_native_used(&self) -> bool {
            false
        }
    }
}

#[cfg(feature = "jit")]
mod enabled {
    use super::super::bytecode::{Insn, SelectKind};
    use super::{
        JitFn, xezim_jit_blocking_assign_range_dyn, xezim_jit_inputs_have_xz,
        xezim_jit_load_array_elem, xezim_jit_load_signal, xezim_jit_load_signal_slice,
        xezim_jit_load_signal_slice_xz, xezim_jit_load_signal_xz, xezim_jit_load_signal2,
        xezim_jit_schedule_nba, xezim_jit_schedule_nba_4s, xezim_jit_schedule_nba_bit_dyn,
        xezim_jit_schedule_nba_fast, xezim_jit_schedule_nba_range_dyn, xezim_jit_stmt_fallback,
        xezim_jit_store_signal, xezim_jit_store_signal_4s, xezim_jit_take_interrupt,
        JitDelayedNba, REAL_MATH_BRIDGES, real_math_bridge, xezim_jit_nba_delayed,
        xezim_jit_nba_typed, xezim_jit_real_pow, xezim_jit_real_to_int,
        xezim_jit_store_real, xezim_jit_store_real_plain, xezim_jit_time_read,
        xezim_jit_flush_plain_real,
    };
    use super::super::jit_real::{self, RealTyping};
    use cranelift::codegen::ir::{
        BlockArg, BlockCall, FuncRef, JumpTableData, MemFlags, StackSlot,
    };

    /// The two leaner NBA emission paths below move only the VALUE plane, so
    /// they cannot be used now that registers are 4-state. Left in place (and
    /// switched off here) because they are worth restoring once the side-queue
    /// entry grows an X/Z word.
    const FOUR_STATE_NBA_FAST_OK: bool = false;
    use cranelift::prelude::*;
    use cranelift_jit::{JITBuilder, JITModule as ClJitModule};
    use cranelift_module::{FuncId, Linkage, Module};

    pub struct JitModule {
        module: ClJitModule,
        /// Statements whose addresses are embedded in this module’s native code.
        /// Checkpoint restore can replace the bytecode that supplied them.
        fallback_statements: Vec<std::sync::Arc<crate::ast::stmt::Statement>>,
        next_id: u64,
        /// JIT Stage 2 (JIT-REDESIGN-NOTES.md): when set, codegen for
        /// LoadSignal / LoadSignalSigned reads `signal_inline_bits[id*16]`
        /// directly via a baked-in absolute pointer + offset instead of
        /// calling `xezim_jit_load_signal` across FFI.  Eliminates ~10-20 ns
        /// per signal load.  Set via `set_inline_bits_storage` after the
        /// JitModule is constructed, by the simulator caller that knows
        /// the pointer and length.
        inline_bits_ptr: Option<(u64, u32)>,
        /// Scope hint (leaked ptr, len) for the block currently being
        /// compiled; baked into StmtFallback bridge calls.
        block_scope_hint: Option<(u64, u64)>,
        /// JIT Stage 4 Tier A: snapshot of `Simulator::signal_widths` used
        /// at JIT-compile time to pick between the slow nba bridge (with
        /// width arg) and the leaner nba_fast bridge (assumes
        /// width == signal_widths[sig_id]).  Set via
        /// `set_signal_widths` after JitModule construction.
        signal_widths_snapshot: Vec<u32>,
        /// Snapshot of `Simulator::signal_signed` — drives per-register
        /// signedness for sign-extension on Resize/AShr and signed compares.
        signal_signed_snapshot: Vec<bool>,
        /// Snapshot of `Simulator::signal_real`: which signals hold a real
        /// (§6.12), for the block's real typing (`jit_real`).
        signal_real_snapshot: Vec<bool>,
        /// Which signals are `shortreal` (`Simulator::shortreal_signals`):
        /// a store to one rounds to binary32, so it keeps the general store
        /// bridge.
        signal_shortreal_snapshot: Vec<bool>,
        /// Delayed-assignment descriptors whose addresses are baked into
        /// native code (`xezim_jit_nba_delayed`); owned here so they live
        /// as long as the code.
        delayed_nbas: Vec<Box<JitDelayedNba>>,
        /// Compile blocks that need the real-typed lowering (`jit_real`):
        /// real arithmetic, time reads, real math, delayed assignments. Off
        /// unless the caller turns it on, so only callers that run native
        /// code in the VM's activation context (the edge-block dispatch)
        /// get it.
        real_typing: bool,
        /// JIT Stage 4 Tier C Path C1: (base_ptr, len_ptr, capacity) of
        /// the simulator's `jit_nba_side_queue`.  When set, NbaAssign
        /// codegen emits an inline write to this queue (no FFI),
        /// bumping the length counter at len_ptr.  drain_jit_nba_side_queue
        /// transfers entries into nba_fast at apply_nba time.
        nba_side_queue: Option<(u64, u64, u32)>,
        /// Address of the simulator's `JitPlainCtx`: when set, a store to a
        /// plain `real` in a block without fallback statements is done in
        /// native code (`emit_plain_store`).
        plain_ctx: Option<u64>,
        /// Some compiled block stores a plain real natively, so the
        /// simulator must refresh the context before native calls.
        plain_native_used: bool,
        /// Set while a shared body is being generated
        /// (`try_define_shared`): which operands come from the map.
        tpl: Option<SharedOperands>,
    }

    /// The operands of a shared body that differ between the blocks using
    /// it: each is read from the calling block's map (`u64` words) instead
    /// of being baked into the code.
    #[derive(Default)]
    struct SharedOperands {
        /// Signal id of the body's representative -> map word holding the
        /// caller's id.
        sig: std::collections::HashMap<u32, i32>,
        /// pc of a `LoadConst` -> map word of the caller's value plane (the
        /// X/Z plane is the next word).
        konst: std::collections::HashMap<usize, i32>,
    }

    /// Code generation's view of `SharedOperands`: the map pointer of the
    /// function being built, or nothing for an ordinary per-block body.
    #[derive(Clone, Copy)]
    struct Tpl<'a> {
        ops: Option<(&'a SharedOperands, Value)>,
    }

    impl Tpl<'_> {
        const NONE: Tpl<'static> = Tpl { ops: None };

        fn word(&self, b: &mut FunctionBuilder, word: i32) -> Value {
            let (_, map) = self.ops.expect("map word without a map");
            // The map is immutable while the body runs.
            let flags = MemFlags::trusted().with_readonly();
            b.ins().load(types::I64, flags, map, word * 8)
        }

        /// Signal id `id` as an `ty` value: a constant, or the caller's id
        /// from the map when the id differs between the blocks sharing the
        /// body.
        fn id(&self, b: &mut FunctionBuilder, ty: Type, id: u64) -> Value {
            if let Some((ops, _)) = self.ops
                && let Ok(id) = u32::try_from(id)
                && let Some(&w) = ops.sig.get(&id)
            {
                let v = self.word(b, w);
                return if ty == types::I64 { v } else { b.ins().ireduce(ty, v) };
            }
            b.ins().iconst(ty, id as i64)
        }

        /// Address of the signal's `signal_inline_bits` entry as a base
        /// value and a constant offset.
        fn entry(&self, b: &mut FunctionBuilder, pointer_type: Type, base_ptr: u64, id: u32) -> (Value, i32) {
            let base = b.ins().iconst(pointer_type, base_ptr as i64);
            if let Some((ops, _)) = self.ops
                && let Some(&w) = ops.sig.get(&id)
            {
                let v = self.word(b, w);
                let off = b.ins().ishl_imm(v, 4);
                return (b.ins().iadd(base, off), 0);
            }
            (base, (id as i32) * 16)
        }

        fn has_konst(&self, pc: usize) -> bool {
            self.ops.is_some_and(|(ops, _)| ops.konst.contains_key(&pc))
        }

        /// The constant planes of the `LoadConst` at `pc`, when they come
        /// from the map.
        fn konst(&self, b: &mut FunctionBuilder, pc: usize) -> Option<(Value, Value)> {
            let (ops, _) = self.ops?;
            let &w = ops.konst.get(&pc)?;
            Some((self.word(b, w), self.word(b, w + 1)))
        }
    }

    /// A block's shape for code sharing: equal keys mean equal code once
    /// the signal ids and the integral `LoadConst` values are taken out.
    /// Generated designs and instance arrays repeat one block per instance;
    /// compiling each copy separately spreads identical code over
    /// megabytes, so every wake misses the instruction cache.
    pub struct SharedShape {
        pub key: u64,
        /// The operations with the operands taken out, and what code
        /// generation reads per signal; equal for blocks that share a body.
        pub canon: String,
        /// The signal id of each ordinal, in first-use order.
        pub sigs: Vec<u32>,
        /// The planes of each parametrized `LoadConst`, in pc order.
        pub consts: Vec<(u64, u64)>,
        /// The pc of each parametrized `LoadConst`.
        pub const_pcs: Vec<usize>,
    }

    /// Which ordinals of a shape a shared body reads from the map (the
    /// ones whose value differs inside the group it was built for); the
    /// rest are baked from the representative.
    pub struct SharedLayout {
        pub sig_word: Vec<Option<u32>>,
        pub const_word: Vec<Option<u32>>,
        pub words: u32,
    }

    impl SharedLayout {
        /// Layout for `group` (same key, at least one member).
        pub fn for_group(group: &[&SharedShape]) -> Self {
            let rep = group[0];
            let mut words = 0u32;
            let sig_word = (0..rep.sigs.len())
                .map(|k| {
                    group.iter().any(|s| s.sigs[k] != rep.sigs[k]).then(|| {
                        words += 1;
                        words - 1
                    })
                })
                .collect();
            let const_word = (0..rep.consts.len())
                .map(|k| {
                    group.iter().any(|s| s.consts[k] != rep.consts[k]).then(|| {
                        words += 2;
                        words - 2
                    })
                })
                .collect();
            Self { sig_word, const_word, words }
        }

        /// Whether the body built for `rep` computes `s` (same key): every
        /// baked operand must match.
        pub fn fits(&self, rep: &SharedShape, s: &SharedShape) -> bool {
            rep.key == s.key
                && rep.canon == s.canon
                && self
                    .sig_word
                    .iter()
                    .enumerate()
                    .all(|(k, w)| w.is_some() || rep.sigs[k] == s.sigs[k])
                && self
                    .const_word
                    .iter()
                    .enumerate()
                    .all(|(k, w)| w.is_some() || rep.consts[k] == s.consts[k])
        }

        /// The map words of `s`.
        pub fn map_for(&self, s: &SharedShape) -> Vec<u64> {
            let mut m = vec![0u64; self.words as usize];
            for (k, w) in self.sig_word.iter().enumerate() {
                if let Some(w) = w {
                    m[*w as usize] = s.sigs[k] as u64;
                }
            }
            for (k, w) in self.const_word.iter().enumerate() {
                if let Some(w) = w {
                    m[*w as usize] = s.consts[k].0;
                    m[*w as usize + 1] = s.consts[k].1;
                }
            }
            m
        }
    }

    /// The long-lived codegen state shared across the JIT per-instruction
    /// emitters.
    ///
    /// `emit_insn` and the group emitters take a `&mut JitCtx` so the ~20
    /// shared builder/register/ref arguments aren't threaded by hand. The one
    /// exclusive borrow (`builder`) is deliberately left as a parameter
    /// rather than a field: a `&mut` carried inside a context whose lifetime
    /// also covers the shared reg slices forces the borrow to the same long
    /// region, so the per-instruction emitter would hold `builder` for the
    /// whole block. Keeping it as an explicit `&mut FunctionBuilder` argument
    /// scopes each reborrow to its call.
    #[derive(Clone, Copy)]
    struct JitCtx<'a> {
        sim_ptr: Value,
        regs: &'a [Variable],
        xz: &'a [Variable],
        reg_w: &'a [u32],
        reg_s: &'a [bool],
        sig_w: &'a [u32],
        inline_storage: Option<(u64, u32)>,
        load_ref: FuncRef,
        load_xz_ref: FuncRef,
        load2_ref: FuncRef,
        load_slice_ref: FuncRef,
        load_slice_xz_ref: FuncRef,
        store_4s_ref: FuncRef,
        nba_4s_ref: FuncRef,
        nba_range_ref: FuncRef,
        nba_bit_ref: FuncRef,
        blk_range_ref: FuncRef,
        pointer_type: Type,
        tpl: Tpl<'a>,
    }

    impl JitModule {
        pub fn new() -> Option<Self> {
            let isa_builder = cranelift_native::builder().ok()?;
            let mut flag_builder = settings::builder();
            // Cranelift defaults to opt_level=none (no regalloc opt / DCE /
            // stack-slot promotion), which produced JIT'd code SLOWER than the
            // tight interpreter (measured 79.5 vs 59.7 ns/insn). Enable the
            // optimizing pipeline so VM-reg stack slots get promoted to
            // registers and dead code is removed.
            let _ = flag_builder.set("opt_level", "speed");
            let isa = isa_builder
                .finish(settings::Flags::new(flag_builder))
                .ok()?;
            let mut builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
            // Register bridge function symbols so the JIT can link to them.
            builder.symbol("xezim_jit_load_signal", xezim_jit_load_signal as *const u8);
            builder.symbol(
                "xezim_jit_load_signal2",
                xezim_jit_load_signal2 as *const u8,
            );
            builder.symbol(
                "xezim_jit_stmt_fallback",
                xezim_jit_stmt_fallback as *const u8,
            );
            builder.symbol(
                "xezim_jit_load_signal_slice",
                xezim_jit_load_signal_slice as *const u8,
            );
            builder.symbol(
                "xezim_jit_load_signal_slice_xz",
                xezim_jit_load_signal_slice_xz as *const u8,
            );
            builder.symbol(
                "xezim_jit_load_signal_xz",
                xezim_jit_load_signal_xz as *const u8,
            );
            builder.symbol(
                "xezim_jit_store_signal_4s",
                xezim_jit_store_signal_4s as *const u8,
            );
            builder.symbol(
                "xezim_jit_schedule_nba_4s",
                xezim_jit_schedule_nba_4s as *const u8,
            );
            builder.symbol(
                "xezim_jit_store_signal",
                xezim_jit_store_signal as *const u8,
            );
            builder.symbol(
                "xezim_jit_schedule_nba",
                xezim_jit_schedule_nba as *const u8,
            );
            builder.symbol(
                "xezim_jit_schedule_nba_fast",
                xezim_jit_schedule_nba_fast as *const u8,
            );
            builder.symbol(
                "xezim_jit_schedule_nba_range",
                xezim_jit_schedule_nba_range_dyn as *const u8,
            );
            builder.symbol(
                "xezim_jit_schedule_nba_range_dyn",
                xezim_jit_schedule_nba_range_dyn as *const u8,
            );
            builder.symbol(
                "xezim_jit_schedule_nba_bit_dyn",
                xezim_jit_schedule_nba_bit_dyn as *const u8,
            );
            builder.symbol(
                "xezim_jit_blocking_assign_range_dyn",
                xezim_jit_blocking_assign_range_dyn as *const u8,
            );
            builder.symbol(
                "xezim_jit_load_array_elem",
                xezim_jit_load_array_elem as *const u8,
            );
            builder.symbol(
                "xezim_jit_inputs_have_xz",
                xezim_jit_inputs_have_xz as *const u8,
            );
            builder.symbol(
                "xezim_jit_take_interrupt",
                xezim_jit_take_interrupt as *const u8,
            );
            builder.symbol("xezim_jit_store_real", xezim_jit_store_real as *const u8);
            builder.symbol(
                "xezim_jit_store_real_plain",
                xezim_jit_store_real_plain as *const u8,
            );
            builder.symbol("xezim_jit_time_read", xezim_jit_time_read as *const u8);
            builder.symbol(
                "xezim_jit_flush_plain_real",
                xezim_jit_flush_plain_real as *const u8,
            );
            builder.symbol("xezim_jit_nba_delayed", xezim_jit_nba_delayed as *const u8);
            builder.symbol("xezim_jit_real_to_int", xezim_jit_real_to_int as *const u8);
            builder.symbol("xezim_jit_real_pow", xezim_jit_real_pow as *const u8);
            builder.symbol("xezim_jit_nba_typed", xezim_jit_nba_typed as *const u8);
            for (name, f) in REAL_MATH_BRIDGES {
                builder.symbol(*name, *f as *const u8);
            }
            Some(Self {
                module: ClJitModule::new(builder),
                next_id: 0,
                fallback_statements: Vec::new(),
                inline_bits_ptr: None,
                block_scope_hint: None,
                signal_widths_snapshot: Vec::new(),
                signal_signed_snapshot: Vec::new(),
                signal_real_snapshot: Vec::new(),
                signal_shortreal_snapshot: Vec::new(),
                delayed_nbas: Vec::new(),
                real_typing: false,
                nba_side_queue: None,
                plain_ctx: None,
                plain_native_used: false,
                tpl: None,
            })
        }

        /// Stage 2: enable inline LoadSignal codegen by providing the
        /// base pointer + element count of `Simulator::signal_inline_bits`.
        /// Must remain valid for the JitModule's lifetime.  Call BEFORE
        /// any `try_compile_*` invocation; existing JIT'd functions
        /// won't see the change.
        pub fn set_inline_bits_storage(&mut self, ptr: u64, len: u32) {
            self.inline_bits_ptr = Some((ptr, len));
        }

        /// Stage 4 Tier A: enable the leaner NBA bridge by providing a
        /// snapshot of signal widths.  JIT codegen uses this to detect
        /// when `Insn::NbaAssign`'s width arg matches signal_widths[id]
        /// — that's the common case where the slow bridge's width
        /// resize is redundant.  Call after JitModule construction.
        pub fn set_signal_widths(&mut self, widths: Vec<u32>) {
            self.signal_widths_snapshot = widths;
        }

        pub fn set_signal_signed(&mut self, signed: Vec<bool>) {
            self.signal_signed_snapshot = signed;
        }

        /// Which signals hold a real. Without it every signal reads as
        /// integral, so a block loading a real signal is typed wrongly —
        /// callers that compile real blocks must set it first.
        pub fn set_signal_real(&mut self, real: Vec<bool>) {
            self.signal_real_snapshot = real;
        }

        /// Which signals are `shortreal`; see `signal_shortreal_snapshot`.
        pub fn set_signal_shortreal(&mut self, shortreal: Vec<bool>) {
            self.signal_shortreal_snapshot = shortreal;
        }

        /// The simulator's `JitPlainCtx` address; see `plain_ctx`.
        pub fn set_plain_ctx(&mut self, ptr: u64) {
            self.plain_ctx = Some(ptr);
        }

        /// Whether any compiled block reads the `JitPlainCtx`.
        pub fn plain_native_used(&self) -> bool {
            self.plain_native_used
        }

        /// Enable or disable the real-typed lowering for later compiles.
        pub fn set_real_typing(&mut self, on: bool) {
            self.real_typing = on;
        }

        /// Stage 4 Tier C Path C1: enable inline NBA queue writes by
        /// providing the base pointer of `jit_nba_side_queue` + the
        /// pointer to its length counter.  When set + the width-
        /// matches condition holds, NbaAssign codegen emits a direct
        /// memory write to the side queue (no FFI).
        ///
        /// The pointers MUST remain valid for the JitModule's
        /// lifetime — the side queue is pre-allocated to fixed
        /// capacity and never resized.
        pub fn set_nba_side_queue(&mut self, base_ptr: u64, len_ptr: u64, cap: u32) {
            self.nba_side_queue = Some((base_ptr, len_ptr, cap));
        }

        /// Try to JIT-compile a block's instruction list. Returns None if
        /// any Insn is not yet supported; callers fall back to the
        /// interpreter in that case.
        pub fn try_compile(&mut self, insns: &[Insn], num_regs: u32) -> Option<JitFn> {
            for insn in insns {
                if !is_supported(insn) {
                    return None;
                }
            }
            // Collect the set of signal IDs this block reads via LoadSignal*.
            // The Path B X/Z prelude pre-checks these before letting the
            // (2-state) JIT body run. Sites the JIT writes to (Insn::*Assign*
            // sig_ids) don't need pre-checking — we only care about *inputs*
            // that could feed wrong-determinate values into arithmetic.
            let mut input_ids: Vec<u32> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for insn in insns {
                let id_opt = match insn {
                    Insn::LoadSignal(_, sid) => Some(*sid as u32), Insn::LoadSignalSigned(_, sid) => Some(*sid as u32),
                    Insn::BranchIfSignalFalse(sid, _, _) => Some(*sid as u32),
                    _ => None,
                };
                if let Some(sid) = id_opt {
                    if seen.insert(sid) {
                        input_ids.push(sid);
                    }
                }
            }
            self.codegen_block(insns, num_regs, &input_ids, 0, 0).ok()
        }

        /// Like `try_compile`, but bakes the absolute address of the
        /// simulator's `signal_has_xz` byte array into the prelude so
        /// the X/Z input check is an inline load+OR instead of a C-call
        /// to `xezim_jit_inputs_have_xz`. `xz_ptr` must remain valid
        /// for the simulator's lifetime (true for `Vec<u8>` that's
        /// pre-sized once and never resized).
        pub fn try_compile_with_xz(
            &mut self,
            insns: &[Insn],
            num_regs: u32,
            xz_ptr: u64,
            xz_len: u32,
        ) -> Option<JitFn> {
            self.try_compile_with_xz_hint(insns, num_regs, xz_ptr, xz_len, None)
        }

        pub fn try_compile_with_xz_hint(
            &mut self,
            insns: &[Insn],
            num_regs: u32,
            xz_ptr: u64,
            xz_len: u32,
            scope_hint: Option<&str>,
        ) -> Option<JitFn> {
            let id = self.try_define_with_xz_hint(insns, num_regs, xz_ptr, xz_len, scope_hint)?;
            self.finalize_defined(&[id]).pop().flatten()
        }

        /// Like `try_compile_with_xz_hint`, but only defines the function:
        /// its code is usable once `finalize_defined` has run. On-demand
        /// compilation defines a batch of hot blocks and finalizes them
        /// together, one `finalize_definitions` per batch.
        pub fn try_define_with_xz_hint(
            &mut self,
            insns: &[Insn],
            num_regs: u32,
            xz_ptr: u64,
            xz_len: u32,
            scope_hint: Option<&str>,
        ) -> Option<JitPending> {
            for insn in insns {
                if !is_supported(insn) {
                    return None;
                }
            }
            let mut input_ids: Vec<u32> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for insn in insns {
                let id_opt = match insn {
                    Insn::LoadSignal(_, sid) => Some(*sid as u32), Insn::LoadSignalSigned(_, sid) => Some(*sid as u32),
                    Insn::BranchIfSignalFalse(sid, _, _) => Some(*sid as u32),
                    _ => None,
                };
                if let Some(sid) = id_opt {
                    if seen.insert(sid) {
                        input_ids.push(sid);
                    }
                }
            }
            // Fallback stmts carry the block's scope hint into the bridge;
            // leak one copy per block (block count is static and small).
            self.block_scope_hint = scope_hint.map(|h| {
                let leaked: &'static str = Box::leak(h.to_string().into_boxed_str());
                (leaked.as_ptr() as u64, leaked.len() as u64)
            });
            self.codegen_define(insns, num_regs, &input_ids, xz_ptr, xz_len)
                .ok()
                .map(JitPending)
        }

        /// Finalize the functions `try_define_with_xz_hint` defined since
        /// the last finalize and return their code, in the order given
        /// (`None` for all of them if finalizing fails).
        pub fn finalize_defined(&mut self, ids: &[JitPending]) -> Vec<Option<JitFn>> {
            if ids.is_empty() {
                return Vec::new();
            }
            if self.module.finalize_definitions().is_err() {
                return ids.iter().map(|_| None).collect();
            }
            ids.iter()
                .map(|id| {
                    let code = self.module.get_finalized_function(id.0);
                    Some(unsafe { std::mem::transmute::<*const u8, JitFn>(code) })
                })
                .collect()
        }

        /// The block's `SharedShape`, or None when it cannot share a body:
        /// it needs the real-typed lowering, a fallback statement, a named
        /// array, or a signal outside the plane mirror's snapshots.
        pub fn shared_shape(&self, insns: &[Insn]) -> Option<SharedShape> {
            use std::hash::{Hash, Hasher};
            let (_, inline_len) = self.inline_bits_ptr?;
            if std::env::var_os("XEZIM_JIT_XZ_BAIL").is_some() {
                return None;
            }
            use std::fmt::Write;
            let mut canon = String::new();
            let mut ord: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
            let mut sigs: Vec<u32> = Vec::new();
            let mut consts = Vec::new();
            let mut const_pcs = Vec::new();
            let mut ids: Vec<u32> = Vec::new();
            for (pc, insn) in insns.iter().enumerate() {
                if !is_supported(insn)
                    || matches!(
                        insn,
                        Insn::StmtFallback(..)
                            | Insn::Div(..)
                            | Insn::Pow(..)
                            | Insn::RealToInt(..)
                            | Insn::TimeRead(..)
                            | Insn::RealMath(..)
                            | Insn::NbaAssignDelayedReg(..)
                    )
                {
                    return None;
                }
                let mut c = insn.clone();
                ids.clear();
                if !take_signal_operands(&mut c, &mut ids) {
                    return None;
                }
                match &mut c {
                    Insn::LoadConst(_, v) => {
                        if v.is_real {
                            return None;
                        }
                        let planes = v.raw_bits();
                        if v.width <= 64 && v.set_inline_bits(0, 0) {
                            consts.push(planes);
                            const_pcs.push(pc);
                        }
                    }
                    // The planes as the store passes them (sign-extended).
                    Insn::NbaAssignConst(b) => {
                        if b.val.is_real {
                            return None;
                        }
                        let planes = nba_const_planes(&b.val);
                        if b.val.width <= 64 && b.val.set_inline_bits(0, 0) {
                            consts.push(planes);
                            const_pcs.push(pc);
                        }
                    }
                    _ => {}
                }
                let _ = write!(canon, "{c:?}");
                for &id in &ids {
                    let next = sigs.len() as u32;
                    let o = *ord.entry(id).or_insert_with(|| {
                        sigs.push(id);
                        next
                    });
                    let _ = write!(canon, " #{o}");
                }
                canon.push('\n');
            }
            // What code generation reads per signal at compile time.
            for &id in &sigs {
                let i = id as usize;
                if i >= self.signal_widths_snapshot.len()
                    || self.signal_real_snapshot.get(i).copied().unwrap_or(false)
                    || self.signal_shortreal_snapshot.get(i).copied().unwrap_or(false)
                {
                    return None;
                }
                let _ = write!(
                    canon,
                    "{:?} ",
                    (
                        self.signal_widths_snapshot[i],
                        self.signal_signed_snapshot.get(i).copied(),
                        id < inline_len,
                    )
                );
            }
            let mut h = std::collections::hash_map::DefaultHasher::new();
            canon.hash(&mut h);
            Some(SharedShape { key: h.finish(), canon, sigs, consts, const_pcs })
        }

        /// Define one body for every block with `rep`'s shape that `layout`
        /// fits: signature `(sim, map) -> u32`, the operands `layout` marks
        /// read from the map. Finalize it with `finalize_defined`.
        pub fn try_define_shared(
            &mut self,
            insns: &[Insn],
            num_regs: u32,
            rep: &SharedShape,
            layout: &SharedLayout,
        ) -> Option<JitPending> {
            let mut ops = SharedOperands::default();
            for (k, w) in layout.sig_word.iter().enumerate() {
                if let Some(w) = w {
                    ops.sig.insert(rep.sigs[k], *w as i32);
                }
            }
            for (k, w) in layout.const_word.iter().enumerate() {
                if let Some(w) = w {
                    ops.konst.insert(rep.const_pcs[k], *w as i32);
                }
            }
            self.block_scope_hint = None;
            self.tpl = Some(ops);
            let r = self.codegen_define(insns, num_regs, &[], 0, 0);
            self.tpl = None;
            r.ok().map(JitPending)
        }

        fn codegen_block(
            &mut self,
            insns: &[Insn],
            num_regs: u32,
            input_ids: &[u32],
            xz_ptr: u64,
            xz_len: u32,
        ) -> Result<JitFn, ()> {
            let id = self.codegen_define(insns, num_regs, input_ids, xz_ptr, xz_len)?;
            self.finalize_defined(&[JitPending(id)])
                .pop()
                .flatten()
                .ok_or(())
        }

        fn codegen_define(
            &mut self,
            insns: &[Insn],
            num_regs: u32,
            input_ids: &[u32],
            xz_ptr: u64,
            xz_len: u32,
        ) -> Result<FuncId, ()> {
            // One type per register before anything is emitted (§6.12): a
            // block whose registers cannot be typed stays on the VM.
            let typing: RealTyping =
                match jit_real::analyze(insns, num_regs, &self.signal_real_snapshot) {
                    Ok(t) if self.real_typing || t.is_trivial() => t,
                    Ok(_) => return Err(()),
                    Err(why) => {
                        if std::env::var_os("XEZIM_JIT_BAIL_TRACE").is_some() {
                            eprintln!("[JITBAIL] real typing: {why}");
                        }
                        return Err(());
                    }
                };
            let pointer_type = self.module.target_config().pointer_type();

            // Declare bridge signatures (shared across all compiled blocks).
            let mut load_sig = self.module.make_signature();
            load_sig.params.push(AbiParam::new(pointer_type)); // sim
            load_sig.params.push(AbiParam::new(types::I64)); // id
            load_sig.returns.push(AbiParam::new(types::I64)); // val_bits

            let mut store_sig = self.module.make_signature();
            store_sig.params.push(AbiParam::new(pointer_type)); // sim
            store_sig.params.push(AbiParam::new(types::I64)); // id
            store_sig.params.push(AbiParam::new(types::I64)); // val_bits
            store_sig.params.push(AbiParam::new(types::I32)); // width

            let mut store_4s_sig = self.module.make_signature();
            store_4s_sig.params.push(AbiParam::new(pointer_type)); // sim
            store_4s_sig.params.push(AbiParam::new(types::I64)); // id
            store_4s_sig.params.push(AbiParam::new(types::I64)); // val_bits
            store_4s_sig.params.push(AbiParam::new(types::I64)); // xz_bits
            store_4s_sig.params.push(AbiParam::new(types::I32)); // width

            let nba_sig = store_sig.clone();

            // Tier A leaner NBA bridge: (sim, id: u64, val_bits: u64).
            // Skips the width parameter — caller (JIT codegen) only
            // emits the call when width matches signal_widths[id] at
            // compile time, so no resize is needed.
            let mut nba_fast_sig = self.module.make_signature();
            nba_fast_sig.params.push(AbiParam::new(pointer_type)); // sim
            nba_fast_sig.params.push(AbiParam::new(types::I64)); // id
            nba_fast_sig.params.push(AbiParam::new(types::I64)); // val_bits

            // nba_bit_dyn bridge ABI: (sim, id: u64, idx: u64, val_bits: u64).
            // The dynamic bit/range schedulers take the bit-pos as u64
            // (matches Rust fn sig). Earlier we re-used `nba_sig` here,
            // which had the 4th arg typed i32, causing a cranelift verifier
            // failure on every block containing NbaAssignBitDyn.
            let mut nba_bit_sig = self.module.make_signature();
            nba_bit_sig.params.push(AbiParam::new(pointer_type));
            nba_bit_sig.params.push(AbiParam::new(types::I64));
            nba_bit_sig.params.push(AbiParam::new(types::I64));
            nba_bit_sig.params.push(AbiParam::new(types::I64));
            nba_bit_sig.params.push(AbiParam::new(types::I64)); // xz_bits (4-state)

            // nba_range / blk_range bridge ABI:
            // (sim, id: u64, hi: u64, lo: u64, val_bits: u64, xz_bits: u64).
            let mut nba_range_sig = self.module.make_signature();
            nba_range_sig.params.push(AbiParam::new(pointer_type));
            nba_range_sig.params.push(AbiParam::new(types::I64));
            nba_range_sig.params.push(AbiParam::new(types::I64));
            nba_range_sig.params.push(AbiParam::new(types::I64));
            nba_range_sig.params.push(AbiParam::new(types::I64));
            nba_range_sig.params.push(AbiParam::new(types::I64)); // xz_bits (4-state)

            // Path B: xz_check (sim, ids_ptr, n_ids) -> u32 (1 if any X/Z, else 0).
            let mut xz_check_sig = self.module.make_signature();
            xz_check_sig.params.push(AbiParam::new(pointer_type));
            xz_check_sig.params.push(AbiParam::new(pointer_type));
            xz_check_sig.params.push(AbiParam::new(types::I32));
            xz_check_sig.returns.push(AbiParam::new(types::I32));

            let load_id: FuncId = self
                .module
                .declare_function("xezim_jit_load_signal", Linkage::Import, &load_sig)
                .map_err(|_| ())?;
            let mut fb_sig = self.module.make_signature();
            fb_sig.params.push(AbiParam::new(pointer_type)); // sim
            fb_sig.params.push(AbiParam::new(pointer_type)); // stmt
            fb_sig.params.push(AbiParam::new(pointer_type)); // hint ptr
            fb_sig.params.push(AbiParam::new(types::I64)); // hint len
            fb_sig.returns.push(AbiParam::new(types::I32)); // simulation finished
            let fb_id: FuncId = self
                .module
                .declare_function("xezim_jit_stmt_fallback", Linkage::Import, &fb_sig)
                .map_err(|_| ())?;
            let mut load2_sig = self.module.make_signature();
            load2_sig.params.push(AbiParam::new(pointer_type)); // sim
            load2_sig.params.push(AbiParam::new(types::I64)); // id
            load2_sig.params.push(AbiParam::new(pointer_type)); // out_v
            load2_sig.params.push(AbiParam::new(pointer_type)); // out_x
            let load2_id: FuncId = self
                .module
                .declare_function("xezim_jit_load_signal2", Linkage::Import, &load2_sig)
                .map_err(|_| ())?;
            let mut load_slice_sig = self.module.make_signature();
            load_slice_sig.params.push(AbiParam::new(pointer_type)); // sim
            load_slice_sig.params.push(AbiParam::new(types::I64)); // id
            load_slice_sig.params.push(AbiParam::new(types::I32)); // lo
            load_slice_sig.params.push(AbiParam::new(types::I32)); // w
            load_slice_sig.returns.push(AbiParam::new(types::I64));
            let load_slice_id: FuncId = self
                .module
                .declare_function(
                    "xezim_jit_load_signal_slice",
                    Linkage::Import,
                    &load_slice_sig,
                )
                .map_err(|_| ())?;
            let load_slice_xz_id: FuncId = self
                .module
                .declare_function(
                    "xezim_jit_load_signal_slice_xz",
                    Linkage::Import,
                    &load_slice_sig,
                )
                .map_err(|_| ())?;
            let load_xz_id: FuncId = self
                .module
                .declare_function("xezim_jit_load_signal_xz", Linkage::Import, &load_sig)
                .map_err(|_| ())?;
            let nba_4s_id: FuncId = self
                .module
                .declare_function("xezim_jit_schedule_nba_4s", Linkage::Import, &store_4s_sig)
                .map_err(|_| ())?;
            let store_4s_id: FuncId = self
                .module
                .declare_function("xezim_jit_store_signal_4s", Linkage::Import, &store_4s_sig)
                .map_err(|_| ())?;
            let store_id: FuncId = self
                .module
                .declare_function("xezim_jit_store_signal", Linkage::Import, &store_sig)
                .map_err(|_| ())?;
            let nba_id: FuncId = self
                .module
                .declare_function("xezim_jit_schedule_nba", Linkage::Import, &nba_sig)
                .map_err(|_| ())?;
            let nba_fast_id: FuncId = self
                .module
                .declare_function(
                    "xezim_jit_schedule_nba_fast",
                    Linkage::Import,
                    &nba_fast_sig,
                )
                .map_err(|_| ())?;
            let nba_range_id: FuncId = self
                .module
                .declare_function(
                    "xezim_jit_schedule_nba_range_dyn",
                    Linkage::Import,
                    &nba_range_sig,
                )
                .map_err(|_| ())?;
            let nba_bit_id: FuncId = self
                .module
                .declare_function(
                    "xezim_jit_schedule_nba_bit_dyn",
                    Linkage::Import,
                    &nba_bit_sig,
                )
                .map_err(|_| ())?;
            let blk_range_id: FuncId = self
                .module
                .declare_function(
                    "xezim_jit_blocking_assign_range_dyn",
                    Linkage::Import,
                    &nba_range_sig,
                )
                .map_err(|_| ())?;
            let load_array_id: FuncId = self
                .module
                .declare_function("xezim_jit_load_array_elem", Linkage::Import, &load_sig)
                .map_err(|_| ())?;
            let xz_check_id: FuncId = self
                .module
                .declare_function("xezim_jit_inputs_have_xz", Linkage::Import, &xz_check_sig)
                .map_err(|_| ())?;
            let mut intr_sig = self.module.make_signature();
            intr_sig.params.push(AbiParam::new(pointer_type)); // sim
            let intr_id: FuncId = self
                .module
                .declare_function("xezim_jit_take_interrupt", Linkage::Import, &intr_sig)
                .map_err(|_| ())?;

            // Function signature: extern "C" fn(sim: *mut u8) -> u32, or
            // (sim, map) -> u32 for a shared body (`try_define_shared`).
            let tpl_ops = self.tpl.take();
            if tpl_ops.is_some() && !typing.is_trivial() {
                return Err(());
            }
            let mut ctx = self.module.make_context();
            ctx.func.signature.params.push(AbiParam::new(pointer_type));
            if tpl_ops.is_some() {
                ctx.func.signature.params.push(AbiParam::new(pointer_type));
            }
            ctx.func.signature.returns.push(AbiParam::new(types::I32));

            let mut builder_ctx = FunctionBuilderContext::new();
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut builder_ctx);

            // --- CFG construction ---
            //
            // Identify basic-block leaders (start-of-BB positions):
            //   * PC 0 is always a leader.
            //   * Any `BranchIfFalse`/`Jump` target is a leader.
            //   * The instruction AFTER a branch/jump is a leader.
            //
            // Create one Cranelift `Block` per leader plus one shared
            // `exit_block` that emits `return 0`. Out-of-range jump
            // targets redirect to `exit_block` (matches the interpreter's
            // behavior of falling off the end).
            let n = insns.len();
            let mut is_leader = vec![false; n.max(1)];
            is_leader[0] = true;
            for (i, insn) in insns.iter().enumerate() {
                let mut targets: Vec<usize> = Vec::new();
                match insn {
                    Insn::BranchIfFalse(_, t) => targets.push(*t as usize),
                    Insn::Jump(t) => targets.push(*t as usize),
                    Insn::BranchUnlessZero(_, t) => targets.push(*t as usize),
                    Insn::CmpBranch(cb) => targets.push(cb.target as usize),
                    Insn::CmpBranchConst(cb) => targets.push(cb.target as usize),
                    Insn::BranchIfSignalFalse(_, t, _) => targets.push(*t as usize),
                    Insn::CaseJump(_, cj) => {
                        targets.extend(cj.table.iter().map(|&t| t as usize));
                        targets.push(cj.default as usize);
                    }
                    _ => {}
                }
                if !targets.is_empty() {
                    for t in targets {
                        if t < n {
                            is_leader[t] = true;
                        }
                    }
                    if i + 1 < n {
                        is_leader[i + 1] = true;
                    }
                }
            }
            let mut pc_to_block: Vec<Option<cranelift::codegen::ir::Block>> = vec![None; n.max(1)];
            let exit_block = builder.create_block();
            for (i, &leader) in is_leader.iter().enumerate() {
                if leader {
                    pc_to_block[i] = Some(builder.create_block());
                }
            }

            // Path B X/Z prelude block: created BEFORE the original entry
            // (= pc_to_block[0]) and made the function's true entry. Reads
            // sim_ptr from function params, scans input_ids for X/Z, and
            // either bails (return 1) or jumps to the original entry with
            // sim_ptr passed as a block param.
            let prelude_block = builder.create_block();
            let fallback_block = builder.create_block();
            let entry_block = pc_to_block[0].expect("PC 0 is a leader");

            builder.append_block_params_for_function_params(prelude_block);
            // entry_block now receives sim_ptr from the prelude.
            builder.append_block_param(entry_block, pointer_type);

            builder.switch_to_block(prelude_block);
            let prelude_sim_ptr = builder.block_params(prelude_block)[0];
            // The prelude is the entry block, so the map pointer is usable
            // everywhere.
            let tpl = Tpl {
                ops: tpl_ops
                    .as_ref()
                    .map(|o| (o, builder.block_params(prelude_block)[1])),
            };

            // Import bridge functions into this function scope. Done up-front
            // so the prelude can call xz_check_ref before the per-Insn
            // codegen begins.
            let load_ref = self.module.declare_func_in_func(load_id, &mut builder.func);
            let fb_ref = self.module.declare_func_in_func(fb_id, &mut builder.func);
            let load2_ref = self
                .module
                .declare_func_in_func(load2_id, &mut builder.func);
            let load_slice_ref = self
                .module
                .declare_func_in_func(load_slice_id, &mut builder.func);
            let load_slice_xz_ref = self
                .module
                .declare_func_in_func(load_slice_xz_id, &mut builder.func);
            let load_xz_ref = self
                .module
                .declare_func_in_func(load_xz_id, &mut builder.func);
            let store_4s_ref = self
                .module
                .declare_func_in_func(store_4s_id, &mut builder.func);
            let nba_4s_ref = self
                .module
                .declare_func_in_func(nba_4s_id, &mut builder.func);
            let _store_ref = self
                .module
                .declare_func_in_func(store_id, &mut builder.func);
            let _nba_ref = self.module.declare_func_in_func(nba_id, &mut builder.func);
            let nba_fast_ref = self
                .module
                .declare_func_in_func(nba_fast_id, &mut builder.func);
            let nba_range_ref = self
                .module
                .declare_func_in_func(nba_range_id, &mut builder.func);
            let nba_bit_ref = self
                .module
                .declare_func_in_func(nba_bit_id, &mut builder.func);
            let blk_range_ref = self
                .module
                .declare_func_in_func(blk_range_id, &mut builder.func);
            let _load_array_ref = self
                .module
                .declare_func_in_func(load_array_id, &mut builder.func);
            let xz_check_ref = self
                .module
                .declare_func_in_func(xz_check_id, &mut builder.func);
            let intr_ref = self.module.declare_func_in_func(intr_id, &mut builder.func);
            // Real-typing bridges, declared only for a block that uses them.
            let real_refs: Option<RealRefs> = if typing.is_trivial() {
                None
            } else {
                let mut sr_sig = self.module.make_signature();
                sr_sig.params.push(AbiParam::new(pointer_type)); // sim
                sr_sig.params.push(AbiParam::new(types::I64)); // id
                sr_sig.params.push(AbiParam::new(types::I64)); // f64 bits
                let mut tr_sig = self.module.make_signature();
                tr_sig.params.push(AbiParam::new(pointer_type)); // sim
                tr_sig.params.push(AbiParam::new(types::I32)); // kind
                tr_sig.returns.push(AbiParam::new(types::I64));
                let mut nd_sig = self.module.make_signature();
                nd_sig.params.push(AbiParam::new(pointer_type)); // sim
                nd_sig.params.push(AbiParam::new(pointer_type)); // descriptor
                for _ in 0..4 {
                    nd_sig.params.push(AbiParam::new(types::I64)); // val v/x, delay v/x
                }
                let mut ri_sig = self.module.make_signature();
                ri_sig.params.push(AbiParam::new(types::I64)); // f64 bits
                ri_sig.params.push(AbiParam::new(types::I32)); // width
                ri_sig.returns.push(AbiParam::new(types::I64));
                let ri = self
                    .module
                    .declare_function("xezim_jit_real_to_int", Linkage::Import, &ri_sig)
                    .map_err(|_| ())?;
                let mut rm_sig = self.module.make_signature();
                rm_sig.params.push(AbiParam::new(types::F64));
                rm_sig.params.push(AbiParam::new(types::F64));
                rm_sig.returns.push(AbiParam::new(types::F64));
                let sr = self
                    .module
                    .declare_function("xezim_jit_store_real", Linkage::Import, &sr_sig)
                    .map_err(|_| ())?;
                let srp = self
                    .module
                    .declare_function("xezim_jit_store_real_plain", Linkage::Import, &sr_sig)
                    .map_err(|_| ())?;
                // Store targets that are a `real` and not a `shortreal`:
                // their stores take the specialized bridge.
                let mut plain_real_targets: Vec<usize> = insns
                    .iter()
                    .filter_map(|i| match i {
                        Insn::BlockingAssign(sig, ..) => Some(*sig as usize),
                        _ => None,
                    })
                    .filter(|&id| {
                        self.signal_real_snapshot.get(id).copied().unwrap_or(false)
                            && !self.signal_shortreal_snapshot.get(id).copied().unwrap_or(true)
                    })
                    .collect();
                plain_real_targets.sort_unstable();
                plain_real_targets.dedup();
                // Native stores to those targets (`emit_plain_store`): only
                // without fallback statements, which run arbitrary code that
                // could start a force, a trace or a callback mid-block, and
                // with every target in the inline-bits mirror.
                let plain = match (self.plain_ctx, self.inline_bits_ptr) {
                    (Some(ctx_ptr), Some((mirror_ptr, mirror_len)))
                        if !plain_real_targets.is_empty()
                            && plain_real_targets.len() <= 64
                            && plain_real_targets.iter().all(|&id| id < mirror_len as usize)
                            && !insns.iter().any(|i| matches!(i, Insn::StmtFallback(..)))
                            && std::env::var("XEZIM_JIT_PLAIN_NATIVE").as_deref() != Ok("0") =>
                    {
                        let mut fl_sig = self.module.make_signature();
                        fl_sig.params.push(AbiParam::new(pointer_type)); // sim
                        fl_sig.params.push(AbiParam::new(pointer_type)); // ids
                        fl_sig.params.push(AbiParam::new(types::I32)); // n
                        let fl = self
                            .module
                            .declare_function("xezim_jit_flush_plain_real", Linkage::Import, &fl_sig)
                            .map_err(|_| ())?;
                        let headers = plain_real_targets
                            .iter()
                            .map(|&id| {
                                plain_real_header(
                                    self.signal_signed_snapshot.get(id).copied().unwrap_or(false),
                                )
                            })
                            .collect();
                        let pending = builder.create_sized_stack_slot(StackSlotData::new(
                            StackSlotKind::ExplicitSlot,
                            (plain_real_targets.len() * 4) as u32,
                            2,
                        ));
                        self.plain_native_used = true;
                        Some(PlainNative {
                            ctx_ptr,
                            mirror_ptr,
                            headers,
                            flush: self.module.declare_func_in_func(fl, &mut builder.func),
                            pending,
                            mask: builder.declare_var(types::I64),
                            count: builder.declare_var(types::I64),
                        })
                    }
                    _ => None,
                };
                let tr = self
                    .module
                    .declare_function("xezim_jit_time_read", Linkage::Import, &tr_sig)
                    .map_err(|_| ())?;
                let pw = self
                    .module
                    .declare_function("xezim_jit_real_pow", Linkage::Import, &rm_sig)
                    .map_err(|_| ())?;
                let mut nt_sig = self.module.make_signature();
                nt_sig.params.push(AbiParam::new(pointer_type)); // sim
                nt_sig.params.push(AbiParam::new(types::I64)); // id
                nt_sig.params.push(AbiParam::new(types::I64)); // value plane
                nt_sig.params.push(AbiParam::new(types::I64)); // x/z plane
                nt_sig.params.push(AbiParam::new(types::I32)); // width
                nt_sig.params.push(AbiParam::new(types::I64)); // static type
                let nt = self
                    .module
                    .declare_function("xezim_jit_nba_typed", Linkage::Import, &nt_sig)
                    .map_err(|_| ())?;
                let nd = self
                    .module
                    .declare_function("xezim_jit_nba_delayed", Linkage::Import, &nd_sig)
                    .map_err(|_| ())?;
                let mut math = Vec::new();
                for insn in insns {
                    if let Insn::RealMath(_, _, _, op) = insn {
                        if math.iter().any(|(o, _)| o == op) {
                            continue;
                        }
                        if let Some((name, _)) = real_math_bridge(*op) {
                            let id = self
                                .module
                                .declare_function(name, Linkage::Import, &rm_sig)
                                .map_err(|_| ())?;
                            let fr = self.module.declare_func_in_func(id, &mut builder.func);
                            math.push((*op, fr));
                        }
                    }
                }
                Some(RealRefs {
                    store_real: self.module.declare_func_in_func(sr, &mut builder.func),
                    store_real_plain: self.module.declare_func_in_func(srp, &mut builder.func),
                    plain_real_targets,
                    plain,
                    time_read: self.module.declare_func_in_func(tr, &mut builder.func),
                    nba_delayed: self.module.declare_func_in_func(nd, &mut builder.func),
                    real_to_int: self.module.declare_func_in_func(ri, &mut builder.func),
                    pow: self.module.declare_func_in_func(pw, &mut builder.func),
                    nba_typed: self.module.declare_func_in_func(nt, &mut builder.func),
                    math,
                })
            };
            // Register types at the current pc (`jit_real`): reset from the
            // analysis at each basic-block entry, advanced by `transfer`.
            let mut tstate: Vec<jit_real::Ty> = vec![jit_real::Ty::Unset; num_regs as usize];
            let mut rr_buf: Vec<bool> = vec![false; num_regs as usize];
            // Ctrl-C poll on loop back-edges (see `xezim_jit_take_interrupt`):
            // the flag's address and the shared block that takes the
            // interrupt, created on the first backward branch.
            let loop_stop_addr = crate::compiler::interrupt::loop_stop_flag_addr() as i64;
            let mut intr_block: Option<cranelift::codegen::ir::Block> = None;

            // EXPERIMENT: skip the X/Z prelude entirely to measure how
            // much it costs vs the JIT body itself. This is UNSOUND for
            // signals that are X/Z at runtime — only safe to test on
            // workloads where signals are determinate after reset.
            // The codegen above is now 4-STATE: every register carries a
            // val plane and an xz plane, and each operator implements the
            // LRM's unknown-propagation rules. The pre-check that bailed the
            // whole block when any input carried X/Z is therefore obsolete —
            // and it was not cheap: on the C906 SoC it fired on 96.6% of
            // eligible comb evaluations, so those paid a call plus the scan
            // and then ran interpreted anyway. Kept behind
            // `XEZIM_JIT_XZ_BAIL=1` purely as a bisection aid.
            if std::env::var("XEZIM_JIT_XZ_BAIL").is_err()
                || std::env::var("XEZIM_JIT_SKIP_XZ").is_ok()
            {
                let _ = (xz_check_ref, fallback_block, &input_ids);
                builder
                    .ins()
                    .jump(entry_block, &[BlockArg::Value(prelude_sim_ptr)]);
            } else if input_ids.is_empty() {
                // No reads — no X/Z risk. Fall straight through.
                builder
                    .ins()
                    .jump(entry_block, &[BlockArg::Value(prelude_sim_ptr)]);
            } else if xz_ptr != 0 {
                // Inline prelude: load `signal_has_xz[id]` (a u8) for
                // each input id and OR them. Branches to fallback if
                // any byte is non-zero. Avoids the C-call to
                // `xezim_jit_inputs_have_xz` per block dispatch.
                let xz_base = builder.ins().iconst(pointer_type, xz_ptr as i64);
                let mut acc = builder.ins().iconst(types::I8, 0);
                for &id in input_ids.iter() {
                    if id >= xz_len {
                        // Skip out-of-range ids (keeps inline prelude
                        // safe even if signal_has_xz hasn't been
                        // resized). Matches the bridge fn's `continue`.
                        continue;
                    }
                    let byte =
                        builder
                            .ins()
                            .load(types::I8, MemFlags::trusted(), xz_base, id as i32);
                    acc = builder.ins().bor(acc, byte);
                }
                builder.ins().brif(
                    acc,
                    fallback_block,
                    &[],
                    entry_block,
                    &[BlockArg::Value(prelude_sim_ptr)],
                );
            } else {
                // Materialise input_ids as a fixed stack-slot u32 array,
                // then call xezim_jit_inputs_have_xz(sim, ptr, n).
                let slot_size = (input_ids.len() * 4) as u32;
                let id_slot = builder.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    slot_size,
                    2,
                ));
                for (i, &id) in input_ids.iter().enumerate() {
                    let id_val = builder.ins().iconst(types::I32, id as i64);
                    builder.ins().stack_store(id_val, id_slot, (i * 4) as i32);
                }
                let ids_ptr = builder.ins().stack_addr(pointer_type, id_slot, 0);
                let n_val = builder.ins().iconst(types::I32, input_ids.len() as i64);
                let call = builder
                    .ins()
                    .call(xz_check_ref, &[prelude_sim_ptr, ids_ptr, n_val]);
                let xz_rc = builder.inst_results(call)[0];
                // Branch: rc != 0 → fallback_block (return 1); rc == 0 →
                // jump to entry_block with sim_ptr.
                builder.ins().brif(
                    xz_rc,
                    fallback_block,
                    &[],
                    entry_block,
                    &[BlockArg::Value(prelude_sim_ptr)],
                );
            }
            builder.seal_block(prelude_block);

            // Fallback block: return 1 (transient, exec_bytecode keeps JIT
            // armed and runs the interpreter for this execution).
            builder.switch_to_block(fallback_block);
            let one = builder.ins().iconst(types::I32, 1);
            builder.ins().return_(&[one]);
            builder.seal_block(fallback_block);

            // Switch to the original entry block (= pc_to_block[0]).
            builder.switch_to_block(entry_block);
            let sim_ptr = builder.block_params(entry_block)[0];
            if let Some(pn) = real_refs.as_ref().and_then(|r| r.plain.as_ref()) {
                let zero = builder.ins().iconst(types::I64, 0);
                builder.def_var(pn.mask, zero);
                builder.def_var(pn.count, zero);
            }

            // One Cranelift variable per plane of each VM register: the
            // frontend builds SSA form from them, so registers live in
            // machine registers across the block instead of being stored and
            // reloaded through the stack after every instruction. Reading a
            // register no path has defined yet gives 0. The only memory a
            // register needs is the out-pointer pair of the fused load
            // bridge, which gets its own scratch slots (`load2_out`).
            //
            // Second plane: the X/Z bits of each VM register, same encoding as
            // `Value`'s inline form (val bit + xz bit per position). Without
            // it the JIT can only run when every input is 2-state, which on
            // 4-state RTL is the rare case, not the common one.
            let reg_slots: Vec<Variable> = (0..num_regs as usize)
                .map(|_| builder.declare_var(types::I64))
                .collect();
            let xz_slots: Vec<Variable> = (0..num_regs as usize)
                .map(|_| builder.declare_var(types::I64))
                .collect();

            let resolve_target = |t: usize,
                                  pc_to_block: &Vec<Option<cranelift::codegen::ir::Block>>|
             -> cranelift::codegen::ir::Block {
                if t < pc_to_block.len() {
                    pc_to_block[t].unwrap_or(exit_block)
                } else {
                    exit_block
                }
            };

            // Walk insns, switching blocks at leaders, emitting terminators
            // for branches/jumps. `live` tracks whether the current block
            // is still open (no terminator emitted yet).
            //
            // JIT Stage 4 Tier A: borrow the signal_widths snapshot so
            // the NbaAssign case below can compile-time-decide between
            // the slow xezim_jit_schedule_nba (with width arg) and the
            // leaner xezim_jit_schedule_nba_fast (no width arg, assumes
            // val_bits already matches signal_widths[sig_id]).
            let signal_widths = &self.signal_widths_snapshot;
            let signal_signed = &self.signal_signed_snapshot;
            // JIT Stage 4 Tier C Path C1: cache the side-queue config
            // so NbaAssign can emit an inline write to the queue
            // (no FFI) when conditions are met.
            let nba_side_queue = self.nba_side_queue;
            // JIT Stage 2: cache the inline_bits pointer so the
            // LoadSignal / LoadSignalSigned cases below can emit a
            // direct load instead of the FFI bridge call.  Stride is
            // 16 bytes per entry; offset 0 holds val_bits (the only
            // field the JIT needs since the X/Z prelude already
            // checked xz_bits for input ids).
            let inline_storage = self.inline_bits_ptr;
            let mut live = true;
            // Static per-register widths + signedness for the post-op
            // masking pass and the signed-op handling in emit_insn.
            let mut reg_widths: Vec<u32> = vec![0; num_regs as usize];
            let mut reg_signed: Vec<bool> = vec![false; num_regs as usize];
            for (i, insn) in insns.iter().enumerate() {
                if i != 0 && is_leader[i] {
                    let new_b = pc_to_block[i].unwrap();
                    if live {
                        builder.ins().jump(new_b, &[]);
                    }
                    builder.switch_to_block(new_b);
                    live = true;
                }
                if let Some(e) = typing.entry.get(&i) {
                    tstate.clone_from(e);
                    for (b, t) in rr_buf.iter_mut().zip(&tstate) {
                        *b = t.is_real();
                    }
                }
                let rr: &[bool] = &rr_buf;
                // Native plain-real stores defer their bookkeeping; run it
                // before anything that could observe it or mark another
                // signal (`plain_flush_needed`), so the order of the dirty
                // list is the VM's.
                if live
                    && let Some(refs) = real_refs.as_ref()
                    && refs.plain.is_some()
                    && plain_flush_needed(insn, typing.insn[i], &refs.plain_real_targets)
                {
                    emit_plain_flush(&mut builder, refs, sim_ptr, pointer_type);
                }
                match insn {
                    // §9.4.5: the delayed nonblocking assignment, with the
                    // static type of both registers baked into a descriptor
                    // the bridge rebuilds the VM's `Value`s from.
                    Insn::NbaAssignDelayedReg(d) => {
                        let ty = |r: u16| -> Result<(bool, u32, bool), ()> {
                            let real = rr[r as usize];
                            let w = if real { 64 } else { reg_widths[r as usize] };
                            if w == 0 || w > 64 {
                                return Err(());
                            }
                            Ok((real, w, !real && reg_signed[r as usize]))
                        };
                        let desc = Box::new(JitDelayedNba {
                            data: (**d).clone(),
                            value_ty: ty(d.value_reg)?,
                            delay_ty: ty(d.delay_reg)?,
                        });
                        let dp = builder
                            .ins()
                            .iconst(pointer_type, &*desc as *const JitDelayedNba as i64);
                        self.delayed_nbas.push(desc);
                        let (vv, vx) =
                            ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, d.value_reg);
                        let (dv, dx) =
                            ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, d.delay_reg);
                        let refs = real_refs.as_ref().ok_or(())?;
                        builder
                            .ins()
                            .call(refs.nba_delayed, &[sim_ptr, dp, vv, vx, dv, dx]);
                    }
                    other
                        if typing.insn[i]
                            && !matches!(
                                other,
                                Insn::BranchIfFalse(..)
                                    | Insn::CmpBranch(..)
                                    | Insn::CmpBranchConst(..)
                                    | Insn::LoadConst(..)
                                    | Insn::LoadSignal(..)
                                    | Insn::LoadSignalSigned(..)
                                    | Insn::Move(..)
                            ) =>
                    {
                        let refs = real_refs.as_ref().ok_or(())?;
                        if emit_real_insn(
                            &mut builder,
                            other,
                            sim_ptr,
                            &reg_slots,
                            &xz_slots,
                            rr,
                            &reg_widths,
                            &reg_signed,
                            refs,
                            pointer_type,
                        )
                        .is_err()
                        {
                            if std::env::var("XEZIM_JIT_BAIL_TRACE").is_ok() {
                                eprintln!(
                                    "[JITBAIL] pc={} real {}",
                                    i,
                                    crate::compiler::bytecode::insn_opcode_name(other)
                                );
                            }
                            return Err(());
                        }
                    }
                    Insn::BranchIfFalse(cond, target) => {
                        // §12.4 truth = any DEFINITE 1 (v & ~x): with raw
                        // val planes a Z bit carries v=1, so the bare plane
                        // is no longer a valid truth test.
                        let cv0 =
                            builder.use_var(reg_slots[*cond as usize]);
                        let cx0 = builder.use_var(xz_slots[*cond as usize]);
                        let cv = if rr[*cond as usize] {
                            // A real is true when it is not 0.0 (`is_nonzero`).
                            let fv = builder.ins().bitcast(types::F64, MemFlags::new(), cv0);
                            let z = builder.ins().f64const(0.0);
                            builder.ins().fcmp(FloatCC::NotEqual, fv, z)
                        } else {
                            let ncx = builder.ins().bnot(cx0);
                            builder.ins().band(cv0, ncx)
                        };
                        let target_b = resolve_target(*target as usize, &pc_to_block);
                        let fall_b = if i + 1 < n {
                            pc_to_block[i + 1].unwrap_or(exit_block)
                        } else {
                            exit_block
                        };
                        // brif: if cv != 0 -> fall_b (cond true, don't branch)
                        //        else     -> target_b (cond false, take branch)
                        builder.ins().brif(cv, fall_b, &[], target_b, &[]);
                        live = false;
                    }
                    Insn::Jump(target) => {
                        let target_b = resolve_target(*target as usize, &pc_to_block);
                        if (*target as usize) <= i {
                            // Loop back-edge: poll the Ctrl-C flag, or a long
                            // loop inside one time slot never stops.
                            let ib = *intr_block.get_or_insert_with(|| builder.create_block());
                            let fa = builder.ins().iconst(pointer_type, loop_stop_addr);
                            let f = builder.ins().load(types::I8, MemFlags::trusted(), fa, 0);
                            builder.ins().brif(f, ib, &[], target_b, &[]);
                        } else {
                            builder.ins().jump(target_b, &[]);
                        }
                        live = false;
                    }
                    // Fused LogNot + BranchIfFalse: jump unless DEFINITE
                    // zero — an X condition takes the branch, exactly like
                    // the interpreter's `is_nonzero() != Some(false)`.
                    Insn::BranchUnlessZero(cond, target) => {
                        let (cv, cx) =
                            ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, *cond);
                        let nz = builder.ins().bor(cv, cx);
                        let target_b = resolve_target(*target as usize, &pc_to_block);
                        let fall_b = if i + 1 < n {
                            pc_to_block[i + 1].unwrap_or(exit_block)
                        } else {
                            exit_block
                        };
                        if (*target as usize) <= i {
                            // do-while back-edge: poll as `Insn::Jump` does.
                            let ib = *intr_block.get_or_insert_with(|| builder.create_block());
                            let check_b = builder.create_block();
                            builder.ins().brif(nz, check_b, &[], fall_b, &[]);
                            builder.switch_to_block(check_b);
                            let fa = builder.ins().iconst(pointer_type, loop_stop_addr);
                            let f = builder.ins().load(types::I8, MemFlags::trusted(), fa, 0);
                            builder.ins().brif(f, ib, &[], target_b, &[]);
                        } else {
                            builder.ins().brif(nz, target_b, &[], fall_b, &[]);
                        }
                        live = false;
                    }
                    // Fused compare+branch: compute the compare into the
                    // embedded dead register with the SAME emitters as the
                    // unfused insns, then branch on definite-true (v & ~x).
                    Insn::CmpBranchConst(b_cmp_branch_const) => {let (kind, src, k, tmp, target) = (&b_cmp_branch_const.kind, &b_cmp_branch_const.src, &b_cmp_branch_const.val, &b_cmp_branch_const.tmp, &b_cmp_branch_const.target);
                        if typing.insn[i] {
                            // §11.4.5 `==` with a real side (`Value::is_equal`:
                            // both sides `to_f64`, compared as Rust compares).
                            if k.is_fill
                                || *kind != crate::compiler::bytecode::BinOpConstKind::Eq
                            {
                                return Err(());
                            }
                            let a = real_f64(
                                &mut builder,
                                pointer_type,
                                &reg_slots,
                                &xz_slots,
                                rr,
                                &reg_widths,
                                &reg_signed,
                                *src,
                            )?;
                            let kf = builder.ins().f64const(k.to_f64());
                            let c = builder.ins().fcmp(FloatCC::Equal, a, kf);
                            let cv = builder.ins().uextend(types::I64, c);
                            let zero = builder.ins().iconst(types::I64, 0);
                            st2(&mut builder, pointer_type, &reg_slots, &xz_slots, *tmp, cv, zero);
                        } else {
                        if k.is_fill || k.is_real || k.width > 64 {
                            return Err(());
                        }
                        let cmp = Insn::BinOpConst(crate::compiler::bytecode::BinOpConstData::boxed(*tmp, *src, k.clone(), *kind));
                        {
                            let mut ec = JitCtx {
                                sim_ptr,
                                regs: &reg_slots,
                                xz: &xz_slots,
                                reg_w: &reg_widths,
                                reg_s: &reg_signed,
                                sig_w: signal_widths,
                                inline_storage,
                                load_ref,
                                load_xz_ref,
                                load2_ref,
                                load_slice_ref,
                                load_slice_xz_ref,
                                store_4s_ref,
                                nba_4s_ref,
                                nba_range_ref,
                                nba_bit_ref,
                                blk_range_ref,
                                pointer_type,
                                tpl,
                            };
                            emit_insn(&mut builder, &mut ec, &cmp)?;
                        }
                        }
                        let (tv, tx) = ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, *tmp);
                        let ntx = builder.ins().bnot(tx);
                        let known1 = builder.ins().band(tv, ntx);
                        let target_b = resolve_target(*target as usize, &pc_to_block);
                        let fall_b = if i + 1 < n {
                            pc_to_block[i + 1].unwrap_or(exit_block)
                        } else {
                            exit_block
                        };
                        builder.ins().brif(known1, fall_b, &[], target_b, &[]);
                        live = false;
                    }
                    Insn::CmpBranch(b_cmp_branch) => {let (kind, l, r, tmp, target) = (&b_cmp_branch.kind, &b_cmp_branch.l, &b_cmp_branch.r, &b_cmp_branch.r#tmp, &b_cmp_branch.target);
                        use crate::compiler::bytecode::CmpKind as CK;
                        if typing.insn[i] {
                            emit_real_cmp(
                                &mut builder,
                                pointer_type,
                                &reg_slots,
                                &xz_slots,
                                rr,
                                &reg_widths,
                                &reg_signed,
                                *kind,
                                *tmp,
                                *l,
                                *r,
                            )?;
                        } else {
                        match kind {
                            CK::CaseEq => {
                                let (lv, lx) =
                                    ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, *l);
                                let (rv, rx) =
                                    ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, *r);
                                let both_signed =
                                    reg_signed[*l as usize] && reg_signed[*r as usize];
                                let ext = case_eq_planes(
                                    &mut builder,
                                    (lv, lx),
                                    (rv, rx),
                                    (reg_widths[*l as usize], reg_widths[*r as usize]),
                                    both_signed,
                                );
                                let zero = builder.ins().iconst(types::I64, 0);
                                st2(
                                    &mut builder,
                                    pointer_type,
                                    &reg_slots,
                                    &xz_slots,
                                    *tmp,
                                    ext,
                                    zero,
                                );
                            }
                            _ => {
                                let cc = match kind {
                                    CK::Eq => IntCC::Equal,
                                    CK::Neq => IntCC::NotEqual,
                                    CK::Lt => IntCC::UnsignedLessThan,
                                    CK::Leq => IntCC::UnsignedLessThanOrEqual,
                                    CK::Gt => IntCC::UnsignedGreaterThan,
                                    CK::Geq => IntCC::UnsignedGreaterThanOrEqual,
                                    CK::CaseEq => unreachable!(),
                                };
                                emit_cmp(
                                    &mut builder,
                                    pointer_type,
                                    &reg_slots,
                                    &xz_slots,
                                    &reg_widths,
                                    &reg_signed,
                                    *tmp,
                                    *l,
                                    *r,
                                    cc,
                                );
                            }
                        }
                        }
                        let (tv, tx) = ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, *tmp);
                        let ntx = builder.ins().bnot(tx);
                        let known1 = builder.ins().band(tv, ntx);
                        let target_b = resolve_target(*target as usize, &pc_to_block);
                        let fall_b = if i + 1 < n {
                            pc_to_block[i + 1].unwrap_or(exit_block)
                        } else {
                            exit_block
                        };
                        builder.ins().brif(known1, fall_b, &[], target_b, &[]);
                        live = false;
                    }
                    // Fused `if (!sig[bit]) goto target`. §12.4 truth: a bit
                    // is true iff it is a DEFINITE 1 (val=1, xz=0), so the
                    // branch condition is computed from both planes exactly —
                    // an X input takes the not-taken=false path just like the
                    // interpreter's `bit_select(..).is_true()`.
                    Insn::BranchIfSignalFalse(sig_id, target, bit) => {
                        let (v, x) = match raw_sig_loads(
                            &mut builder,
                            tpl,
                            pointer_type,
                            inline_storage,
                            *sig_id,
                        ) {
                            Some(p) => p,
                            None => {
                                let id = tpl.id(&mut builder, types::I32, *sig_id as u64);
                                let call = builder.ins().call(load_ref, &[sim_ptr, id]);
                                let v = builder.inst_results(call)[0];
                                let xcall = builder.ins().call(load_xz_ref, &[sim_ptr, id]);
                                (v, builder.inst_results(xcall)[0])
                            }
                        };
                        let nx = builder.ins().bnot(x);
                        let mut known1 = builder.ins().band(v, nx);
                        if *bit != u32::MAX {
                            let sh = builder.ins().iconst(types::I64, *bit as i64);
                            let shifted = builder.ins().ushr(known1, sh);
                            let one = builder.ins().iconst(types::I64, 1);
                            known1 = builder.ins().band(shifted, one);
                        }
                        let target_b = resolve_target(*target as usize, &pc_to_block);
                        let fall_b = if i + 1 < n {
                            pc_to_block[i + 1].unwrap_or(exit_block)
                        } else {
                            exit_block
                        };
                        builder.ins().brif(known1, fall_b, &[], target_b, &[]);
                        live = false;
                    }
                    // Case jump table: x/z selector -> default (matches the
                    // interpreter: any unknown bit matches no constant
                    // pattern), out-of-range -> default via br_table.
                    Insn::CaseJump(src, cj) => {
                        let (v, x) = ld2(&mut builder, pointer_type, &reg_slots, &xz_slots, *src);
                        let default_b = resolve_target(cj.default as usize, &pc_to_block);
                        let bounds_b = builder.create_block();
                        builder.ins().brif(x, default_b, &[], bounds_b, &[]);
                        builder.switch_to_block(bounds_b);
                        let len = builder.ins().iconst(types::I64, cj.table.len() as i64);
                        let oob = builder
                            .ins()
                            .icmp(IntCC::UnsignedGreaterThanOrEqual, v, len);
                        let dispatch_b = builder.create_block();
                        builder.ins().brif(oob, default_b, &[], dispatch_b, &[]);
                        builder.switch_to_block(dispatch_b);
                        let idx32 = builder.ins().ireduce(types::I32, v);
                        let arm_blocks: Vec<cranelift::codegen::ir::Block> = cj
                            .table
                            .iter()
                            .map(|&t| resolve_target(t as usize, &pc_to_block))
                            .collect();
                        let pool = &mut builder.func.dfg.value_lists;
                        let default_call = BlockCall::new(default_b, core::iter::empty(), pool);
                        let arm_calls: Vec<BlockCall> = arm_blocks
                            .iter()
                            .map(|&b| BlockCall::new(b, core::iter::empty(), pool))
                            .collect();
                        let jt =
                            builder.create_jump_table(JumpTableData::new(default_call, &arm_calls));
                        builder.ins().br_table(idx32, jt);
                        live = false;
                    }
                    // JIT Stage 4 Tier C Path C1: when width matches AND
                    // the side queue is configured, emit a full inline
                    // write — load len, write (sig_id, val_bits) into
                    // queue[len], bump len.  No FFI call.  Saves ~25-30 ns
                    // per NBA vs the Tier A fast bridge.
                    // DISABLED for 4-state: the side-queue entry is 16 bytes
                    // (u32 id + pad + u64 val) with no room for the X/Z plane,
                    // so this path silently dropped every unknown. Re-enabling
                    // it needs a wider entry.
                    Insn::NbaAssign(sig_id, val_reg, width)
                        if FOUR_STATE_NBA_FAST_OK
                            && signal_widths
                                .get(*sig_id as usize)
                                .map_or(false, |&w| w == *width)
                            && nba_side_queue.is_some() =>
                    {
                        let (base_ptr, len_ptr, _cap) = nba_side_queue.unwrap();
                        let v =
                            builder.use_var(reg_slots[*val_reg as usize]);
                        // Load current length (u32) from *len_ptr.
                        let len_addr = builder.ins().iconst(pointer_type, len_ptr as i64);
                        let len = builder
                            .ins()
                            .load(types::I32, MemFlags::trusted(), len_addr, 0);
                        // Compute slot address: base + len * 16 (sizeof JitNbaSideEntry).
                        let base = builder.ins().iconst(pointer_type, base_ptr as i64);
                        let len64 = builder.ins().uextend(types::I64, len);
                        let entry_size = builder.ins().iconst(types::I64, 16);
                        let offset = builder.ins().imul(len64, entry_size);
                        let slot = builder.ins().iadd(base, offset);
                        // Write signal_id (u32) at offset 0.
                        let sid = tpl.id(&mut builder, types::I32, *sig_id as u64);
                        builder.ins().store(MemFlags::trusted(), sid, slot, 0);
                        // Write val_bits (u64) at offset 8 (skip the 4-byte
                        // pad after signal_id).
                        builder.ins().store(MemFlags::trusted(), v, slot, 8);
                        // Increment len.
                        let one = builder.ins().iconst(types::I32, 1);
                        let new_len = builder.ins().iadd(len, one);
                        builder
                            .ins()
                            .store(MemFlags::trusted(), new_len, len_addr, 0);
                    }
                    // JIT Stage 4 Tier A: when the Insn::NbaAssign's
                    // width matches the signal's declared width, emit
                    // a call to the leaner nba_fast bridge (3-arg, no
                    // width).  Otherwise fall through to the existing
                    // 4-arg bridge below.
                    // DISABLED for 4-state: the 3-arg fast bridge carries only
                    // the value plane.
                    Insn::NbaAssign(sig_id, val_reg, width)
                        if FOUR_STATE_NBA_FAST_OK
                            && signal_widths
                                .get(*sig_id as usize)
                                .map_or(false, |&w| w == *width) =>
                    {
                        let v =
                            builder.use_var(reg_slots[*val_reg as usize]);
                        let id = tpl.id(&mut builder, types::I64, *sig_id as u64);
                        builder.ins().call(nba_fast_ref, &[sim_ptr, id, v]);
                    }
                    // JIT Stage 2: inline LoadSignal / LoadSignalSigned
                    // when signal_inline_bits storage is available.
                    // Replaces an FFI call (~10-20 ns per load) with a
                    // single u64 load from a baked-in pointer + offset.
                    // Falls through to the FFI path when storage is
                    // unset (XEZIM_INLINE_BITS=0) or sid out of range.
                    Insn::LoadSignal(dest, sig_id) if inline_storage.map_or(false, |(_, len)| (*sig_id as u32) < len) => {
                        let (base_ptr, _len) = inline_storage.unwrap();
                        let (base, entry_off) = tpl.entry(&mut builder, pointer_type, base_ptr, *sig_id);
                        // Each `[u64; 2]` entry is 16 bytes: val_bits at offset
                        // 0, xz_bits at offset 8. BOTH planes must be written.
                        // Storing only the value plane left `xz_slots[dest]`
                        // holding whatever the register last had, so every X/Z
                        // signal read back as a determinate value — silently
                        // wrong results, not a crash. (Verified: it wedges the
                        // C906 under `XEZIM_JIT=1 XEZIM_INLINE_BITS=1`.) This
                        // is the same trap that took the NBA fast paths out of
                        // service in `FOUR_STATE_NBA_FAST_OK` above; the read
                        // path was missed at the time.
                        let offset = entry_off;
                        let val = builder
                            .ins()
                            .load(types::I64, MemFlags::trusted(), base, offset);
                        let xzv =
                            builder
                                .ins()
                                .load(types::I64, MemFlags::trusted(), base, offset + 8);
                        st2(
                            &mut builder,
                            pointer_type,
                            &reg_slots,
                            &xz_slots,
                            *dest,
                            val,
                            xzv,
                        );
                    }, Insn::LoadSignalSigned(dest, sig_id) if inline_storage.map_or(false, |(_, len)| (*sig_id as u32) < len) => {
                        let (base_ptr, _len) = inline_storage.unwrap();
                        let (base, entry_off) = tpl.entry(&mut builder, pointer_type, base_ptr, *sig_id);
                        // Each `[u64; 2]` entry is 16 bytes: val_bits at offset
                        // 0, xz_bits at offset 8. BOTH planes must be written.
                        // Storing only the value plane left `xz_slots[dest]`
                        // holding whatever the register last had, so every X/Z
                        // signal read back as a determinate value — silently
                        // wrong results, not a crash. (Verified: it wedges the
                        // C906 under `XEZIM_JIT=1 XEZIM_INLINE_BITS=1`.) This
                        // is the same trap that took the NBA fast paths out of
                        // service in `FOUR_STATE_NBA_FAST_OK` above; the read
                        // path was missed at the time.
                        let offset = entry_off;
                        let val = builder
                            .ins()
                            .load(types::I64, MemFlags::trusted(), base, offset);
                        let xzv =
                            builder
                                .ins()
                                .load(types::I64, MemFlags::trusted(), base, offset + 8);
                        st2(
                            &mut builder,
                            pointer_type,
                            &reg_slots,
                            &xz_slots,
                            *dest,
                            val,
                            xzv,
                        );
                    }
                    // AST fallback statement: one bridge call into the
                    // interpreter, scope hint applied around it. The Arc'd
                    // Statement pointer stays valid for the JIT module’s lifetime.
                    Insn::StmtFallback(payload) => {
                        self.fallback_statements.push(payload.0.clone());
                        let stmt_ptr = std::sync::Arc::as_ptr(&payload.0) as i64;
                        let sp = builder.ins().iconst(pointer_type, stmt_ptr);
                        let (hp, hl) = self.block_scope_hint.unwrap_or((0, 0));
                        let hpc = builder.ins().iconst(pointer_type, hp as i64);
                        let hlc = builder.ins().iconst(types::I64, hl as i64);
                        let call = builder.ins().call(fb_ref, &[sim_ptr, sp, hpc, hlc]);
                        let finished = builder.inst_results(call)[0];
                        let resume = builder.create_block();
                        // §20.2: a terminating fallback completes the native
                        // block; returning success avoids interpreter replay.
                        builder.ins().brif(finished, exit_block, &[], resume, &[]);
                        builder.switch_to_block(resume);
                    }
                    // A constant that differs between the blocks sharing
                    // this body comes from the caller's map.
                    Insn::LoadConst(dest, _) if tpl.has_konst(i) => {
                        let (c, cx) = tpl.konst(&mut builder, i).ok_or(())?;
                        st2(&mut builder, pointer_type, &reg_slots, &xz_slots, *dest, c, cx);
                    }
                    Insn::NbaAssignConst(b) if tpl.has_konst(i) => {
                        let (vc, xc) = tpl.konst(&mut builder, i).ok_or(())?;
                        let id = tpl.id(&mut builder, types::I64, b.signal_id as u64);
                        let wc = builder.ins().iconst(types::I32, b.width as i64);
                        builder.ins().call(nba_4s_ref, &[sim_ptr, id, vc, xc, wc]);
                    }
                    other => {
                        let emitted = {
                            let mut ec = JitCtx {
                                sim_ptr,
                                regs: &reg_slots,
                                xz: &xz_slots,
                                reg_w: &reg_widths,
                                reg_s: &reg_signed,
                                sig_w: signal_widths,
                                inline_storage,
                                load_ref,
                                load_xz_ref,
                                load2_ref,
                                load_slice_ref,
                                load_slice_xz_ref,
                                store_4s_ref,
                                nba_4s_ref,
                                nba_range_ref,
                                nba_bit_ref,
                                blk_range_ref,
                                pointer_type,
                                tpl,
                            };
                            emit_insn(&mut builder, &mut ec, other)
                        };
                        if emitted.is_err() {
                            if std::env::var("XEZIM_JIT_BAIL_TRACE").is_ok() {
                                eprintln!(
                                    "[JITBAIL] pc={} {}",
                                    i,
                                    crate::compiler::bytecode::insn_opcode_name(other)
                                );
                            }
                            return Err(());
                        }
                        // Width mask: keep the result within the width the
                        // interpreter's `Value` would have had (see
                        // `insn_result_width`). Both planes — the whole-X
                        // paths write -1 into the xz plane.
                        if let Some((d, w)) = insn_result_width(other, &reg_widths, signal_widths) {
                            let mask = (1u64 << w) - 1;
                            let mc = builder.ins().iconst(types::I64, mask as i64);
                            let v = builder.use_var(reg_slots[d as usize]);
                            let mv = builder.ins().band(v, mc);
                            builder.def_var(reg_slots[d as usize], mv);
                            let x = builder.use_var(xz_slots[d as usize]);
                            let mx = builder.ins().band(x, mc);
                            builder.def_var(xz_slots[d as usize], mx);
                        }
                    }
                }
                // Register width/signedness tracking runs for EVERY insn —
                // the inline arms above (Stage-2 loads, fast NBA, branches)
                // used to skip it, so a LoadSignalSigned handled inline left
                // its register unsigned and every later compare/mask on it
                // was wrong (clearsigned battery: signed compares read
                // unsigned once the SoA loads made the inline arm the
                // default path).
                update_reg_meta(
                    insn,
                    &mut reg_widths,
                    &mut reg_signed,
                    signal_widths,
                    signal_signed,
                );
                // A real register is a 64-bit `f64` pattern whatever the
                // integral tracking above inferred; a time read has the
                // width of its `Value` (§20.3); a real converted in place to
                // an integer is unsigned (`Value::from_real_wrapped`).
                if real_refs.is_some() {
                    if let Insn::Resize(x, _) = insn
                        && rr_buf[*x as usize]
                    {
                        reg_signed[*x as usize] = false;
                    }
                    if let Insn::RealToInt(x) = insn
                        && rr_buf[*x as usize]
                    {
                        reg_widths[*x as usize] = 64;
                        reg_signed[*x as usize] = false;
                    }
                    jit_real::transfer(insn, &mut tstate, &self.signal_real_snapshot);
                    if let Insn::Resize(x, _) | Insn::RealToInt(x) = insn {
                        rr_buf[*x as usize] = tstate[*x as usize].is_real();
                    }
                    if let Some(d) = crate::compiler::bytecode::BytecodeCompiler::dest_reg(insn) {
                        rr_buf[d as usize] = tstate[d as usize].is_real();
                    }
                }
                if let Some(d) = crate::compiler::bytecode::BytecodeCompiler::dest_reg(insn) {
                    let d = d as usize;
                    if rr_buf[d] {
                        reg_widths[d] = 64;
                        reg_signed[d] = false;
                    } else if let Insn::TimeRead(_, k) = insn {
                        let stime = *k == crate::compiler::bytecode::TimeReadKind::STime;
                        reg_widths[d] = if stime { 32 } else { 64 };
                        reg_signed[d] = false;
                    }
                }
            }
            // If control falls off the end still live, jump to exit.
            if live {
                builder.ins().jump(exit_block, &[]);
            }
            if let Some(ib) = intr_block {
                builder.switch_to_block(ib);
                if let Some(refs) = real_refs.as_ref() {
                    emit_plain_flush(&mut builder, refs, sim_ptr, pointer_type);
                }
                builder.ins().call(intr_ref, &[sim_ptr]);
                builder.ins().jump(exit_block, &[]);
            }
            // Emit return in exit_block.
            builder.switch_to_block(exit_block);
            if let Some(refs) = real_refs.as_ref() {
                emit_plain_flush(&mut builder, refs, sim_ptr, pointer_type);
            }
            let zero = builder.ins().iconst(types::I32, 0);
            builder.ins().return_(&[zero]);
            builder.seal_all_blocks();
            builder.finalize();
            if std::env::var("XEZIM_JIT_CLIF").is_ok() {
                eprintln!("[CLIF]\n{}", ctx.func.display());
            }

            // Define + finalize the function.
            let fn_name = {
                self.next_id += 1;
                format!("xezim_block_{}", self.next_id)
            };
            let func_id = self
                .module
                .declare_function(&fn_name, Linkage::Export, &ctx.func.signature)
                .map_err(|_| ())?;
            self.module
                .define_function(func_id, &mut ctx)
                .map_err(|_| ())?;
            self.module.clear_context(&mut ctx);
            Ok(func_id)
        }
    }

    /// A function `JitModule::try_define_with_xz_hint` defined and
    /// `finalize_defined` has yet to finalize.
    pub struct JitPending(FuncId);

    /// The planes an `NbaAssignConst` stores. §10.7: a signed constant
    /// extends by its sign, as `store_planes` extends a register.
    fn nba_const_planes(k: &xezim_core::Value) -> (u64, u64) {
        let (mut kv, mut kx) = k.raw_bits();
        if k.is_signed && (1..64).contains(&k.width) {
            let sh = 64 - k.width;
            kv = (((kv << sh) as i64) >> sh) as u64;
            kx = (((kx << sh) as i64) >> sh) as u64;
        }
        (kv, kx)
    }

    /// Collect the signal ids `insn` names, in operand order, and zero them
    /// (and a dense array's name) so what remains is the operation alone.
    /// False for an operand code sharing cannot map (a named array).
    fn take_signal_operands(insn: &mut Insn, ids: &mut Vec<u32>) -> bool {
        use crate::compiler::bytecode::ArrayOperand;
        fn arr(a: &mut ArrayOperand, ids: &mut Vec<u32>) -> bool {
            match a {
                ArrayOperand::Dense { name, first_id, .. } => {
                    let Ok(id) = u32::try_from(*first_id) else {
                        return false;
                    };
                    ids.push(id);
                    *first_id = 0;
                    name.clear();
                    true
                }
                ArrayOperand::Named(_) => false,
            }
        }
        let mut take = |s: &mut u32| {
            ids.push(*s);
            *s = 0;
        };
        match insn {
            Insn::LoadSignal(_, s)
            | Insn::LoadSignalSigned(_, s)
            | Insn::BlockingAssign(s, ..)
            | Insn::NbaAssign(s, ..)
            | Insn::NbaAssignBitDyn(s, ..)
            | Insn::BlockingAssignBitDyn(s, ..)
            | Insn::LoadSignalBit(_, s, _)
            | Insn::BranchIfSignalFalse(s, ..) => take(s),
            Insn::NbaAssignRange(b) => take(&mut b.signal_id),
            Insn::NbaAssignRangeDyn(b) => take(&mut b.signal_id),
            Insn::BlockingAssignRangeDyn(b) => take(&mut b.signal_id),
            Insn::BlockingAssignRange(b) => take(&mut b.signal_id),
            Insn::LoadSignalRange(b) => take(&mut b.signal_id),
            Insn::NbaAssignConst(b) => take(&mut b.signal_id),
            Insn::LoadArrayElem(b) => return arr(&mut b.array, ids),
            Insn::BlockingAssignArray(b) => return arr(&mut b.array, ids),
            Insn::NbaAssignArray(b) => return arr(&mut b.array, ids),
            Insn::NbaAssignArrayRead(b) => {
                take(&mut b.dst_sig);
                take(&mut b.idx_sig);
                return arr(&mut b.array, ids);
            }
            _ => {}
        }
        true
    }

    fn emit_insn<'a>(builder: &mut FunctionBuilder, ctx: &mut JitCtx<'a>, insn: &Insn) -> Result<(), ()> {
        // Bind the shared codegen state back to the locals the arm bodies
        // (below) expect: this emitter handles the ALU/CaseLut/BinOpConst
        // arms (the store and load-select groups live in emit_mem and
        // emit_load_select). Every field is Copy, so this is a cheap re-read.
        let sim_ptr = ctx.sim_ptr;
        let regs = ctx.regs;
        let xz = ctx.xz;
        let reg_w = ctx.reg_w;
        let reg_s = ctx.reg_s;
        let inline_storage = ctx.inline_storage;
        let load2_ref = ctx.load2_ref;
        let pointer_type = ctx.pointer_type;
        let tpl = ctx.tpl;
        use Insn::*;
        match insn {
            Nop => {}
            // Fused LoadConst+binop (§ the interpreter's BinOpConst arm):
            // identical semantics to the reg-reg forms with the constant's
            // planes folded in at compile time. The block gate already
            // rejected fill/real constants.
            Insn::BinOpConst(b_bin_op_const) => {let (d, sr, k, kind) = (&b_bin_op_const.dest, &b_bin_op_const.src, &b_bin_op_const.val, &b_bin_op_const.kind);
                use crate::compiler::bytecode::BinOpConstKind as K;
                let (kv0, kx0) = k.raw_bits();
                let (sv, sx) = ld2(builder, pointer_type, regs, xz, *sr);
                match kind {
                    // Any x operand makes the whole result x, as `Value::mul`
                    // / `Value::sub` do (the Add arm's rule).
                    K::Mul | K::Sub => {
                        if kx0 != 0 {
                            let zero = builder.ins().iconst(types::I64, 0);
                            let ones = builder.ins().iconst(types::I64, -1);
                            st2(builder, pointer_type, regs, xz, *d, zero, ones);
                        } else {
                            let kc = builder.ins().iconst(types::I64, kv0 as i64);
                            let res = if matches!(kind, K::Mul) {
                                builder.ins().imul(sv, kc)
                            } else {
                                builder.ins().isub(sv, kc)
                            };
                            let zero = builder.ins().iconst(types::I64, 0);
                            let ones = builder.ins().iconst(types::I64, -1);
                            let unk = builder.ins().icmp(IntCC::NotEqual, sx, zero);
                            let out_v = builder.ins().select(unk, zero, res);
                            let out_x = builder.ins().select(unk, ones, zero);
                            st2(builder, pointer_type, regs, xz, *d, out_v, out_x);
                        }
                    }
                    // Bitwise: a known 0 (And) / known 1 (Or) decides the bit
                    // whatever the other operand is; otherwise any x is x.
                    K::And | K::Or => {
                        let kvc = builder.ins().iconst(types::I64, kv0 as i64);
                        let kxc = builder.ins().iconst(types::I64, kx0 as i64);
                        let nsv = builder.ins().bnot(sv);
                        let nsx = builder.ins().bnot(sx);
                        let nkv = builder.ins().bnot(kvc);
                        let nkx = builder.ins().bnot(kxc);
                        let decided = if matches!(kind, K::And) {
                            let a0 = builder.ins().band(nsv, nsx);
                            let k0 = builder.ins().band(nkv, nkx);
                            builder.ins().bor(a0, k0)
                        } else {
                            let a1 = builder.ins().band(sv, nsx);
                            let k1 = builder.ins().band(kvc, nkx);
                            builder.ins().bor(a1, k1)
                        };
                        let anyx = builder.ins().bor(sx, kxc);
                        let ndecided = builder.ins().bnot(decided);
                        let unk = builder.ins().band(anyx, ndecided);
                        let raw = if matches!(kind, K::And) {
                            builder.ins().band(sv, kvc)
                        } else {
                            builder.ins().bor(sv, kvc)
                        };
                        let nunk = builder.ins().bnot(unk);
                        let rv = builder.ins().band(raw, nunk);
                        st2(builder, pointer_type, regs, xz, *d, rv, unk);
                    }
                    K::Add => {
                        if kx0 != 0 {
                            let zero = builder.ins().iconst(types::I64, 0);
                            let ones = builder.ins().iconst(types::I64, -1);
                            st2(builder, pointer_type, regs, xz, *d, zero, ones);
                        } else {
                            let kc = builder.ins().iconst(types::I64, kv0 as i64);
                            let res = builder.ins().iadd(sv, kc);
                            let zero = builder.ins().iconst(types::I64, 0);
                            let ones = builder.ins().iconst(types::I64, -1);
                            let unk = builder.ins().icmp(IntCC::NotEqual, sx, zero);
                            let out_v = builder.ins().select(unk, zero, res);
                            let out_x = builder.ins().select(unk, ones, zero);
                            st2(builder, pointer_type, regs, xz, *d, out_v, out_x);
                        }
                    }
                    K::Xor => {
                        let kvc = builder.ins().iconst(types::I64, kv0 as i64);
                        let kxc = builder.ins().iconst(types::I64, kx0 as i64);
                        let unk = builder.ins().bor(sx, kxc);
                        let x0 = builder.ins().bxor(sv, kvc);
                        let nunk = builder.ins().bnot(unk);
                        let rv = builder.ins().band(x0, nunk);
                        st2(builder, pointer_type, regs, xz, *d, rv, unk);
                    }
                    K::CaseEq => {
                        let kvc = builder.ins().iconst(types::I64, kv0 as i64);
                        let kxc = builder.ins().iconst(types::I64, kx0 as i64);
                        let both_signed =
                            reg_s.get(*sr as usize).copied().unwrap_or(false) && k.is_signed;
                        let sw = reg_w.get(*sr as usize).copied().unwrap_or(0);
                        let ext = case_eq_planes(
                            builder,
                            (sv, sx),
                            (kvc, kxc),
                            (sw, k.width),
                            both_signed,
                        );
                        let zero = builder.ins().iconst(types::I64, 0);
                        st2(builder, pointer_type, regs, xz, *d, ext, zero);
                    }
                    K::Eq => {
                        // Mirror emit_cmp's Equal path with the rhs constant.
                        let both_signed =
                            reg_s.get(*sr as usize).copied().unwrap_or(false) && k.is_signed;
                        let lw = reg_w.get(*sr as usize).copied().unwrap_or(0);
                        let (mut lv, mut lx) = (sv, sx);
                        let (mut kv, mut kx) = (kv0, kx0);
                        if both_signed {
                            if lw > 0 && lw < 64 {
                                let sh = builder.ins().iconst(types::I64, (64 - lw) as i64);
                                let vs = builder.ins().ishl(lv, sh);
                                lv = builder.ins().sshr(vs, sh);
                                let xs = builder.ins().ishl(lx, sh);
                                lx = builder.ins().sshr(xs, sh);
                            }
                            let kw = k.width;
                            if kw > 0 && kw < 64 {
                                kv = (((kv << (64 - kw)) as i64) >> (64 - kw)) as u64;
                                kx = (((kx << (64 - kw)) as i64) >> (64 - kw)) as u64;
                            }
                        }
                        let kvc = builder.ins().iconst(types::I64, kv as i64);
                        let kxc = builder.ins().iconst(types::I64, kx as i64);
                        let cmp = builder.ins().icmp(IntCC::Equal, lv, kvc);
                        let ext = builder.ins().uextend(types::I64, cmp);
                        let anyx = builder.ins().bor(lx, kxc);
                        let zero = builder.ins().iconst(types::I64, 0);
                        let one = builder.ins().iconst(types::I64, 1);
                        let unknown = builder.ins().icmp(IntCC::NotEqual, anyx, zero);
                        let out_v = builder.ins().select(unknown, zero, ext);
                        let out_x = builder.ins().select(unknown, one, zero);
                        let known = builder.ins().bnot(anyx);
                        let diffv = builder.ins().bxor(lv, kvc);
                        let diff_known = builder.ins().band(diffv, known);
                        let decided = builder.ins().icmp(IntCC::NotEqual, diff_known, zero);
                        let out_v = builder.ins().select(decided, zero, out_v);
                        let out_x = builder.ins().select(decided, zero, out_x);
                        st2(builder, pointer_type, regs, xz, *d, out_v, out_x);
                    }
                }
            }
            // §11.4.12.1 replication: n copies, high copy first — same
            // unrolled shift/or shape as Concat.
            Replicate(d, sr, cnt) => {
                let pw = reg_w.get(*sr as usize).copied().unwrap_or(0);
                if pw == 0 || (pw as u64) * (*cnt as u64) > 64 {
                    return Err(());
                }
                if *cnt == 0 {
                    let zero = builder.ins().iconst(types::I64, 0);
                    st2(builder, pointer_type, regs, xz, *d, zero, zero);
                } else {
                    let (pv, px) = ld2(builder, pointer_type, regs, xz, *sr);
                    let m = builder.ins().iconst(types::I64, (mask_of(pw)) as i64);
                    let pv = builder.ins().band(pv, m);
                    let px = builder.ins().band(px, m);
                    let mut av = pv;
                    let mut ax = px;
                    for _ in 1..*cnt {
                        let sh = builder.ins().iconst(types::I64, pw as i64);
                        let avs = builder.ins().ishl(av, sh);
                        av = builder.ins().bor(avs, pv);
                        let axs = builder.ins().ishl(ax, sh);
                        ax = builder.ins().bor(axs, px);
                    }
                    st2(builder, pointer_type, regs, xz, *d, av, ax);
                }
            }
            // §11.4.9 reduction AND: 1 iff every bit is a known 1, 0 if any
            // bit is a known 0, else x. Needs the operand's width for the
            // all-ones compare — available from the reg-width table now.
            ReduceAnd(d, sr) => {
                let sw = reg_w.get(*sr as usize).copied().unwrap_or(0);
                if sw == 0 {
                    return Err(());
                }
                let m = mask_of(sw);
                let (v, x) = ld2(builder, pointer_type, regs, xz, *sr);
                let nx = builder.ins().bnot(x);
                let known1 = builder.ins().band(v, nx);
                let mc = builder.ins().iconst(types::I64, m as i64);
                let all1 = builder.ins().icmp(IntCC::Equal, known1, mc);
                let nv = builder.ins().bnot(v);
                let known0m = builder.ins().band(nv, nx);
                let known0m = builder.ins().band(known0m, mc);
                let zero = builder.ins().iconst(types::I64, 0);
                let any0 = builder.ins().icmp(IntCC::NotEqual, known0m, zero);
                let one = builder.ins().iconst(types::I64, 1);
                let t = builder.ins().uextend(types::I64, all1);
                let known = builder.ins().bor(all1, any0);
                let out_x = builder.ins().select(known, zero, one);
                st2(builder, pointer_type, regs, xz, *d, t, out_x);
            }
            // Value-table lookup (fused constant case): x/z or out-of-range
            // selector picks the default. The tables are leaked host-side
            // and addressed as absolute constants, like the xz prelude.
            Insn::CaseLut(b_case_lut) => {let (d, src, lut) = (&b_case_lut.dest, &b_case_lut.base, b_case_lut);
                let n_e = lut.table.len();
                let mut vt: Vec<u64> = Vec::with_capacity(n_e + 1);
                let mut xt: Vec<u64> = Vec::with_capacity(n_e + 1);
                // §10.7: a store extends the entry it picks by that entry's
                // own sign and width; a register holds one sign and width.
                let d0 = &lut.default;
                let mixed = lut
                    .table
                    .iter()
                    .any(|e| e.is_signed != d0.is_signed || (d0.is_signed && e.width != d0.width));
                for e in lut.table.iter().chain(std::iter::once(&lut.default)) {
                    if mixed || e.is_fill || e.is_real || e.width > 64 {
                        return Err(());
                    }
                    let (ev, ex) = e.raw_bits();
                    vt.push(ev);
                    xt.push(ex);
                }
                let vt: &'static [u64] = Box::leak(vt.into_boxed_slice());
                let xt: &'static [u64] = Box::leak(xt.into_boxed_slice());
                let (sv, sx) = ld2(builder, pointer_type, regs, xz, *src);
                let len = builder.ins().iconst(types::I64, n_e as i64);
                let zero = builder.ins().iconst(types::I64, 0);
                let defi = builder.ins().iconst(types::I64, n_e as i64);
                let sx_nz = builder.ins().icmp(IntCC::NotEqual, sx, zero);
                let oob = builder
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThanOrEqual, sv, len);
                let bad = builder.ins().bor(sx_nz, oob);
                let idx = builder.ins().select(bad, defi, sv);
                let eight = builder.ins().iconst(types::I64, 8);
                let off = builder.ins().imul(idx, eight);
                let vb = builder.ins().iconst(pointer_type, vt.as_ptr() as i64);
                let xb = builder.ins().iconst(pointer_type, xt.as_ptr() as i64);
                let va = builder.ins().iadd(vb, off);
                let xa = builder.ins().iadd(xb, off);
                let out_v = builder.ins().load(types::I64, MemFlags::trusted(), va, 0);
                let out_x = builder.ins().load(types::I64, MemFlags::trusted(), xa, 0);
                st2(builder, pointer_type, regs, xz, *d, out_v, out_x);
            }
            // Signedness lives in the compile-time reg_s table
            // (update_reg_meta); the planes are unchanged.
            ClearSigned(_) => {}
            // §11.4.12: left part lands in the high bits. Widths are the
            // compile-time reg widths; any unknown part width (or a total
            // over 64) aborts this block's compilation — the interpreter
            // keeps it.
            Concat(d, parts) => {
                let mut total: u32 = 0;
                for p in parts.iter() {
                    let w = reg_w.get(*p as usize).copied().unwrap_or(0);
                    if w == 0 {
                        return Err(());
                    }
                    total += w;
                }
                if total > 64 {
                    return Err(());
                }
                let mut acc_v = builder.ins().iconst(types::I64, 0);
                let mut acc_x = builder.ins().iconst(types::I64, 0);
                for p in parts.iter() {
                    let w = reg_w[*p as usize];
                    let (pv, px) = ld2(builder, pointer_type, regs, xz, *p);
                    let (pv, px) = if w < 64 {
                        let mask = builder.ins().iconst(types::I64, ((1u64 << w) - 1) as i64);
                        (builder.ins().band(pv, mask), builder.ins().band(px, mask))
                    } else {
                        (pv, px)
                    };
                    let sh = builder.ins().iconst(types::I64, w as i64);
                    acc_v = builder.ins().ishl(acc_v, sh);
                    acc_v = builder.ins().bor(acc_v, pv);
                    acc_x = builder.ins().ishl(acc_x, sh);
                    acc_x = builder.ins().bor(acc_x, px);
                }
                st2(builder, pointer_type, regs, xz, *d, acc_v, acc_x);
            }
            LoadConst(dest, v) => {
                // `to_u64()` drops X/Z; take the raw planes so an `'x` literal
                // stays unknown instead of silently becoming 0.
                let (vb, xb) = v.raw_bits();
                let c = builder.ins().iconst(types::I64, vb as i64);
                let cx = builder.ins().iconst(types::I64, xb as i64);
                st2(builder, pointer_type, regs, xz, *dest, c, cx);
            }
            LoadSignal(dest, sig_id) => {
                // SoA raw loads when the plane mirror covers the id (the
                // default); one fused bridge call otherwise.
                match raw_sig_loads(builder, tpl, pointer_type, inline_storage, *sig_id) {
                    Some((v, x)) => st2(builder, pointer_type, regs, xz, *dest, v, x),
                    None => {
                        let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                        let (v, x) = load2_out(builder, pointer_type, load2_ref, sim_ptr, id);
                        st2(builder, pointer_type, regs, xz, *dest, v, x);
                    }
                }
            }, LoadSignalSigned(dest, sig_id) => {
                // SoA raw loads when the plane mirror covers the id (the
                // default); one fused bridge call otherwise.
                match raw_sig_loads(builder, tpl, pointer_type, inline_storage, *sig_id) {
                    Some((v, x)) => st2(builder, pointer_type, regs, xz, *dest, v, x),
                    None => {
                        let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                        let (v, x) = load2_out(builder, pointer_type, load2_ref, sim_ptr, id);
                        st2(builder, pointer_type, regs, xz, *dest, v, x);
                    }
                }
            }
            Move(d, s) => {
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                st2(builder, pointer_type, regs, xz, *d, v, x);
            }
            Add(d, l, r) => {
                emit_binop_arith(builder, pointer_type, regs, xz, *d, *l, *r, |b, x, y| {
                    b.ins().iadd(x, y)
                })
            }
            Sub(d, l, r) => {
                emit_binop_arith(builder, pointer_type, regs, xz, *d, *l, *r, |b, x, y| {
                    b.ins().isub(x, y)
                })
            }
            Mul(d, l, r) => {
                emit_binop_arith(builder, pointer_type, regs, xz, *d, *l, *r, |b, x, y| {
                    b.ins().imul(x, y)
                })
            }
            // §11.4.8: bitwise operators propagate X PER BIT — `1'b0 & 1'bx`
            // is 0, not x — so these cannot use the whole-result-X rule the
            // arithmetic ops use. Known-1 / known-0 planes make each table a
            // handful of word ops.
            BitAnd(d, l, r) => {
                let (av, ax) = ld2(builder, pointer_type, regs, xz, *l);
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *r);
                let na = builder.ins().bnot(ax);
                let nb = builder.ins().bnot(bx);
                let a1 = builder.ins().band(av, na);
                let b1 = builder.ins().band(bv, nb);
                let nav = builder.ins().bnot(av);
                let nbv = builder.ins().bnot(bv);
                let a0 = builder.ins().band(nav, na);
                let b0 = builder.ins().band(nbv, nb);
                let one = builder.ins().band(a1, b1);
                let zero = builder.ins().bor(a0, b0);
                let n_one = builder.ins().bnot(one);
                let n_zero = builder.ins().bnot(zero);
                let rx = builder.ins().band(n_one, n_zero);
                st2(builder, pointer_type, regs, xz, *d, one, rx);
            }
            BitOr(d, l, r) => {
                let (av, ax) = ld2(builder, pointer_type, regs, xz, *l);
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *r);
                let na = builder.ins().bnot(ax);
                let nb = builder.ins().bnot(bx);
                let a1 = builder.ins().band(av, na);
                let b1 = builder.ins().band(bv, nb);
                let nav = builder.ins().bnot(av);
                let nbv = builder.ins().bnot(bv);
                let a0 = builder.ins().band(nav, na);
                let b0 = builder.ins().band(nbv, nb);
                let one = builder.ins().bor(a1, b1);
                let zero = builder.ins().band(a0, b0);
                let n_one = builder.ins().bnot(one);
                let n_zero = builder.ins().bnot(zero);
                let rx = builder.ins().band(n_one, n_zero);
                st2(builder, pointer_type, regs, xz, *d, one, rx);
            }
            BitXor(d, l, r) => {
                let (av, ax) = ld2(builder, pointer_type, regs, xz, *l);
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *r);
                let unk = builder.ins().bor(ax, bx);
                let x0 = builder.ins().bxor(av, bv);
                let nunk = builder.ins().bnot(unk);
                let rv = builder.ins().band(x0, nunk);
                st2(builder, pointer_type, regs, xz, *d, rv, unk);
            }
            BitNot(d, s) => {
                // ~: known bits invert, X/Z stay unknown.
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                let nv = builder.ins().bnot(v);
                let nx = builder.ins().bnot(x);
                let rv = builder.ins().band(nv, nx);
                st2(builder, pointer_type, regs, xz, *d, rv, x);
            }
            Eq(d, l, r) => emit_cmp(
                builder,
                pointer_type,
                regs,
                xz,
                reg_w,
                reg_s,
                *d,
                *l,
                *r,
                IntCC::Equal,
            ),
            Neq(d, l, r) => emit_cmp(
                builder,
                pointer_type,
                regs,
                xz,
                reg_w,
                reg_s,
                *d,
                *l,
                *r,
                IntCC::NotEqual,
            ),
            Lt(d, l, r) => emit_cmp(
                builder,
                pointer_type,
                regs,
                xz,
                reg_w,
                reg_s,
                *d,
                *l,
                *r,
                IntCC::UnsignedLessThan,
            ),
            Leq(d, l, r) => emit_cmp(
                builder,
                pointer_type,
                regs,
                xz,
                reg_w,
                reg_s,
                *d,
                *l,
                *r,
                IntCC::UnsignedLessThanOrEqual,
            ),
            Gt(d, l, r) => emit_cmp(
                builder,
                pointer_type,
                regs,
                xz,
                reg_w,
                reg_s,
                *d,
                *l,
                *r,
                IntCC::UnsignedGreaterThan,
            ),
            Geq(d, l, r) => emit_cmp(
                builder,
                pointer_type,
                regs,
                xz,
                reg_w,
                reg_s,
                *d,
                *l,
                *r,
                IntCC::UnsignedGreaterThanOrEqual,
            ),
            Shl(d, l, r) => emit_shift(builder, pointer_type, regs, xz, *d, *l, *r, ShiftKind::Left),
            Shr(d, l, r) => {
                emit_shift(builder, pointer_type, regs, xz, *d, *l, *r, ShiftKind::Logical)
            }
            AShr(d, l, r) => {
                // §11.4.10: `>>>` shifts in copies of the SIGN BIT of a
                // signed operand — which lives at the operand's declared
                // width, not at bit 63. Sign-extend to 64 first so sshr fills
                // correctly; the post-op width mask trims the result back.
                // An unsigned operand shifts logically, whatever its top bit.
                let lw = reg_w.get(*l as usize).copied().unwrap_or(0);
                let signed = reg_s.get(*l as usize).copied().unwrap_or(false);
                if signed && lw > 0 && lw < 64 {
                    let (lv, lx) = ld2(builder, pointer_type, regs, xz, *l);
                    let (ve, xe) = sext_planes(builder, lv, lx, lw);
                    st2(builder, pointer_type, regs, xz, *l, ve, xe);
                }
                let kind = if signed { ShiftKind::Arithmetic } else { ShiftKind::Logical };
                emit_shift(builder, pointer_type, regs, xz, *d, *l, *r, kind)
            }
            BitXnor(d, l, r) => {
                let (av, ax) = ld2(builder, pointer_type, regs, xz, *l);
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *r);
                let unk = builder.ins().bor(ax, bx);
                let x0 = builder.ins().bxor(av, bv);
                let inv = builder.ins().bnot(x0);
                let nunk = builder.ins().bnot(unk);
                let rv = builder.ins().band(inv, nunk);
                st2(builder, pointer_type, regs, xz, *d, rv, unk);
            }
            LogAnd(d, l, r) => {
                // §11.4.7: `0 && x` is 0, not x — an operand that is DEFINITELY
                // false decides the result even when the other is unknown.
                let (lv, lx) = ld2(builder, pointer_type, regs, xz, *l);
                let (rv, rx) = ld2(builder, pointer_type, regs, xz, *r);
                let zero = builder.ins().iconst(types::I64, 0);
                let one = builder.ins().iconst(types::I64, 1);
                let (lt, lf) = truthiness(builder, lv, lx);
                let (rt, rf) = truthiness(builder, rv, rx);
                let is_true = builder.ins().band(lt, rt);
                let is_false = builder.ins().bor(lf, rf);
                let tv = builder.ins().uextend(types::I64, is_true);
                let known = builder.ins().bor(is_true, is_false);
                let out_x = builder.ins().select(known, zero, one);
                st2(builder, pointer_type, regs, xz, *d, tv, out_x);
            }
            LogOr(d, l, r) => {
                // §11.4.7: `1 || x` is 1.
                let (lv, lx) = ld2(builder, pointer_type, regs, xz, *l);
                let (rv, rx) = ld2(builder, pointer_type, regs, xz, *r);
                let zero = builder.ins().iconst(types::I64, 0);
                let one = builder.ins().iconst(types::I64, 1);
                let (lt, lf) = truthiness(builder, lv, lx);
                let (rt, rf) = truthiness(builder, rv, rx);
                let is_true = builder.ins().bor(lt, rt);
                let is_false = builder.ins().band(lf, rf);
                let tv = builder.ins().uextend(types::I64, is_true);
                let known = builder.ins().bor(is_true, is_false);
                let out_x = builder.ins().select(known, zero, one);
                st2(builder, pointer_type, regs, xz, *d, tv, out_x);
            }
            LogNot(d, s) => {
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                let zero = builder.ins().iconst(types::I64, 0);
                let one = builder.ins().iconst(types::I64, 1);
                let (t, f) = truthiness(builder, v, x);
                let ext = builder.ins().uextend(types::I64, f);
                let known = builder.ins().bor(t, f);
                let out_x = builder.ins().select(known, zero, one);
                st2(builder, pointer_type, regs, xz, *d, ext, out_x);
            }
            Negate(d, s) => {
                // §11.4.3: unary minus of an unknown operand is unknown.
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                let neg = builder.ins().ineg(v);
                let zero = builder.ins().iconst(types::I64, 0);
                let ones = builder.ins().iconst(types::I64, -1);
                let unk = builder.ins().icmp(IntCC::NotEqual, x, zero);
                let out_v = builder.ins().select(unk, zero, neg);
                let out_x = builder.ins().select(unk, ones, zero);
                st2(builder, pointer_type, regs, xz, *d, out_v, out_x);
            }
            // ReduceAnd intentionally NOT JIT'd: requires width info to
            // compare val against the width-specific all-ones mask, and
            // the Insn doesn't carry width directly. Stays in is_supported
            // = false and routes through the interpreter.
            //
            ReduceOr(d, s) => {
                // §11.4.9: a known 1 anywhere decides the result even with
                // unknown bits present; otherwise any unknown bit makes it x.
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                let zero = builder.ins().iconst(types::I64, 0);
                let one = builder.ins().iconst(types::I64, 1);
                let (t, f) = truthiness(builder, v, x);
                let ext = builder.ins().uextend(types::I64, t);
                let known = builder.ins().bor(t, f);
                let out_x = builder.ins().select(known, zero, one);
                st2(builder, pointer_type, regs, xz, *d, ext, out_x);
            }
            ReduceXor(d, s) => {
                // §11.4.9: parity is unknown if ANY bit is unknown.
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                let pc = builder.ins().popcnt(v);
                let one = builder.ins().iconst(types::I64, 1);
                let parity = builder.ins().band(pc, one);
                let zero = builder.ins().iconst(types::I64, 0);
                let unk = builder.ins().icmp(IntCC::NotEqual, x, zero);
                let out_v = builder.ins().select(unk, zero, parity);
                let out_x = builder.ins().select(unk, one, zero);
                st2(builder, pointer_type, regs, xz, *d, out_v, out_x);
            }
            // NOTE: an earlier 2-state Select arm lived here and was
            // intentionally left out of is_supported (it mismatched the
            // interpreter's 4-state semantics on picorv32 — TRAP at 87,467
            // cycles instead of 520,326). When Select was added back to
            // is_supported for the 4-state codegen, THIS dead arm silently
            // reactivated and shadowed the 4-state arm below it in the same
            // match — Select ran 2-state, never wrote the xz slot, and the
            // following store read an uninitialized stack slot as the X/Z
            // plane. The 4-state arm below (truthiness + §11.4.11 merge) is
            // the only Select emission now; per-register width tracking
            // (`update_reg_width`) addresses the old arm's width concern.
            CaseEq(d, l, r) => {
                // SV `===` compares X/Z LITERALLY (§11.4.6): both planes must
                // match, and the result is always a known 0/1. The old
                // val-plane-only compare was correct solely because the X/Z
                // pre-check kept unknowns out; with 4-state registers it
                // would have called `4'bxxxx === 4'b0000` equal.
                let (lv, lx) = ld2(builder, pointer_type, regs, xz, *l);
                let (rv, rx) = ld2(builder, pointer_type, regs, xz, *r);
                let both_signed = reg_s.get(*l as usize).copied().unwrap_or(false)
                    && reg_s.get(*r as usize).copied().unwrap_or(false);
                let widths = (
                    reg_w.get(*l as usize).copied().unwrap_or(0),
                    reg_w.get(*r as usize).copied().unwrap_or(0),
                );
                let ext = case_eq_planes(builder, (lv, lx), (rv, rx), widths, both_signed);
                let zero = builder.ins().iconst(types::I64, 0);
                st2(builder, pointer_type, regs, xz, *d, ext, zero);
            }
            SetSigned(_) => {
                // No-op in 2-state JIT: signedness is a per-Value flag the
                // bytecode propagates, but the JIT operates on raw u64
                // val_bits. The interpreter / bridge re-applies signedness
                // when materialising results into signal_table.
            }
            // `real_to_int_reg` leaves an integral register as it is; a real
            // one takes the real-typed lowering.
            RealToInt(_) => {}
            DropXz(reg) => {
                let (v, x) = ld2(builder, pointer_type, regs, xz, *reg);
                let not_x = builder.ins().bnot(x);
                let nv = builder.ins().band(v, not_x);
                let zero = builder.ins().iconst(types::I64, 0);
                st2(builder, pointer_type, regs, xz, *reg, nv, zero);
            }
            // Store and NBA assign arms, kept together as the memory
            // group (see emit_mem).
            BlockingAssign(..)
            | BlockingAssignBitDyn(..)
            | NbaAssign(..)
            | NbaAssignBitDyn(..)
            | Insn::BlockingAssignRangeDyn(..)
            | Insn::BlockingAssignRange(..)
            | Insn::NbaAssignConst(..)
            | Insn::NbaAssignArray(..)
            | Insn::NbaAssignArrayRead(..)
            | Insn::NbaAssignRange(..)
            | Insn::NbaAssignRangeDyn(..) => emit_mem(builder, ctx, insn)?,
            // Fused load+select forms: two bridge calls then shift/mask on
            // both planes. The block-level width filter guarantees the source
            // signal fits u64, so the extraction is pure register math.
            // Load and bit/range-select arms, forwarded to the
            // load-select group emitter.
            LoadSignalBit(..)
            | Insn::LoadSignalRange(..)
            | Insn::Select(..)
            | MoveResize(..)
            | Resize(..)
            | BitSelect(..)
            | BitSelectConst(..)
            | Insn::RangeSelect(..)
            | Insn::RangeSelectConst(..)
            | Insn::LoadArrayElem(..)
            | Insn::BlockingAssignArray(..) => emit_load_select(builder, ctx, insn)?,
            _ => return Err(()),
        }
        Ok(())
    }

    /// The store / non-blocking-assign arms, split out of `emit_insn`
    /// so the per-instruction emitter stays a flat map onto per-purpose
    /// group emitters.
    fn emit_mem<'a>(
        builder: &mut FunctionBuilder,
        ctx: &mut JitCtx<'a>,
        insn: &Insn,
    ) -> Result<(), ()> {
        // Same field pulls as emit_insn; every field is Copy so these are
        // cheap re-reads, not re-borrows.
        let sim_ptr = ctx.sim_ptr;
        let regs = ctx.regs;
        let xz = ctx.xz;
        let reg_w = ctx.reg_w;
        let reg_s = ctx.reg_s;
        let sig_w = ctx.sig_w;
        let inline_storage = ctx.inline_storage;
        let store_4s_ref = ctx.store_4s_ref;
        let nba_4s_ref = ctx.nba_4s_ref;
        let nba_range_ref = ctx.nba_range_ref;
        let nba_bit_ref = ctx.nba_bit_ref;
        let blk_range_ref = ctx.blk_range_ref;
        let load_ref = ctx.load_ref;
        let load_xz_ref = ctx.load_xz_ref;
        let pointer_type = ctx.pointer_type;
        let tpl = ctx.tpl;
        use Insn::*;
        match insn {
            BlockingAssign(sig_id, val_reg, width) => {
                let (v, x) = store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let w = builder.ins().iconst(types::I32, *width as i64);
                builder.ins().call(store_4s_ref, &[sim_ptr, id, v, x, w]);
            }
            Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => {let (sig_id, hi_reg, lo_reg, val_reg) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg);
                let (v, x) = store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let (hi, hx) = ld2(builder, pointer_type, regs, xz, *hi_reg);
                let (lo, lx) = ld2(builder, pointer_type, regs, xz, *lo_reg);
                // §11.5.1: the range bridge takes unsigned 32-bit bounds.
                // Signed or wider bounds need the VM's clipping semantics.
                if [*hi_reg, *lo_reg].into_iter().any(|reg| {
                    let reg = reg as usize;
                    reg_s[reg] || !(1..=32).contains(&reg_w[reg])
                }) {
                    return Err(());
                }
                // §11.5.1: a bound with an x/z bit modifies nothing.
                let bxz = builder.ins().bor(hx, lx);
                let zero_i = builder.ins().iconst(types::I64, 0);
                let bclean = builder.ins().icmp(IntCC::Equal, bxz, zero_i);
                let store_b = builder.create_block();
                let join_b = builder.create_block();
                builder.ins().brif(bclean, store_b, &[], join_b, &[]);
                builder.switch_to_block(store_b);
                builder
                    .ins()
                    .call(blk_range_ref, &[sim_ptr, id, hi, lo, v, x]);
                builder.ins().jump(join_b, &[]);
                builder.switch_to_block(join_b);
            }
            // Constant-bounds forms of the same stores: materialize the
            // bounds and share the dynamic bridges.
            Insn::BlockingAssignRange(b_blocking_assign_range) => {let (sig_id, hi, lo, val_reg) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg);
                let (v, x) = store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let hi_v = builder.ins().iconst(types::I64, *hi as i64);
                let lo_v = builder.ins().iconst(types::I64, *lo as i64);
                builder
                    .ins()
                    .call(blk_range_ref, &[sim_ptr, id, hi_v, lo_v, v, x]);
            }
            BlockingAssignBitDyn(sig_id, idx_reg, val_reg) => {
                let (v, x) = ld2(builder, pointer_type, regs, xz, *val_reg);
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let idx = dyn_bit_index_or_oob(builder, pointer_type, regs, xz, *idx_reg);
                // A 1-bit write at [idx:idx] — same semantics, same bridge.
                builder
                    .ins()
                    .call(blk_range_ref, &[sim_ptr, id, idx, idx, v, x]);
            }
            NbaAssign(sig_id, val_reg, width) => {
                let (nv, nx) =
                    store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let nid = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let nw = builder.ins().iconst(types::I32, *width as i64);
                builder.ins().call(nba_4s_ref, &[sim_ptr, nid, nv, nx, nw]);
            }
            // Fused LoadConst + NbaAssign: both planes are compile-time
            // constants. The gate rejected fill/real constants.
            Insn::NbaAssignConst(b_nba_assign_const) => {let (sig_id, k, width) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width);
                let (kv, kx) = nba_const_planes(k);
                let vc = builder.ins().iconst(types::I64, kv as i64);
                let xc = builder.ins().iconst(types::I64, kx as i64);
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let wc = builder.ins().iconst(types::I32, *width as i64);
                builder.ins().call(nba_4s_ref, &[sim_ptr, id, vc, xc, wc]);
            }
            // Dense-array non-blocking element store (`mem[addr] <= data`):
            // same index rules as the blocking form, scheduled via the NBA
            // bridge. Out-of-range (or unresolvable) indices store nowhere.
            Insn::NbaAssignArray(b_nba_assign_array) => {let (arr, idx_reg, val_reg, width) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width);
                let crate::compiler::bytecode::ArrayOperand::Dense {
                    first_id, lo, hi, ..
                } = arr.as_ref()
                else {
                    return Err(());
                };
                let (iv, ix) = ld2(builder, pointer_type, regs, xz, *idx_reg);
                let (vv, vx) =
                    store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let nix = builder.ins().bnot(ix);
                let eff = builder.ins().band(iv, nix);
                let lo_c = builder.ins().iconst(types::I64, *lo);
                let hi_c = builder.ins().iconst(types::I64, *hi);
                let ge = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, eff, lo_c);
                let le = builder.ins().icmp(IntCC::SignedLessThanOrEqual, eff, hi_c);
                let inb0 = builder.ins().band(ge, le);
                // An index with an x/z bit modifies nothing (§7.4.6).
                let zero_i = builder.ins().iconst(types::I64, 0);
                let iclean = builder.ins().icmp(IntCC::Equal, ix, zero_i);
                let inb = builder.ins().band(inb0, iclean);
                let store_b = builder.create_block();
                let join_b = builder.create_block();
                builder.ins().brif(inb, store_b, &[], join_b, &[]);
                builder.switch_to_block(store_b);
                let off = builder.ins().isub(eff, lo_c);
                let first_c = tpl.id(&mut *builder, types::I64, *first_id as u64);
                let eid = builder.ins().iadd(first_c, off);
                let wc = builder.ins().iconst(types::I32, *width as i64);
                builder
                    .ins()
                    .call(nba_4s_ref, &[sim_ptr, eid, vv, vx, wc]);
                builder.ins().jump(join_b, &[]);
                builder.switch_to_block(join_b);
            }
            // Fused `rdata <= mem[addr]` (LoadSignal + LoadArrayElem +
            // NbaAssign): index comes straight from a signal, the element
            // value goes straight to the NBA queue. Out-of-range and x/z
            // indices schedule an all-x element, like the interpreter.
            Insn::NbaAssignArrayRead(b_nba_assign_array_read) => {let (dst_sig, arr, idx_sig, width) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width);
                let crate::compiler::bytecode::ArrayOperand::Dense {
                    first_id,
                    lo,
                    hi,
                    elem_w,
                    elem_signed,
                    elem_two_state,
                    elem_null_handle,
                    ..
                } = arr.as_ref()
                else {
                    return Err(());
                };
                // §10.7: a signed element narrower than the target extends
                // by its sign, as `store_planes` extends a register.
                let ew = sig_w.get(*first_id).copied().unwrap_or(*elem_w);
                let esigned = *elem_signed;
                let (iv, ix) = match raw_sig_loads(builder, tpl, pointer_type, inline_storage, *idx_sig)
                {
                    Some(p) => p,
                    None => {
                        let idc = tpl.id(&mut *builder, types::I64, *idx_sig as u64);
                        let call = builder.ins().call(load_ref, &[sim_ptr, idc]);
                        let iv = builder.inst_results(call)[0];
                        let xcall = builder.ins().call(load_xz_ref, &[sim_ptr, idc]);
                        (iv, builder.inst_results(xcall)[0])
                    }
                };
                let nix = builder.ins().bnot(ix);
                let eff = builder.ins().band(iv, nix);
                let lo_c = builder.ins().iconst(types::I64, *lo);
                let hi_c = builder.ins().iconst(types::I64, *hi);
                let ge = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, eff, lo_c);
                let le = builder.ins().icmp(IntCC::SignedLessThanOrEqual, eff, hi_c);
                let inb0 = builder.ins().band(ge, le);
                // An index with an x/z bit reads x (§7.4.6).
                let zero_i = builder.ins().iconst(types::I64, 0);
                let iclean = builder.ins().icmp(IntCC::Equal, ix, zero_i);
                let inb = builder.ins().band(inb0, iclean);
                let off = builder.ins().isub(eff, lo_c);
                let first_c = tpl.id(&mut *builder, types::I64, *first_id as u64);
                let eid = builder.ins().iadd(first_c, off);
                let eid_safe = builder.ins().select(inb, eid, first_c);
                let (ev, ex) = match inline_storage {
                    Some((base_ptr, len)) if (*first_id as u64) < len as u64 => {
                        raw_sig_loads_dyn(builder, pointer_type, base_ptr, eid_safe)
                    }
                    _ => {
                        let vcall = builder.ins().call(load_ref, &[sim_ptr, eid_safe]);
                        let ev = builder.inst_results(vcall)[0];
                        let excall = builder.ins().call(load_xz_ref, &[sim_ptr, eid_safe]);
                        (ev, builder.inst_results(excall)[0])
                    }
                };
                let (ev, ex) = if esigned {
                    if ew == 0 {
                        return Err(());
                    }
                    sext_planes(builder, ev, ex, ew)
                } else {
                    (ev, ex)
                };
                let zero = builder.ins().iconst(types::I64, 0);
                let minus1 = builder.ins().iconst(types::I64, -1);
                let inb_mask = builder.ins().select(inb, minus1, zero);
                let v = builder.ins().band(ev, inb_mask);
                // Miss: 0 for 2-state element type or null handle (§7.4.5, §7.4.6), all-x for 4-state.
                let xall_bits = if *elem_two_state || *elem_null_handle {
                    0
                } else {
                    width_mask_i64(*width)
                };
                let xall = builder.ins().iconst(types::I64, xall_bits);
                let x = builder.ins().select(inb, ex, xall);
                let dc = tpl.id(&mut *builder, types::I64, *dst_sig as u64);
                let wc = builder.ins().iconst(types::I32, *width as i64);
                builder.ins().call(nba_4s_ref, &[sim_ptr, dc, v, x, wc]);
            }
            Insn::NbaAssignRange(b_nba_assign_range) => {let (sig_id, hi, lo, val_reg) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg);
                let (v, x) = store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let hi_v = builder.ins().iconst(types::I64, *hi as i64);
                let lo_v = builder.ins().iconst(types::I64, *lo as i64);
                builder
                    .ins()
                    .call(nba_range_ref, &[sim_ptr, id, hi_v, lo_v, v, x]);
            }
            Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => {let (sig_id, hi_reg, lo_reg, val_reg) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg);
                let (v, x) = store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let (hi, hx) = ld2(builder, pointer_type, regs, xz, *hi_reg);
                let (lo, lx) = ld2(builder, pointer_type, regs, xz, *lo_reg);
                // §11.5.1: the range bridge takes unsigned 32-bit bounds.
                // Signed or wider bounds need the VM's clipping semantics.
                if [*hi_reg, *lo_reg].into_iter().any(|reg| {
                    let reg = reg as usize;
                    reg_s[reg] || !(1..=32).contains(&reg_w[reg])
                }) {
                    return Err(());
                }
                // §11.5.1: a bound with an x/z bit modifies nothing.
                let bxz = builder.ins().bor(hx, lx);
                let zero_i = builder.ins().iconst(types::I64, 0);
                let bclean = builder.ins().icmp(IntCC::Equal, bxz, zero_i);
                let store_b = builder.create_block();
                let join_b = builder.create_block();
                builder.ins().brif(bclean, store_b, &[], join_b, &[]);
                builder.switch_to_block(store_b);
                builder
                    .ins()
                    .call(nba_range_ref, &[sim_ptr, id, hi, lo, v, x]);
                builder.ins().jump(join_b, &[]);
                builder.switch_to_block(join_b);
            }
            NbaAssignBitDyn(sig_id, idx_reg, val_reg) => {
                let (v, x) = ld2(builder, pointer_type, regs, xz, *val_reg);
                let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                let idx = dyn_bit_index_or_oob(builder, pointer_type, regs, xz, *idx_reg);
                builder.ins().call(nba_bit_ref, &[sim_ptr, id, idx, v, x]);
            }
            _ => return Err(()),
        }
        Ok(())
    }

    /// The load, bit/range-select and array-read arms, split out of
    /// `emit_insn` so the per-instruction emitter stays a flat map onto
    /// per-purpose group emitters (the bit select forms also handle the
    /// `Resize`/`MoveResize` width rules they share).
    fn emit_load_select<'a>(
        builder: &mut FunctionBuilder,
        ctx: &mut JitCtx<'a>,
        insn: &Insn,
    ) -> Result<(), ()> {
        // Same field pulls as emit_insn; every field is Copy so these are
        // cheap re-reads, not re-borrows.
        let sim_ptr = ctx.sim_ptr;
        let regs = ctx.regs;
        let xz = ctx.xz;
        let reg_w = ctx.reg_w;
        let reg_s = ctx.reg_s;
        let sig_w = ctx.sig_w;
        let inline_storage = ctx.inline_storage;
        let load_ref = ctx.load_ref;
        let load_xz_ref = ctx.load_xz_ref;
        let load_slice_ref = ctx.load_slice_ref;
        let load_slice_xz_ref = ctx.load_slice_xz_ref;
        let store_4s_ref = ctx.store_4s_ref;
        let pointer_type = ctx.pointer_type;
        let tpl = ctx.tpl;
        use Insn::*;
        match insn {
            LoadSignalBit(dest, sig_id, bit) => {
                // §11.5.1: a bit index beyond the signal's width reads x —
                // known at compile time here, so it becomes a constant.
                let sw = sig_w.get(*sig_id as usize).copied().unwrap_or(0);
                if sw > 0 && *bit >= sw {
                    let zero = builder.ins().iconst(types::I64, 0);
                    let one = builder.ins().iconst(types::I64, 1);
                    st2(builder, pointer_type, regs, xz, *dest, zero, one);
                } else if sw > 64 && *bit >= 64 {
                    // WIDE signal, bit above the low plane word. The fast
                    // path below loads only that low word and emits
                    // `v >> bit`; a shift amount >= 64 is masked to
                    // `bit & 63`, so `sig[242]` silently returned bit 50 of
                    // the low word — a wrong-but-plausible value that
                    // propagated as real data. (`block_signals_fit_u64`
                    // admits this shape on the stated assumption that bits
                    // >= 64 take the slice bridge; only `LoadSignalRange`
                    // actually did.) Take the same bridge here: it addresses
                    // any window of a wide signal and returns it at bit 0.
                    let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                    let loc = builder.ins().iconst(types::I32, *bit as i64);
                    let wc = builder.ins().iconst(types::I32, 1);
                    let call = builder.ins().call(load_slice_ref, &[sim_ptr, id, loc, wc]);
                    let v = builder.inst_results(call)[0];
                    let xcall = builder
                        .ins()
                        .call(load_slice_xz_ref, &[sim_ptr, id, loc, wc]);
                    let x = builder.inst_results(xcall)[0];
                    let one = builder.ins().iconst(types::I64, 1);
                    let vb = builder.ins().band(v, one);
                    let xb = builder.ins().band(x, one);
                    st2(builder, pointer_type, regs, xz, *dest, vb, xb);
                } else {
                    let (v, x) = match raw_sig_loads(builder, tpl, pointer_type, inline_storage, *sig_id)
                    {
                        Some(p) => p,
                        None => {
                            let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                            let call = builder.ins().call(load_ref, &[sim_ptr, id]);
                            let v = builder.inst_results(call)[0];
                            let xcall = builder.ins().call(load_xz_ref, &[sim_ptr, id]);
                            (v, builder.inst_results(xcall)[0])
                        }
                    };
                    let sh = builder.ins().iconst(types::I64, *bit as i64);
                    let one = builder.ins().iconst(types::I64, 1);
                    let vs = builder.ins().ushr(v, sh);
                    let vb = builder.ins().band(vs, one);
                    let xs = builder.ins().ushr(x, sh);
                    let xb = builder.ins().band(xs, one);
                    st2(builder, pointer_type, regs, xz, *dest, vb, xb);
                }
            }
            Insn::LoadSignalRange(b_load_signal_range) => {let (dest, sig_id, left, right) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right);
                let lo = (*left).min(*right);
                let hi = (*left).max(*right);
                let w = left.abs_diff(*right) + 1;
                if w > 64 {
                    return Err(());
                }
                // §11.5.1: positions beyond the signal's width read x.
                let sw = sig_w.get(*sig_id as usize).copied().unwrap_or(0);
                let full = mask_of(w);
                let oor: u64 = if sw > 0 && lo >= sw {
                    full
                } else if sw > 0 && hi >= sw {
                    (full >> (sw - lo)) << (sw - lo)
                } else {
                    0
                };
                if sw > 64 {
                    // Wide signal: the slice bridges hand back exactly the
                    // addressed window, already shifted to bit 0.
                    let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                    let loc = builder.ins().iconst(types::I32, lo as i64);
                    let wc = builder.ins().iconst(types::I32, w as i64);
                    let call = builder.ins().call(load_slice_ref, &[sim_ptr, id, loc, wc]);
                    let v = builder.inst_results(call)[0];
                    let xcall = builder
                        .ins()
                        .call(load_slice_xz_ref, &[sim_ptr, id, loc, wc]);
                    let x = builder.inst_results(xcall)[0];
                    let keepc = builder.ins().iconst(types::I64, (full & !oor) as i64);
                    let vm = builder.ins().band(v, keepc);
                    let xm0 = builder.ins().band(x, keepc);
                    let oc = builder.ins().iconst(types::I64, oor as i64);
                    let xm = builder.ins().bor(xm0, oc);
                    st2(builder, pointer_type, regs, xz, *dest, vm, xm);
                    return Ok(());
                }
                let (v, x) = match raw_sig_loads(builder, tpl, pointer_type, inline_storage, *sig_id) {
                    Some(p) => p,
                    None => {
                        let id = tpl.id(&mut *builder, types::I64, *sig_id as u64);
                        let call = builder.ins().call(load_ref, &[sim_ptr, id]);
                        let v = builder.inst_results(call)[0];
                        let xcall = builder.ins().call(load_xz_ref, &[sim_ptr, id]);
                        (v, builder.inst_results(xcall)[0])
                    }
                };
                let sh = builder.ins().iconst(types::I64, lo as i64);
                let keepc = builder.ins().iconst(types::I64, (full & !oor) as i64);
                let vs = builder.ins().ushr(v, sh);
                let vm = builder.ins().band(vs, keepc);
                let xs = builder.ins().ushr(x, sh);
                let xm0 = builder.ins().band(xs, keepc);
                let oc = builder.ins().iconst(types::I64, oor as i64);
                let xm = builder.ins().bor(xm0, oc);
                st2(builder, pointer_type, regs, xz, *dest, vm, xm);
            }
            // §11.4.11: `c ? t : e` — a definitely-true condition takes t, a
            // definitely-false one takes e, and an UNKNOWN condition merges:
            // bits where both branches are known and agree keep their value,
            // every other bit reads x.
            Insn::Select(b_select) => {let (dest, c, t, e) = (&b_select.dest, &b_select.cond, &b_select.r#then, &b_select.r#else);
                if b_select.kind != SelectKind::Bits {
                    return Err(());
                }
                let (cv, cx) = ld2(builder, pointer_type, regs, xz, *c);
                let (tv, tx) = ld2(builder, pointer_type, regs, xz, *t);
                let (ev, ex) = ld2(builder, pointer_type, regs, xz, *e);
                let (ct, cf) = truthiness(builder, cv, cx);
                let ntx = builder.ins().bnot(tx);
                let nex = builder.ins().bnot(ex);
                let both_known = builder.ins().band(ntx, nex);
                let diff = builder.ins().bxor(tv, ev);
                let ndiff = builder.ins().bnot(diff);
                let agree = builder.ins().band(both_known, ndiff);
                let mv = builder.ins().band(tv, agree);
                let mx = builder.ins().bnot(agree);
                let sel_ve = builder.ins().select(cf, ev, mv);
                let sel_xe = builder.ins().select(cf, ex, mx);
                let out_v = builder.ins().select(ct, tv, sel_ve);
                let out_x = builder.ins().select(ct, tx, sel_xe);
                st2(builder, pointer_type, regs, xz, *dest, out_v, out_x);
            }
            // Fused Move+Resize: resize the SOURCE register's planes into
            // the destination. Same §11.8.1 sign-extension rule as Resize.
            MoveResize(d, sr, width) => {
                if *width > 64 {
                    return Err(());
                }
                let (mut v, mut x) = ld2(builder, pointer_type, regs, xz, *sr);
                let cur_w = reg_w.get(*sr as usize).copied().unwrap_or(0);
                if reg_s.get(*sr as usize).copied().unwrap_or(false) && cur_w > 0 && *width > cur_w
                {
                    let (ve, xe) = sext_planes(builder, v, x, cur_w);
                    v = ve;
                    x = xe;
                }
                let mask: u64 = if *width >= 64 {
                    u64::MAX
                } else {
                    (1u64 << *width) - 1
                };
                let mc = builder.ins().iconst(types::I64, mask as i64);
                let mv = builder.ins().band(v, mc);
                let mx = builder.ins().band(x, mc);
                st2(builder, pointer_type, regs, xz, *d, mv, mx);
            }
            Resize(reg, width) => {
                // Emulates Value::resize: narrowing masks; widening a SIGNED
                // register SIGN-EXTENDS from its current width (§11.8.1 —
                // `-1` at 32 bits resized to a 64-bit context must become
                // 64-bit -1, which is what makes `(-1)*(-1)` equal 1). The
                // xz plane extends identically so an X sign bit fills as X.
                let (mut v, mut x) = ld2(builder, pointer_type, regs, xz, *reg);
                let cur_w = reg_w.get(*reg as usize).copied().unwrap_or(0);
                if reg_s.get(*reg as usize).copied().unwrap_or(false) && cur_w > 0 && *width > cur_w
                {
                    let (ve, xe) = sext_planes(builder, v, x, cur_w);
                    v = ve;
                    x = xe;
                }
                let mask: u64 = if *width >= 64 {
                    u64::MAX
                } else {
                    (1u64 << *width) - 1
                };
                let mc = builder.ins().iconst(types::I64, mask as i64);
                let mv = builder.ins().band(v, mc);
                let mx = builder.ins().band(x, mc);
                st2(builder, pointer_type, regs, xz, *reg, mv, mx);
            }
            // §11.5.1 — all four select forms below are 4-STATE and
            // OUT-OF-RANGE AWARE: a position outside the base's declared
            // width reads x, and a `-:` select can carry a NEGATIVE low
            // bound at runtime (the old arm's unsigned min/max picked the
            // wrong lsb for those, and every arm dropped the xz plane
            // entirely — surfaced the moment comb entries began compiling).
            BitSelect(dest, base, idx) => {
                let w = reg_w.get(*base as usize).copied().unwrap_or(0);
                if w == 0 {
                    return Err(());
                }
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *base);
                let (i, ix) = ld2(builder, pointer_type, regs, xz, *idx);
                // One UNSIGNED compare covers both ends: a negative index
                // wraps to a huge u64 and fails `idx < w`. An index with an
                // x/z bit reads x as well (§11.5.1).
                let wv = builder.ins().iconst(types::I64, w as i64);
                let one = builder.ins().iconst(types::I64, 1);
                let zero = builder.ins().iconst(types::I64, 0);
                let inr0 = builder.ins().icmp(IntCC::UnsignedLessThan, i, wv);
                let iclean = builder.ins().icmp(IntCC::Equal, ix, zero);
                let inr = builder.ins().band(inr0, iclean);
                let vs = builder.ins().ushr(bv, i);
                let vb = builder.ins().band(vs, one);
                let xs = builder.ins().ushr(bx, i);
                let xb = builder.ins().band(xs, one);
                let out_v = builder.ins().select(inr, vb, zero);
                let out_x = builder.ins().select(inr, xb, one);
                st2(builder, pointer_type, regs, xz, *dest, out_v, out_x);
            }
            BitSelectConst(dest, base, idx) => {
                let w = reg_w.get(*base as usize).copied().unwrap_or(0);
                if w == 0 {
                    return Err(());
                }
                if *idx >= w {
                    // Compile-time out of range: constant x.
                    let zero = builder.ins().iconst(types::I64, 0);
                    let one = builder.ins().iconst(types::I64, 1);
                    st2(builder, pointer_type, regs, xz, *dest, zero, one);
                } else {
                    let (bv, bx) = ld2(builder, pointer_type, regs, xz, *base);
                    let one = builder.ins().iconst(types::I64, 1);
                    let vs = builder.ins().ushr_imm(bv, *idx as i64);
                    let vb = builder.ins().band(vs, one);
                    let xs = builder.ins().ushr_imm(bx, *idx as i64);
                    let xb = builder.ins().band(xs, one);
                    st2(builder, pointer_type, regs, xz, *dest, vb, xb);
                }
            }
            Insn::RangeSelect(b_range_select) => {let (dest, base, left_r, right_r) = (&b_range_select.dest, &b_range_select.base, &b_range_select.left, &b_range_select.right);
                let w = reg_w.get(*base as usize).copied().unwrap_or(0);
                if w == 0 {
                    return Err(());
                }
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *base);
                let (l0, lx) = ld2(builder, pointer_type, regs, xz, *left_r);
                let (r0, rx) = ld2(builder, pointer_type, regs, xz, *right_r);
                let mut l = l0;
                let mut r = r0;
                // §11.5.1: a bound with an x/z bit makes the whole select x.
                let bxz = builder.ins().bor(lx, rx);
                // Match the interpreter exactly: bounds are 32-bit index
                // arithmetic, truncated to u32 and REINTERPRETED as i32
                // unconditionally (`[1 -: 4]`'s low bound arrives as
                // 0xFFFF_FFFE and must read as -2). No signedness heuristics
                // — the interpreter applies none either.
                let c32 = builder.ins().iconst(types::I64, 32);
                for br in [&mut l, &mut r] {
                    let up = builder.ins().ishl(*br, c32);
                    *br = builder.ins().sshr(up, c32);
                }
                // SIGNED min/max: `[1 -: 4]` reaches here with lsb = -2.
                let le = builder.ins().icmp(IntCC::SignedLessThanOrEqual, l, r);
                let lsb = builder.ins().select(le, l, r);
                let msb = builder.ins().select(le, r, l);
                let zero = builder.ins().iconst(types::I64, 0);
                let ones = builder.ins().iconst(types::I64, -1);
                let c64 = builder.ins().iconst(types::I64, 64);
                // Value/xz planes shifted toward bit 0: right by lsb when
                // lsb >= 0, left by -lsb otherwise. Shift amounts >= 64
                // wrap on x86, so they are selected to a zero result.
                let neg = builder.ins().icmp(IntCC::SignedLessThan, lsb, zero);
                let nlsb = builder.ins().ineg(lsb);
                let sr = builder.ins().select(neg, zero, lsb);
                let sl = builder.ins().select(neg, nlsb, zero);
                let sr_big = builder.ins().icmp(IntCC::SignedGreaterThanOrEqual, sr, c64);
                let sl_big = builder.ins().icmp(IntCC::SignedGreaterThanOrEqual, sl, c64);
                let vsr = builder.ins().ushr(bv, sr);
                let vsr = builder.ins().select(sr_big, zero, vsr);
                let vsl = builder.ins().ishl(vsr, sl);
                let v2 = builder.ins().select(sl_big, zero, vsl);
                let xsr = builder.ins().ushr(bx, sr);
                let xsr = builder.ins().select(sr_big, zero, xsr);
                let xsl = builder.ins().ishl(xsr, sl);
                let x2 = builder.ins().select(sl_big, zero, xsl);
                // Result-width mask: resw = msb - lsb + 1 (>= 1).
                let one = builder.ins().iconst(types::I64, 1);
                let diff = builder.ins().isub(msb, lsb);
                let resw = builder.ins().iadd(diff, one);
                let inv = builder.ins().isub(c64, resw);
                let resm0 = builder.ins().ushr(ones, inv);
                let resw_big = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, resw, c64);
                let resm = builder.ins().select(resw_big, ones, resm0);
                // Out-of-range positions read x. Low side: result indices
                // below -lsb (only when lsb < 0). High side: indices at or
                // above w - lsb.
                let lo_cnt0 = builder.ins().select(neg, nlsb, zero);
                let lo_cnt_big = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, lo_cnt0, c64);
                let lo_inv = builder.ins().isub(c64, lo_cnt0);
                let lo_m0 = builder.ins().ushr(ones, lo_inv);
                let lo_zero = builder.ins().icmp(IntCC::Equal, lo_cnt0, zero);
                let lo_m1 = builder.ins().select(lo_zero, zero, lo_m0);
                let xmask_lo = builder.ins().select(lo_cnt_big, ones, lo_m1);
                let wv = builder.ins().iconst(types::I64, w as i64);
                let hi_start0 = builder.ins().isub(wv, lsb);
                let hs_neg = builder.ins().icmp(IntCC::SignedLessThan, hi_start0, zero);
                let hi_start = builder.ins().select(hs_neg, zero, hi_start0);
                let hs_big = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, hi_start, c64);
                let hi_m0 = builder.ins().ishl(ones, hi_start);
                let xmask_hi = builder.ins().select(hs_big, zero, hi_m0);
                let oor = builder.ins().bor(xmask_lo, xmask_hi);
                let noor = builder.ins().bnot(oor);
                let vkeep = builder.ins().band(v2, noor);
                let out_v0 = builder.ins().band(vkeep, resm);
                let xall = builder.ins().bor(x2, oor);
                let out_x0 = builder.ins().band(xall, resm);
                let bclean = builder.ins().icmp(IntCC::Equal, bxz, zero);
                let dw = reg_w.get(*dest as usize).copied().unwrap_or(0);
                let xfull = builder.ins().iconst(types::I64, width_mask_i64(dw));
                let out_v = builder.ins().select(bclean, out_v0, zero);
                let out_x = builder.ins().select(bclean, out_x0, xfull);
                st2(builder, pointer_type, regs, xz, *dest, out_v, out_x);
            }
            Insn::RangeSelectConst(b_range_select_const) => {let (dest, base, l_imm, r_imm) = (&b_range_select_const.dest, &b_range_select_const.base, &b_range_select_const.left, &b_range_select_const.right);
                let w = reg_w.get(*base as usize).copied().unwrap_or(0);
                if w == 0 {
                    return Err(());
                }
                let lsb = (*l_imm).min(*r_imm);
                let msb = (*l_imm).max(*r_imm);
                let resw = msb - lsb + 1;
                if resw >= 64 {
                    return Err(());
                }
                let resm: u64 = (1u64 << resw) - 1;
                // Compile-time OOR mask (bounds are unsigned here — the
                // negative-low form arrives as dynamic RangeSelect).
                let oor: u64 = if lsb >= w {
                    resm
                } else if msb >= w {
                    (resm >> (w - lsb)) << (w - lsb)
                } else {
                    0
                };
                let (bv, bx) = ld2(builder, pointer_type, regs, xz, *base);
                let vs = builder.ins().ushr_imm(bv, lsb as i64);
                let xs = builder.ins().ushr_imm(bx, lsb as i64);
                let keep = builder.ins().iconst(types::I64, (resm & !oor) as i64);
                let out_v = builder.ins().band(vs, keep);
                let xm = builder.ins().band(xs, keep);
                let oc = builder.ins().iconst(types::I64, oor as i64);
                let out_x = builder.ins().bor(xm, oc);
                st2(builder, pointer_type, regs, xz, *dest, out_v, out_x);
            }
            // ArrayOperand is no longer a raw C string. Passing its String
            // buffer to xezim_jit_load_array_elem (which expects a CStr) is
            // both unterminated and loses the dense-array metadata. Keep
            // dynamic array blocks on the interpreter until the JIT bridge
            // accepts a resolved array descriptor.
            // Dense arrays only: the element signal id is arithmetic on
            // (first_id, lo, hi), so no name lookup is needed. Mirrors the
            // interpreter exactly: an X/Z index reads as index 0
            // (`to_u64().unwrap_or(0)`), and an out-of-range index yields a
            // 1-bit X. Named arrays abort the block's compilation.
            Insn::LoadArrayElem(b_load_array_elem) => {let (d, arr, idx_reg) = (&b_load_array_elem.dest, &b_load_array_elem.array, &b_load_array_elem.index_reg);
                let crate::compiler::bytecode::ArrayOperand::Dense {
                    first_id,
                    lo,
                    hi,
                    elem_two_state,
                    elem_null_handle,
                    ..
                } = arr.as_ref()
                else {
                    return Err(());
                };
                let (iv, ix) = ld2(builder, pointer_type, regs, xz, *idx_reg);
                let zero = builder.ins().iconst(types::I64, 0);
                // Interpreter parity: an index with an x/z bit reads x
                // (§7.4.6), exactly like one out of range.
                let nix = builder.ins().bnot(ix);
                let eff = builder.ins().band(iv, nix);
                let lo_c = builder.ins().iconst(types::I64, *lo);
                let hi_c = builder.ins().iconst(types::I64, *hi);
                let ge = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, eff, lo_c);
                let le = builder.ins().icmp(IntCC::SignedLessThanOrEqual, eff, hi_c);
                let inb0 = builder.ins().band(ge, le);
                let iclean = builder.ins().icmp(IntCC::Equal, ix, zero);
                let inb = builder.ins().band(inb0, iclean);
                let off = builder.ins().isub(eff, lo_c);
                let first_c = tpl.id(&mut *builder, types::I64, *first_id as u64);
                let eid = builder.ins().iadd(first_c, off);
                let eid_safe = builder.ins().select(inb, eid, first_c);
                let (val, xzv) = match inline_storage {
                    Some((base_ptr, len)) if (*first_id as u64) < len as u64 => {
                        raw_sig_loads_dyn(builder, pointer_type, base_ptr, eid_safe)
                    }
                    _ => {
                        let call = builder.ins().call(load_ref, &[sim_ptr, eid_safe]);
                        let val = builder.inst_results(call)[0];
                        let xcall = builder.ins().call(load_xz_ref, &[sim_ptr, eid_safe]);
                        (val, builder.inst_results(xcall)[0])
                    }
                };
                let minus1 = builder.ins().iconst(types::I64, -1);
                let inb_mask = builder.ins().select(inb, minus1, zero);
                let v = builder.ins().band(val, inb_mask);
                // Miss: 0 for 2-state element type or null handle (§7.4.5, §7.4.6), all-x for 4-state.
                let dw = reg_w.get(*d as usize).copied().unwrap_or(0);
                let xall_bits = if *elem_two_state || *elem_null_handle {
                    0
                } else {
                    width_mask_i64(dw)
                };
                let xall = builder.ins().iconst(types::I64, xall_bits);
                let x = builder.ins().select(inb, xzv, xall);
                st2(builder, pointer_type, regs, xz, *d, v, x);
            }
            // Dense-array blocking element store. Same index rules as the
            // load; an out-of-range (or unresolvable) index stores nowhere.
            Insn::BlockingAssignArray(b_blocking_assign_array) => {let (arr, idx_reg, val_reg, width) = (&b_blocking_assign_array.array, &b_blocking_assign_array.index_reg, &b_blocking_assign_array.value_reg, &b_blocking_assign_array.width);
                let crate::compiler::bytecode::ArrayOperand::Dense {
                    first_id, lo, hi, ..
                } = arr.as_ref()
                else {
                    return Err(());
                };
                let (iv, ix) = ld2(builder, pointer_type, regs, xz, *idx_reg);
                let (vv, vx) =
                    store_planes(builder, pointer_type, regs, xz, reg_w, reg_s, *val_reg)?;
                // Same index rules as the load.
                let nix = builder.ins().bnot(ix);
                let eff = builder.ins().band(iv, nix);
                let lo_c = builder.ins().iconst(types::I64, *lo);
                let hi_c = builder.ins().iconst(types::I64, *hi);
                let ge = builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, eff, lo_c);
                let le = builder.ins().icmp(IntCC::SignedLessThanOrEqual, eff, hi_c);
                let inb0 = builder.ins().band(ge, le);
                // An index with an x/z bit modifies nothing (§7.4.6).
                let zero_i = builder.ins().iconst(types::I64, 0);
                let iclean = builder.ins().icmp(IntCC::Equal, ix, zero_i);
                let inb = builder.ins().band(inb0, iclean);
                let store_b = builder.create_block();
                let join_b = builder.create_block();
                builder.ins().brif(inb, store_b, &[], join_b, &[]);
                builder.switch_to_block(store_b);
                let off = builder.ins().isub(eff, lo_c);
                let first_c = tpl.id(&mut *builder, types::I64, *first_id as u64);
                let eid = builder.ins().iadd(first_c, off);
                let wc = builder.ins().iconst(types::I32, *width as i64);
                builder
                    .ins()
                    .call(store_4s_ref, &[sim_ptr, eid, vv, vx, wc]);
                builder.ins().jump(join_b, &[]);
                builder.switch_to_block(join_b);
            }
            _ => return Err(()),
        }
        Ok(())
    }

    /// §4.1.6/§11.4.5: a relational or equality operator with ANY unknown bit
    /// in either operand yields 1'bx, not a 0/1 answer.
    fn emit_cmp(
        builder: &mut FunctionBuilder,
        _pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        reg_w: &[u32],
        reg_s: &[bool],
        d: u16,
        l: u16,
        r: u16,
        cc: IntCC,
    ) {
        // §11.4.4: a relational compares SIGNED only when BOTH operands are
        // signed — then each operand's value is its sign-extended form.
        let both_signed = reg_s.get(l as usize).copied().unwrap_or(false)
            && reg_s.get(r as usize).copied().unwrap_or(false);
        let cc = if both_signed {
            match cc {
                IntCC::UnsignedLessThan => IntCC::SignedLessThan,
                IntCC::UnsignedLessThanOrEqual => IntCC::SignedLessThanOrEqual,
                IntCC::UnsignedGreaterThan => IntCC::SignedGreaterThan,
                IntCC::UnsignedGreaterThanOrEqual => IntCC::SignedGreaterThanOrEqual,
                other => other,
            }
        } else {
            cc
        };
        let mut lv = builder.use_var(regs[l as usize]);
        let mut rv = builder.use_var(regs[r as usize]);
        let mut lx = builder.use_var(xz[l as usize]);
        let mut rx = builder.use_var(xz[r as usize]);
        if both_signed {
            let lw = reg_w.get(l as usize).copied().unwrap_or(0);
            let rw = reg_w.get(r as usize).copied().unwrap_or(0);
            // Extend BOTH planes: the known-bit mask below must see the x
            // plane in the same (sign-extended) bit positions as the values.
            if lw > 0 && lw < 64 {
                let (ve, xe) = sext_planes(builder, lv, lx, lw);
                lv = ve;
                lx = xe;
            }
            if rw > 0 && rw < 64 {
                let (ve, xe) = sext_planes(builder, rv, rx, rw);
                rv = ve;
                rx = xe;
            }
        }
        let cmp = builder.ins().icmp(cc, lv, rv);
        // Cranelift icmp returns an I8 (boolean). Extend to I64 for
        // storage; Verilog relational ops produce a 1-bit value where
        // 0 = false, 1 = true.
        let ext = builder.ins().uextend(types::I64, cmp);
        let anyx = builder.ins().bor(lx, rx);
        let zero = builder.ins().iconst(types::I64, 0);
        let one = builder.ins().iconst(types::I64, 1);
        let unknown = builder.ins().icmp(IntCC::NotEqual, anyx, zero);
        let out_v = builder.ins().select(unknown, zero, ext);
        let out_x = builder.ins().select(unknown, one, zero);
        // §11.4.5: for == / != a bit that is KNOWN in both operands and
        // differs decides the result even when other bits are X/Z —
        // `8'b1010_1x10 == 8'h6B` is a definite 0, not x. (Relational
        // < / <= / > / >= stay whole-X: ordering can flip on an unknown.)
        let (out_v, out_x) = if matches!(cc, IntCC::Equal | IntCC::NotEqual) {
            let known = builder.ins().bnot(anyx);
            let diffv = builder.ins().bxor(lv, rv);
            let diff_known = builder.ins().band(diffv, known);
            let decided = builder.ins().icmp(IntCC::NotEqual, diff_known, zero);
            let dv = if matches!(cc, IntCC::NotEqual) {
                one
            } else {
                zero
            };
            (
                builder.ins().select(decided, dv, out_v),
                builder.ins().select(decided, zero, out_x),
            )
        } else {
            (out_v, out_x)
        };
        builder.def_var(regs[d as usize], out_v);
        builder.def_var(xz[d as usize], out_x);
    }

    /// §11.4.5/§11.8.1: `===` compares the literal four-state encodings
    /// after signed extension when both operands are signed. Extending both
    /// to 64 bits gives the same equality as extending to their common width,
    /// and replicates X/Z sign bits in both planes just like Value::case_eq.
    fn case_eq_planes(
        builder: &mut FunctionBuilder,
        (mut lv, mut lx): (Value, Value),
        (mut rv, mut rx): (Value, Value),
        (lw, rw): (u32, u32),
        both_signed: bool,
    ) -> Value {
        if both_signed {
            (lv, lx) = sext_planes(builder, lv, lx, lw);
            (rv, rx) = sext_planes(builder, rv, rx, rw);
        }
        let veq = builder.ins().icmp(IntCC::Equal, lv, rv);
        let xeq = builder.ins().icmp(IntCC::Equal, lx, rx);
        let both = builder.ins().band(veq, xeq);
        builder.ins().uextend(types::I64, both)
    }

    /// Static width propagation for the masking pass in `codegen_block`.
    ///
    /// The interpreter's `Value` carries its width intrinsically, so `~a` on a
    /// 1-bit operand IS 1 bit. A JIT register is a bare u64 pair — after
    /// `BitNot`, the 63 bits above the operand's width are garbage ones, and
    /// the bytecode does NOT always follow with a `Resize` (the interpreter
    /// never needed one). `if (~rst_b)` then read those garbage bits as TRUE
    /// and a c910-shaped FSM held itself in reset forever. Returns
    /// `(dest reg, result width)` for the ops whose result can EXCEED the
    /// width the interpreter would have kept — the codegen masks both planes
    /// after emitting them. Width 0 = unknown; no mask.
    pub fn insn_result_width(insn: &Insn, reg_w: &[u32], _sig_w: &[u32]) -> Option<(u16, u32)> {
        use Insn::*;
        let rw = |r: &u16| reg_w.get(*r as usize).copied().unwrap_or(0);
        let need_mask = |d: u16, w: u32| if w >= 1 && w < 64 { Some((d, w)) } else { None };
        match insn {
            BitNot(d, s) => need_mask(*d, rw(s)), Negate(d, s) => need_mask(*d, rw(s)),
            BitXnor(d, l, r) => {
                let (lw, rw_) = (rw(l), rw(r));
                if lw == 0 || rw_ == 0 {
                    None
                } else {
                    need_mask(*d, lw.max(rw_))
                }
            }, Add(d, l, r) => {
                let (lw, rw_) = (rw(l), rw(r));
                if lw == 0 || rw_ == 0 {
                    None
                } else {
                    need_mask(*d, lw.max(rw_))
                }
            }, Sub(d, l, r) => {
                let (lw, rw_) = (rw(l), rw(r));
                if lw == 0 || rw_ == 0 {
                    None
                } else {
                    need_mask(*d, lw.max(rw_))
                }
            }, Mul(d, l, r) => {
                let (lw, rw_) = (rw(l), rw(r));
                if lw == 0 || rw_ == 0 {
                    None
                } else {
                    need_mask(*d, lw.max(rw_))
                }
            }
            Shl(d, l, _) => need_mask(*d, rw(l)), AShr(d, l, _) => need_mask(*d, rw(l)),
            Insn::BinOpConst(b_bin_op_const1) => {let (d, sr, k, kind) = (&b_bin_op_const1.dest, &b_bin_op_const1.src, &b_bin_op_const1.val, &b_bin_op_const1.kind);
                use crate::compiler::bytecode::BinOpConstKind as K;
                match kind {
                    K::Add | K::Mul | K::Sub => {
                        let sw = rw(sr);
                        if sw == 0 || k.width == 0 {
                            None
                        } else {
                            need_mask(*d, sw.max(k.width))
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Track the width each register holds, in program order. Regs are
    /// allocated fresh per value by the bytecode compiler, so a linear walk is
    /// sound; anything not understood records width 0 (= unknown, no mask).
    pub fn update_reg_meta(
        insn: &Insn,
        reg_w: &mut [u32],
        reg_s: &mut [bool],
        sig_w: &[u32],
        sig_signed: &[bool],
    ) {
        use Insn::*;
        // Signedness propagation mirrors §11.8.1: an operation is signed only
        // when every operand is; loads take the signal's declared signedness;
        // `SetSigned` marks a register explicitly (parameters, casts).
        match insn {
            LoadConst(d, v) => reg_s[*d as usize] = v.is_signed,
            LoadSignal(d, _) => reg_s[*d as usize] = false,
            LoadSignalSigned(d, sid) => {
                reg_s[*d as usize] = sig_signed.get(*sid as usize).copied().unwrap_or(true)
            }
            SetSigned(r) => reg_s[*r as usize] = true,
            ClearSigned(r) => reg_s[*r as usize] = false,
            Concat(d, _) => reg_s[*d as usize] = false,
            Replicate(d, ..) => reg_s[*d as usize] = false,
            // `emit_insn` compiles no table that mixes signs.
            CaseLut(lut) => reg_s[lut.dest as usize] = lut.default.is_signed,
            MoveResize(d, sr, _) => reg_s[*d as usize] = reg_s[*sr as usize],
            CmpBranch(b_cmp_branch_const) => { let (_, _, _, tmp, _) = (&b_cmp_branch_const.kind, &b_cmp_branch_const.l, &b_cmp_branch_const.r, &b_cmp_branch_const.r#tmp, &b_cmp_branch_const.target); {
                reg_s[*tmp as usize] = false
            } }, CmpBranchConst(b_cmp_branch) => { let (_, _, _, tmp, _) = (&b_cmp_branch.kind, &b_cmp_branch.src, &b_cmp_branch.val, &b_cmp_branch.tmp, &b_cmp_branch.target); {
                reg_s[*tmp as usize] = false
            } }
            Insn::BinOpConst(b_bin_op_const2) => {let (d, sr, k, kind) = (&b_bin_op_const2.dest, &b_bin_op_const2.src, &b_bin_op_const2.val, &b_bin_op_const2.kind);
                use crate::compiler::bytecode::BinOpConstKind as K;
                reg_s[*d as usize] = match kind {
                    K::Add | K::Xor | K::And | K::Or | K::Mul | K::Sub => {
                        reg_s[*sr as usize] && k.is_signed
                    }
                    K::Eq | K::CaseEq => false,
                }
            }
            Insn::LoadArrayElem(b_load_array_elem1) => {let (d, arr, _) = (&b_load_array_elem1.dest, &b_load_array_elem1.array, &b_load_array_elem1.index_reg);
                reg_s[*d as usize] = match arr.as_ref() {
                    crate::compiler::bytecode::ArrayOperand::Dense {
                        first_id,
                        elem_signed,
                        ..
                    } => sig_signed.get(*first_id).copied().unwrap_or(*elem_signed),
                    _ => false,
                }
            }
            Move(d, s2) => reg_s[*d as usize] = reg_s[*s2 as usize],
            BitNot(d, s2) => reg_s[*d as usize] = reg_s[*s2 as usize], Negate(d, s2) => reg_s[*d as usize] = reg_s[*s2 as usize],
            Add(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize], Sub(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize], Mul(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize], BitAnd(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize], BitOr(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize], BitXor(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize], BitXnor(d, l, r) => reg_s[*d as usize] = reg_s[*l as usize] && reg_s[*r as usize],
            Shl(d, l, _) => reg_s[*d as usize] = reg_s[*l as usize], Shr(d, l, _) => reg_s[*d as usize] = reg_s[*l as usize], AShr(d, l, _) => reg_s[*d as usize] = reg_s[*l as usize],
            Eq(d, ..) => reg_s[*d as usize] = false, Neq(d, ..) => reg_s[*d as usize] = false, CaseEq(d, ..) => reg_s[*d as usize] = false, CasezEq(d, ..) => reg_s[*d as usize] = false, CasexEq(d, ..) => reg_s[*d as usize] = false, Lt(d, ..) => reg_s[*d as usize] = false, Leq(d, ..) => reg_s[*d as usize] = false, Gt(d, ..) => reg_s[*d as usize] = false, Geq(d, ..) => reg_s[*d as usize] = false, LogAnd(d, ..) => reg_s[*d as usize] = false, LogOr(d, ..) => reg_s[*d as usize] = false, LogNot(d, _) => reg_s[*d as usize] = false, ReduceAnd(d, _) => reg_s[*d as usize] = false, ReduceOr(d, _) => reg_s[*d as usize] = false, ReduceXor(d, _) => reg_s[*d as usize] = false, BitSelect(d, ..) => reg_s[*d as usize] = false, BitSelectConst(d, ..) => reg_s[*d as usize] = false,
            Insn::Select(b_select1) => { let (d, _, t, e) = (&b_select1.dest, &b_select1.cond, &b_select1.r#then, &b_select1.r#else); reg_s[*d as usize] = reg_s[*t as usize] && reg_s[*e as usize]},
            // §11.8.1: a bit- or part-select is unsigned. Registers are reused,
            // so a select left out here kept the sign of an earlier value.
            LoadSignalBit(d, ..) => reg_s[*d as usize] = false,
            LoadSignalRange(b) => reg_s[b.dest as usize] = false,
            RangeSelect(b) => reg_s[b.dest as usize] = false,
            RangeSelectConst(b) => reg_s[b.dest as usize] = false,
            _ => {}
        }
        update_reg_width_only(insn, reg_w, sig_w);
    }

    pub fn update_reg_width_only(insn: &Insn, reg_w: &mut [u32], sig_w: &[u32]) {
        use Insn::*;
        let set = |reg_w: &mut [u32], d: &u16, w: u32| {
            if let Some(slot) = reg_w.get_mut(*d as usize) {
                *slot = w;
            }
        };
        let get = |reg_w: &[u32], r: &u16| reg_w.get(*r as usize).copied().unwrap_or(0);
        match insn {
            LoadConst(d, v) => set(reg_w, d, v.width),
            LoadSignal(d, sid) => {
                set(reg_w, d, sig_w.get(*sid as usize).copied().unwrap_or(0))
            }, LoadSignalSigned(d, sid) => {
                set(reg_w, d, sig_w.get(*sid as usize).copied().unwrap_or(0))
            }
            LoadSignalBit(d, _, _) => set(reg_w, d, 1),
            Insn::LoadSignalRange(b_load_signal_range1) => { let (d, _, hi, lo) = (&b_load_signal_range1.dest, &b_load_signal_range1.signal_id, &b_load_signal_range1.left, &b_load_signal_range1.right); set(reg_w, d, hi.abs_diff(*lo) + 1)},
            // Same shape as `LoadSignalRange` (the unfused form of it). Needed
            // for parity with the bytecode compiler's `elide_redundant_resizes`
            // pass: a `Resize` it removes because it proved the width leaves
            // this table to derive that width by the same rules, and only these
            // two and `Select` were missing.
            Insn::RangeSelectConst(b_range_select_const1) => { let (d, _, hi, lo) = (&b_range_select_const1.dest, &b_range_select_const1.base, &b_range_select_const1.left, &b_range_select_const1.right); set(reg_w, d, hi.abs_diff(*lo) + 1)},
            // Its bounds may be known only at run time; `width` carries the
            // declared element width when the compiler retained it.
            RangeSelect(b) => set(reg_w, &b.dest, b.width),
            // Both `?:` outcomes and the X-condition `merge_unknown` are
            // `max(then, else)` wide; unknown unless the two branches agree.
            Insn::Select(b_select2) => {let (d, _, t, e) = (&b_select2.dest, &b_select2.cond, &b_select2.r#then, &b_select2.r#else);
                let (tw, ew) = (get(reg_w, t), get(reg_w, e));
                set(reg_w, d, if tw == ew { tw } else { 0 })
            }
            Move(d, s) => {
                let w = get(reg_w, s);
                set(reg_w, d, w)
            }
            Insn::LoadArrayElem(b_load_array_elem2) => {let (d, arr, _) = (&b_load_array_elem2.dest, &b_load_array_elem2.array, &b_load_array_elem2.index_reg);
                let w = match arr.as_ref() {
                    crate::compiler::bytecode::ArrayOperand::Dense {
                        first_id, elem_w, ..
                    } => sig_w.get(*first_id).copied().unwrap_or(*elem_w),
                    _ => 0,
                };
                set(reg_w, d, w)
            }
            Concat(d, parts) => {
                let mut total = 0u32;
                let mut known = true;
                for p in parts.iter() {
                    let w = get(reg_w, p);
                    if w == 0 {
                        known = false;
                        break;
                    }
                    total += w;
                }
                set(reg_w, d, if known && total <= 64 { total } else { 0 })
            }
            Resize(d, w) => set(reg_w, d, *w),
            MoveResize(d, _, w) => set(reg_w, d, *w),
            CmpBranch(b_bin_op_const) => { let (_, _, _, tmp, _) = (&b_bin_op_const.kind, &b_bin_op_const.l, &b_bin_op_const.r, &b_bin_op_const.r#tmp, &b_bin_op_const.target); set(reg_w, tmp, 1) }, CmpBranchConst(b_case_lut) => { let (_, _, _, tmp, _) = (&b_case_lut.kind, &b_case_lut.src, &b_case_lut.val, &b_case_lut.tmp, &b_case_lut.target); set(reg_w, tmp, 1) },
            Replicate(d, sr, cnt) => {
                let sw = get(reg_w, sr);
                let total = (sw as u64) * (*cnt as u64);
                set(
                    reg_w,
                    d,
                    if sw != 0 && total <= 64 {
                        total as u32
                    } else {
                        0
                    },
                )
            }
            Insn::CaseLut(b_case_lut1) => {let (d, _, lut) = (&b_case_lut1.dest, &b_case_lut1.base, b_case_lut1);
                let w0 = lut.default.width;
                let uniform = lut.table.iter().all(|e| e.width == w0);
                set(reg_w, d, if uniform && w0 <= 64 { w0 } else { 0 })
            }
            Insn::BinOpConst(b_bin_op_const3) => {let (d, sr, k, kind) = (&b_bin_op_const3.dest, &b_bin_op_const3.src, &b_bin_op_const3.val, &b_bin_op_const3.kind);
                use crate::compiler::bytecode::BinOpConstKind as K;
                match kind {
                    K::Eq | K::CaseEq => set(reg_w, d, 1),
                    K::Add | K::Xor | K::And | K::Or | K::Mul | K::Sub => {
                        let sw = get(reg_w, sr);
                        set(
                            reg_w,
                            d,
                            if sw == 0 || k.width == 0 {
                                0
                            } else {
                                sw.max(k.width)
                            },
                        )
                    }
                }
            }
            BitNot(d, s) => {
                let w = get(reg_w, s);
                set(reg_w, d, w)
            }, Negate(d, s) => {
                let w = get(reg_w, s);
                set(reg_w, d, w)
            }
            BitAnd(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }, BitOr(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }, BitXor(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }, BitXnor(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }, Add(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }, Sub(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }, Mul(d, l, r) => {
                let (lw, rw) = (get(reg_w, l), get(reg_w, r));
                set(reg_w, d, if lw == 0 || rw == 0 { 0 } else { lw.max(rw) })
            }
            Shl(d, l, _) => {
                let w = get(reg_w, l);
                set(reg_w, d, w)
            }, Shr(d, l, _) => {
                let w = get(reg_w, l);
                set(reg_w, d, w)
            }, AShr(d, l, _) => {
                let w = get(reg_w, l);
                set(reg_w, d, w)
            }
            Eq(d, ..) => set(reg_w, d, 1), Neq(d, ..) => set(reg_w, d, 1), CaseEq(d, ..) => set(reg_w, d, 1), CasezEq(d, ..) => set(reg_w, d, 1), CasexEq(d, ..) => set(reg_w, d, 1), Lt(d, ..) => set(reg_w, d, 1), Leq(d, ..) => set(reg_w, d, 1), Gt(d, ..) => set(reg_w, d, 1), Geq(d, ..) => set(reg_w, d, 1), LogAnd(d, ..) => set(reg_w, d, 1), LogOr(d, ..) => set(reg_w, d, 1), LogNot(d, _) => set(reg_w, d, 1), ReduceAnd(d, _) => set(reg_w, d, 1), ReduceOr(d, _) => set(reg_w, d, 1), ReduceXor(d, _) => set(reg_w, d, 1),
            BitSelect(d, ..) => set(reg_w, d, 1), BitSelectConst(d, ..) => set(reg_w, d, 1),
            _ => {}
        }
    }

    fn mask_of(w: u32) -> u64 {
        if w >= 64 { !0 } else { (1u64 << w) - 1 }
    }

    /// §10.7, §11.8.1: the planes of `r`, the value a store writes, with a
    /// signed value sign-extended from its own width to 64 bits. A store
    /// extends its value to the target's width by the value's own
    /// signedness; a JIT register is zero-extended and the store bridges
    /// take its low bits, so `v <= s` of a 2-bit `s` of -2 wrote 8'h02.
    /// Err when a signed value's width is unknown.
    #[allow(clippy::too_many_arguments)]
    fn store_planes(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        reg_w: &[u32],
        reg_s: &[bool],
        r: u16,
    ) -> Result<(Value, Value), ()> {
        let (v, x) = ld2(builder, pointer_type, regs, xz, r);
        if !reg_s.get(r as usize).copied().unwrap_or(false) {
            return Ok((v, x));
        }
        match reg_w.get(r as usize).copied().unwrap_or(0) {
            0 => Err(()),
            w => Ok(sext_planes(builder, v, x, w)),
        }
    }

    /// Sign-extend both planes of a (v, x) pair from bit `w-1` to 64 bits.
    ///
    /// §11.8.1/§11.3.3: a SIGNED operand fills its context with copies of its
    /// sign bit. A JIT register is a zero-extended u64, so `-1` stored at
    /// width 32 is 0xFFFF_FFFF — multiplying two of those gives
    /// 0xFFFF_FFFE_0000_0001, not 1, and `>>> `shifts in zeros. The xz plane
    /// extends the same way: an X sign bit must replicate as X.
    fn sext_planes(builder: &mut FunctionBuilder, v: Value, x: Value, w: u32) -> (Value, Value) {
        if w == 0 || w >= 64 {
            return (v, x);
        }
        let sh = builder.ins().iconst(types::I64, (64 - w) as i64);
        let vs = builder.ins().ishl(v, sh);
        let ve = builder.ins().sshr(vs, sh);
        let xs = builder.ins().ishl(x, sh);
        let xe = builder.ins().sshr(xs, sh);
        (ve, xe)
    }

    /// §11.4.7 truthiness of a 4-state word: `(definitely_true,
    /// definitely_false)`. True iff some bit is a known 1; false iff every bit
    /// is a known 0. Neither holds when the only set bits are unknown.
    fn truthiness(builder: &mut FunctionBuilder, v: Value, x: Value) -> (Value, Value) {
        let zero = builder.ins().iconst(types::I64, 0);
        let nx = builder.ins().bnot(x);
        let known_ones = builder.ins().band(v, nx);
        let t = builder.ins().icmp(IntCC::NotEqual, known_ones, zero);
        let any = builder.ins().bor(v, x);
        let f = builder.ins().icmp(IntCC::Equal, any, zero);
        (t, f)
    }

    /// Two-plane load straight from the always-maintained SoA planes
    /// (`signal_inline_bits`): one 16-byte stride entry per signal, val at
    /// +0, xz at +8. Returns None when the id is outside the mirror (the
    /// caller keeps its FFI path).
    fn raw_sig_loads(
        builder: &mut FunctionBuilder,
        tpl: Tpl,
        pointer_type: Type,
        inline_storage: Option<(u64, u32)>,
        sig_id: u32,
    ) -> Option<(Value, Value)> {
        let (base_ptr, len) = inline_storage?;
        if sig_id >= len {
            return None;
        }
        let (base, off) = tpl.entry(builder, pointer_type, base_ptr, sig_id);
        let v = builder
            .ins()
            .load(types::I64, MemFlags::trusted(), base, off);
        let x = builder
            .ins()
            .load(types::I64, MemFlags::trusted(), base, off + 8);
        Some((v, x))
    }

    /// Runtime-indexed two-plane load: `entry = base + eid*16`. The caller
    /// guarantees `eid` is a valid signal id (array spans are contiguous
    /// valid ids, bounds-checked before the id is formed).
    fn raw_sig_loads_dyn(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        base_ptr: u64,
        eid: Value,
    ) -> (Value, Value) {
        let base = builder.ins().iconst(pointer_type, base_ptr as i64);
        let sixteen = builder.ins().iconst(types::I64, 16);
        let off = builder.ins().imul(eid, sixteen);
        let addr = builder.ins().iadd(base, off);
        let v = builder.ins().load(types::I64, MemFlags::trusted(), addr, 0);
        let x = builder.ins().load(types::I64, MemFlags::trusted(), addr, 8);
        (v, x)
    }

    /// Load both planes of a VM register.
    /// §11.5.1: the index operand of a dynamic bit-store, with an x/z index
    /// turned into a deliberately OUT-OF-RANGE one. The store bridges already
    /// drop an out-of-range index, so this makes "unknown index writes
    /// nothing" fall out of the path that is already there. The x plane never
    /// reached the bridge, and the value plane has x bits masked to zero, so
    /// an unknown index arrived as a perfectly ordinary bit 0.
    /// x-plane mask covering `w` bits (all 64 when the width is unknown
    /// or wider than a register).
    fn width_mask_i64(w: u32) -> i64 {
        if w == 0 || w >= 64 {
            -1
        } else {
            ((1u64 << w) - 1) as i64
        }
    }

    fn dyn_bit_index_or_oob(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        r: u16,
    ) -> Value {
        let (iv, ix) = ld2(builder, pointer_type, regs, xz, r);
        let zero = builder.ins().iconst(types::I64, 0);
        let oob = builder.ins().iconst(types::I64, -1);
        let unknown = builder.ins().icmp(IntCC::NotEqual, ix, zero);
        builder.ins().select(unknown, oob, iv)
    }

    /// `xezim_jit_load_signal2` writes both planes through out-pointers:
    /// give it a scratch stack slot and read the planes back.
    fn load2_out(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        load2_ref: FuncRef,
        sim_ptr: Value,
        id: Value,
    ) -> (Value, Value) {
        let slot = builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            16,
            3,
        ));
        let vp = builder.ins().stack_addr(pointer_type, slot, 0);
        let xp = builder.ins().stack_addr(pointer_type, slot, 8);
        builder.ins().call(load2_ref, &[sim_ptr, id, vp, xp]);
        (
            builder.ins().stack_load(types::I64, slot, 0),
            builder.ins().stack_load(types::I64, slot, 8),
        )
    }

    fn ld2(
        builder: &mut FunctionBuilder,
        _pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        r: u16,
    ) -> (Value, Value) {
        (
            builder.use_var(regs[r as usize]),
            builder.use_var(xz[r as usize]),
        )
    }

    /// Store both planes of a VM register.
    fn st2(
        builder: &mut FunctionBuilder,
        _pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        d: u16,
        v: Value,
        x: Value,
    ) {
        builder.def_var(regs[d as usize], v);
        builder.def_var(xz[d as usize], x);
    }

    #[derive(Clone, Copy)]
    enum ShiftKind {
        Left,
        Logical,
        Arithmetic,
    }

    /// §11.4.10: a shift by a KNOWN amount shifts both planes — `4'bxxxx << 1`
    /// is `xxx0`, because the bit shifted in is a known 0, not an unknown. Only
    /// an unknown shift AMOUNT makes the whole result unknown. The amount is
    /// the whole count, not the count modulo 64 (the machine shifts mask it):
    /// 64 or more shifts every bit out, leaving 0, or copies of the sign bit
    /// for an arithmetic shift.
    fn emit_shift(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        d: u16,
        l: u16,
        r: u16,
        kind: ShiftKind,
    ) {
        let (lv, lx) = ld2(builder, pointer_type, regs, xz, l);
        let (rv, rx) = ld2(builder, pointer_type, regs, xz, r);
        let zero = builder.ins().iconst(types::I64, 0);
        let all_out = builder.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, rv, 64);
        let (sv, sx) = match kind {
            ShiftKind::Left | ShiftKind::Logical => {
                let (v, x) = if matches!(kind, ShiftKind::Left) {
                    (builder.ins().ishl(lv, rv), builder.ins().ishl(lx, rv))
                } else {
                    (builder.ins().ushr(lv, rv), builder.ins().ushr(lx, rv))
                };
                (
                    builder.ins().select(all_out, zero, v),
                    builder.ins().select(all_out, zero, x),
                )
            }
            ShiftKind::Arithmetic => {
                let max = builder.ins().iconst(types::I64, 63);
                let amt = builder.ins().select(all_out, max, rv);
                (builder.ins().sshr(lv, amt), builder.ins().sshr(lx, amt))
            }
        };
        let ones = builder.ins().iconst(types::I64, -1);
        let amt_unknown = builder.ins().icmp(IntCC::NotEqual, rx, zero);
        let out_v = builder.ins().select(amt_unknown, zero, sv);
        let out_x = builder.ins().select(amt_unknown, ones, sx);
        st2(builder, pointer_type, regs, xz, d, out_v, out_x);
    }

    /// §11.4.3 arithmetic / §11.4.10 shifts: any unknown bit in an operand
    /// makes the WHOLE result unknown. Emits `v = unk ? 0 : f(a,b)` and
    /// `x = unk ? ~0 : 0`; the destination width mask is applied by the
    /// following `Resize` or by the store bridge.
    fn emit_binop_arith(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        d: u16,
        l: u16,
        r: u16,
        op: impl FnOnce(&mut FunctionBuilder, Value, Value) -> Value,
    ) {
        let (lv, lx) = ld2(builder, pointer_type, regs, xz, l);
        let (rv, rx) = ld2(builder, pointer_type, regs, xz, r);
        let result = op(builder, lv, rv);
        let anyx = builder.ins().bor(lx, rx);
        let zero = builder.ins().iconst(types::I64, 0);
        let ones = builder.ins().iconst(types::I64, -1);
        let unknown = builder.ins().icmp(IntCC::NotEqual, anyx, zero);
        let out_v = builder.ins().select(unknown, zero, result);
        let out_x = builder.ins().select(unknown, ones, zero);
        st2(builder, pointer_type, regs, xz, d, out_v, out_x);
    }

    fn emit_binop(
        builder: &mut FunctionBuilder,
        _pointer_type: Type,
        regs: &[Variable],
        d: u16,
        l: u16,
        r: u16,
        op: impl FnOnce(&mut FunctionBuilder, Value, Value) -> Value,
    ) {
        let lv = builder.use_var(regs[l as usize]);
        let rv = builder.use_var(regs[r as usize]);
        let result = op(builder, lv, rv);
        builder.def_var(regs[d as usize], result);
    }

    /// Bridges a block with real arithmetic calls (`jit_real`).
    struct RealRefs {
        store_real: FuncRef,
        /// `xezim_jit_store_real_plain`, for the targets in
        /// `plain_real_targets` (sorted).
        store_real_plain: FuncRef,
        plain_real_targets: Vec<usize>,
        /// Native stores to `plain_real_targets`, when the block allows.
        plain: Option<PlainNative>,
        time_read: FuncRef,
        nba_delayed: FuncRef,
        real_to_int: FuncRef,
        pow: FuncRef,
        nba_typed: FuncRef,
        math: Vec<(crate::compiler::bytecode::RealMathOp, FuncRef)>,
    }

    /// Native stores to the plain `real` targets of one block.
    ///
    /// A store compares and writes `signal_table[id]` in place, through the
    /// table address in the simulator's `JitPlainCtx`, and writes the
    /// inline-bits mirror. Its bookkeeping (dirty list, edge readers and
    /// writers, waiters, VCD, the §9.2 re-scan record) is deferred: a
    /// changed target is appended once to `pending`, in the order of its
    /// first change, and `xezim_jit_flush_plain_real` does the bookkeeping
    /// before the next instruction that could observe it and before the
    /// block returns. That bookkeeping is idempotent for a signal within
    /// one block, so doing it once per changed target leaves the state the
    /// VM leaves; what is not idempotent (a force, a value trace,
    /// value-change callbacks, force-expression epochs) closes the gate.
    struct PlainNative {
        ctx_ptr: u64,
        mirror_ptr: u64,
        /// The canonical header word of each target, in the order of
        /// `RealRefs::plain_real_targets` (`plain_real_header`).
        headers: Vec<u64>,
        flush: FuncRef,
        /// `u32` ids of the changed targets whose bookkeeping is pending.
        pending: StackSlot,
        /// Bit k: target k is in `pending`.
        mask: Variable,
        /// Entries in `pending`.
        count: Variable,
    }

    /// The first eight bytes of the `Value` a store of a real gives a
    /// `real` signal with the declared signedness `signed`: inline, real,
    /// not a fill, 64 bits wide (`Value` is `repr(C)`; tag, flags, width).
    fn plain_real_header(signed: bool) -> u64 {
        let mut v = xezim_core::Value::from_f64(0.0);
        v.is_signed = signed;
        // SAFETY: `Value` is `repr(C)` with a fully initialized 8-byte
        // header (tag, three flag bytes, a u32 width) at offset 0.
        unsafe { std::ptr::read_unaligned(&v as *const xezim_core::Value as *const u64) }
    }

    /// Whether `insn` may observe or extend the bookkeeping a native
    /// plain-real store defers, so the pending entries must be flushed
    /// first. Register arithmetic, branches, signal loads (which read the
    /// table and mirror, both already written), time reads and pure real
    /// bridges do not; a native plain store does its own flushing.
    fn plain_flush_needed(insn: &Insn, real_typed: bool, plain_targets: &[usize]) -> bool {
        use Insn::*;
        if let BlockingAssign(sig, ..) = insn {
            return !(real_typed && plain_targets.binary_search(&(*sig as usize)).is_ok());
        }
        !matches!(
            insn,
            LoadConst(..)
                | LoadSignal(..)
                | LoadSignalSigned(..)
                | LoadSignalBit(..)
                | LoadSignalRange(..)
                | Move(..)
                | MoveResize(..)
                | Add(..)
                | Sub(..)
                | Mul(..)
                | Div(..)
                | Pow(..)
                | BitAnd(..)
                | BitOr(..)
                | BitXor(..)
                | BitXnor(..)
                | BitNot(..)
                | LogAnd(..)
                | LogOr(..)
                | LogNot(..)
                | Negate(..)
                | Eq(..)
                | Neq(..)
                | CaseEq(..)
                | Lt(..)
                | Leq(..)
                | Gt(..)
                | Geq(..)
                | Shl(..)
                | Shr(..)
                | AShr(..)
                | ReduceOr(..)
                | ReduceXor(..)
                | ReduceAnd(..)
                | SetSigned(..)
                | ClearSigned(..)
                | DropXz(..)
                | Resize(..)
                | BitSelect(..)
                | BitSelectConst(..)
                | RangeSelect(..)
                | RangeSelectConst(..)
                | Select(..)
                | Concat(..)
                | Replicate(..)
                | CaseLut(..)
                | BinOpConst(..)
                | BranchIfFalse(..)
                | BranchUnlessZero(..)
                | CmpBranch(..)
                | CmpBranchConst(..)
                | CaseJump(..)
                | Jump(..)
                | Nop
                | RealToInt(..)
                | TimeRead(..)
                | RealMath(..)
        )
    }

    /// Run the deferred bookkeeping of the pending native plain stores, if
    /// any (see `PlainNative`).
    fn emit_plain_flush(
        builder: &mut FunctionBuilder,
        refs: &RealRefs,
        sim_ptr: Value,
        pointer_type: Type,
    ) {
        let Some(pn) = refs.plain.as_ref() else {
            return;
        };
        let n = builder.use_var(pn.count);
        let flush_b = builder.create_block();
        let cont_b = builder.create_block();
        builder.ins().brif(n, flush_b, &[], cont_b, &[]);
        builder.switch_to_block(flush_b);
        let ids = builder.ins().stack_addr(pointer_type, pn.pending, 0);
        let n32 = builder.ins().ireduce(types::I32, n);
        builder.ins().call(pn.flush, &[sim_ptr, ids, n32]);
        let zero = builder.ins().iconst(types::I64, 0);
        builder.def_var(pn.count, zero);
        builder.def_var(pn.mask, zero);
        builder.ins().jump(cont_b, &[]);
        builder.switch_to_block(cont_b);
    }

    /// §6.12, §10.4.1: `sig = bits` for plain real target number `k` of the
    /// block, natively (see `PlainNative`). With the gate open and the
    /// table slot holding the canonical real header, an equal value plane
    /// (and a clear x/z plane) is no change, compared bit for bit, so -0.0
    /// differs from 0.0 and a NaN equals only its own payload; otherwise
    /// the value is written to the slot and the mirror and the target is
    /// queued for bookkeeping. Anything else flushes and takes
    /// `xezim_jit_store_real_plain`, as before.
    fn emit_plain_store(
        builder: &mut FunctionBuilder,
        refs: &RealRefs,
        pn: &PlainNative,
        k: usize,
        sig: u32,
        bits: Value,
        sim_ptr: Value,
        pointer_type: Type,
    ) {
        let fast_b = builder.create_block();
        let cmp_b = builder.create_block();
        let changed_b = builder.create_block();
        let queue_b = builder.create_block();
        let slow_b = builder.create_block();
        let done_b = builder.create_block();
        let ctx = builder.ins().iconst(pointer_type, pn.ctx_ptr as i64);
        let gate = builder.ins().load(
            types::I64,
            MemFlags::trusted(),
            ctx,
            std::mem::offset_of!(super::JitPlainCtx, gate) as i32,
        );
        builder.ins().brif(gate, fast_b, &[], slow_b, &[]);

        builder.switch_to_block(fast_b);
        let table = builder.ins().load(
            pointer_type,
            MemFlags::trusted(),
            ctx,
            std::mem::offset_of!(super::JitPlainCtx, table) as i32,
        );
        let slot_off = (sig as i64) * std::mem::size_of::<xezim_core::Value>() as i64;
        let slot = builder.ins().iadd_imm(table, slot_off);
        let hdr = builder.ins().load(types::I64, MemFlags::trusted(), slot, 0);
        let canon = builder.ins().icmp_imm(IntCC::Equal, hdr, pn.headers[k] as i64);
        builder.ins().brif(canon, cmp_b, &[], slow_b, &[]);

        builder.switch_to_block(cmp_b);
        let vo = xezim_core::Value::INLINE_VAL_OFFSET as i32;
        let xo = xezim_core::Value::INLINE_XZ_OFFSET as i32;
        let old_v = builder.ins().load(types::I64, MemFlags::trusted(), slot, vo);
        let old_x = builder.ins().load(types::I64, MemFlags::trusted(), slot, xo);
        let diff_v = builder.ins().bxor(old_v, bits);
        let diff = builder.ins().bor(diff_v, old_x);
        builder.ins().brif(diff, changed_b, &[], done_b, &[]);

        builder.switch_to_block(changed_b);
        let zero = builder.ins().iconst(types::I64, 0);
        builder.ins().store(MemFlags::trusted(), bits, slot, vo);
        builder.ins().store(MemFlags::trusted(), zero, slot, xo);
        let m = builder
            .ins()
            .iconst(pointer_type, (pn.mirror_ptr + (sig as u64) * 16) as i64);
        builder.ins().store(MemFlags::trusted(), bits, m, 0);
        builder.ins().store(MemFlags::trusted(), zero, m, 8);
        let mask = builder.use_var(pn.mask);
        let queued = builder.ins().band_imm(mask, (1u64 << k) as i64);
        builder.ins().brif(queued, done_b, &[], queue_b, &[]);

        builder.switch_to_block(queue_b);
        let n = builder.use_var(pn.count);
        let ids = builder.ins().stack_addr(pointer_type, pn.pending, 0);
        let off = builder.ins().ishl_imm(n, 2);
        let at = builder.ins().iadd(ids, off);
        let id32 = builder.ins().iconst(types::I32, sig as i64);
        builder.ins().store(MemFlags::trusted(), id32, at, 0);
        let n1 = builder.ins().iadd_imm(n, 1);
        builder.def_var(pn.count, n1);
        let mask1 = builder.ins().bor_imm(mask, (1u64 << k) as i64);
        builder.def_var(pn.mask, mask1);
        builder.ins().jump(done_b, &[]);

        builder.switch_to_block(slow_b);
        emit_plain_flush(builder, refs, sim_ptr, pointer_type);
        let id = builder.ins().iconst(types::I64, sig as i64);
        builder.ins().call(refs.store_real_plain, &[sim_ptr, id, bits]);
        builder.ins().jump(done_b, &[]);

        builder.switch_to_block(done_b);
    }

    /// Register `r` as an `f64`: a real register's value plane
    /// reinterpreted, an integral one converted exactly as `Value::to_f64`
    /// converts an inline value (x/z bits read as 0, a signed value sign
    /// extended from its width).
    fn real_f64(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        rr: &[bool],
        reg_w: &[u32],
        reg_s: &[bool],
        r: u16,
    ) -> Result<Value, ()> {
        let (v, x) = ld2(builder, pointer_type, regs, xz, r);
        if rr.get(r as usize).copied().unwrap_or(false) {
            return Ok(builder.ins().bitcast(types::F64, MemFlags::new(), v));
        }
        let w = reg_w.get(r as usize).copied().unwrap_or(0);
        let signed = reg_s.get(r as usize).copied().unwrap_or(false);
        let nx = builder.ins().bnot(x);
        let mut raw = builder.ins().band(v, nx);
        if (1..64).contains(&w) {
            let m = builder.ins().iconst(types::I64, ((1u64 << w) - 1) as i64);
            raw = builder.ins().band(raw, m);
        }
        if signed {
            if w == 0 {
                return Err(());
            }
            if w < 64 {
                let sh = builder.ins().iconst(types::I64, (64 - w) as i64);
                let up = builder.ins().ishl(raw, sh);
                raw = builder.ins().sshr(up, sh);
            }
            Ok(builder.ins().fcvt_from_sint(types::F64, raw))
        } else {
            Ok(builder.ins().fcvt_from_uint(types::F64, raw))
        }
    }

    /// Write the real `f` into register `d` (value plane = bit pattern).
    fn st_f64(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        d: u16,
        f: Value,
    ) {
        let bits = builder.ins().bitcast(types::I64, MemFlags::new(), f);
        let zero = builder.ins().iconst(types::I64, 0);
        st2(builder, pointer_type, regs, xz, d, bits, zero);
    }

    /// §11.4.4, §11.4.5 on real operands: a determinate 1-bit result
    /// (`Value::less_than` / `is_equal` / `is_not_equal` on `to_f64`), so a
    /// NaN compares as Rust's operators compare it.
    fn emit_real_cmp(
        builder: &mut FunctionBuilder,
        pointer_type: Type,
        regs: &[Variable],
        xz: &[Variable],
        rr: &[bool],
        reg_w: &[u32],
        reg_s: &[bool],
        kind: crate::compiler::bytecode::CmpKind,
        d: u16,
        l: u16,
        r: u16,
    ) -> Result<(), ()> {
        use crate::compiler::bytecode::CmpKind as CK;
        let cc = match kind {
            CK::Eq => FloatCC::Equal,
            CK::Neq => FloatCC::NotEqual,
            CK::Lt => FloatCC::LessThan,
            CK::Leq => FloatCC::LessThanOrEqual,
            CK::Gt => FloatCC::GreaterThan,
            CK::Geq => FloatCC::GreaterThanOrEqual,
            CK::CaseEq => return Err(()),
        };
        let a = real_f64(builder, pointer_type, regs, xz, rr, reg_w, reg_s, l)?;
        let b = real_f64(builder, pointer_type, regs, xz, rr, reg_w, reg_s, r)?;
        let c = builder.ins().fcmp(cc, a, b);
        let v = builder.ins().uextend(types::I64, c);
        let zero = builder.ins().iconst(types::I64, 0);
        st2(builder, pointer_type, regs, xz, d, v, zero);
        Ok(())
    }

    /// The lowering of an instruction `jit_real` flagged, other than the
    /// branches and the delayed assignment (emitted in `codegen_block`).
    /// Each arm computes what the VM's `Value` operation computes when a
    /// real is involved (§6.12, §11.3.1, §20.3, §20.8.2).
    fn emit_real_insn(
        builder: &mut FunctionBuilder,
        insn: &Insn,
        sim_ptr: Value,
        regs: &[Variable],
        xz: &[Variable],
        rr: &[bool],
        reg_w: &[u32],
        reg_s: &[bool],
        refs: &RealRefs,
        pointer_type: Type,
    ) -> Result<(), ()> {
        use crate::compiler::bytecode::{
            BinOpConstKind as K, CmpKind as CK, RealMathOp as M, TimeReadKind,
        };
        use Insn::*;
        let f = |builder: &mut FunctionBuilder, r: u16| {
            real_f64(builder, pointer_type, regs, xz, rr, reg_w, reg_s, r)
        };
        match insn {
            // Bit-pattern copies: the generic lowering moves both planes
            // unchanged, which is exactly a real's value.
            LoadConst(..) | LoadSignal(..) | LoadSignalSigned(..) | Move(..) => return Err(()),
            // `Value::resize(64)` of a real is the value itself; the flags
            // are ignored by every real operation. A narrower `Resize` is
            // the §6.12.2 conversion `jit_real` admitted (`to_int`): the
            // register becomes `Value::from_real_wrapped(f, w)`.
            Resize(x, w) if *w < 64 => {
                let (v, _) = ld2(builder, pointer_type, regs, xz, *x);
                let wc = builder.ins().iconst(types::I32, *w as i64);
                let call = builder.ins().call(refs.real_to_int, &[v, wc]);
                let iv = builder.inst_results(call)[0];
                let zero = builder.ins().iconst(types::I64, 0);
                st2(builder, pointer_type, regs, xz, *x, iv, zero);
            }
            Resize(..) | SetSigned(..) | ClearSigned(..) => {}
            // `real_to_int_reg`: `Value::from_real_wrapped(f, 64)` in place.
            RealToInt(x) => {
                let (v, _) = ld2(builder, pointer_type, regs, xz, *x);
                let wc = builder.ins().iconst(types::I32, 64);
                let call = builder.ins().call(refs.real_to_int, &[v, wc]);
                let iv = builder.inst_results(call)[0];
                let zero = builder.ins().iconst(types::I64, 0);
                st2(builder, pointer_type, regs, xz, *x, iv, zero);
            }
            MoveResize(d, s, 64) => {
                let (v, x) = ld2(builder, pointer_type, regs, xz, *s);
                st2(builder, pointer_type, regs, xz, *d, v, x);
            }
            // `resize_for_assign(w)` of a real: `Value::from_real_wrapped`.
            MoveResize(d, s, w) if *w < 64 && rr.get(*s as usize).copied().unwrap_or(false) => {
                let (v, _) = ld2(builder, pointer_type, regs, xz, *s);
                let wc = builder.ins().iconst(types::I32, *w as i64);
                let call = builder.ins().call(refs.real_to_int, &[v, wc]);
                let iv = builder.inst_results(call)[0];
                let zero = builder.ins().iconst(types::I64, 0);
                st2(builder, pointer_type, regs, xz, *d, iv, zero);
            }
            Pow(d, l, r) => {
                let a = f(builder, *l)?;
                let b = f(builder, *r)?;
                let call = builder.ins().call(refs.pow, &[a, b]);
                let res = builder.inst_results(call)[0];
                st_f64(builder, pointer_type, regs, xz, *d, res);
            }
            NbaAssign(sig, val, width) => {
                let real = rr.get(*val as usize).copied().unwrap_or(false);
                let w = if real { 64 } else { reg_w.get(*val as usize).copied().unwrap_or(0) };
                if w == 0 || w > 64 {
                    return Err(());
                }
                let signed = !real && reg_s.get(*val as usize).copied().unwrap_or(false);
                let ty = ((real as u64) << 40) | ((signed as u64) << 32) | w as u64;
                let (v, x) = ld2(builder, pointer_type, regs, xz, *val);
                let id = builder.ins().iconst(types::I64, *sig as i64);
                let wc = builder.ins().iconst(types::I32, *width as i64);
                let tc = builder.ins().iconst(types::I64, ty as i64);
                builder.ins().call(refs.nba_typed, &[sim_ptr, id, v, x, wc, tc]);
            }
            Negate(d, s) => {
                let a = f(builder, *s)?;
                let r = builder.ins().fneg(a);
                st_f64(builder, pointer_type, regs, xz, *d, r);
            }
            Add(d, l, r) | Sub(d, l, r) | Mul(d, l, r) | Div(d, l, r) => {
                let a = f(builder, *l)?;
                let b = f(builder, *r)?;
                let res = match insn {
                    Add(..) => builder.ins().fadd(a, b),
                    Sub(..) => builder.ins().fsub(a, b),
                    Mul(..) => builder.ins().fmul(a, b),
                    _ => builder.ins().fdiv(a, b),
                };
                st_f64(builder, pointer_type, regs, xz, *d, res);
            }
            BinOpConst(b) => {
                let a = f(builder, b.src)?;
                let k = builder.ins().f64const(b.val.to_f64());
                match b.kind {
                    K::Add | K::Sub | K::Mul => {
                        let res = match b.kind {
                            K::Add => builder.ins().fadd(a, k),
                            K::Sub => builder.ins().fsub(a, k),
                            _ => builder.ins().fmul(a, k),
                        };
                        st_f64(builder, pointer_type, regs, xz, b.dest, res);
                    }
                    K::Eq => {
                        let c = builder.ins().fcmp(FloatCC::Equal, a, k);
                        let v = builder.ins().uextend(types::I64, c);
                        let zero = builder.ins().iconst(types::I64, 0);
                        st2(builder, pointer_type, regs, xz, b.dest, v, zero);
                    }
                    _ => return Err(()),
                }
            }
            Lt(d, l, r) | Leq(d, l, r) | Gt(d, l, r) | Geq(d, l, r) | Eq(d, l, r)
            | Neq(d, l, r) => {
                let kind = match insn {
                    Lt(..) => CK::Lt,
                    Leq(..) => CK::Leq,
                    Gt(..) => CK::Gt,
                    Geq(..) => CK::Geq,
                    Eq(..) => CK::Eq,
                    _ => CK::Neq,
                };
                emit_real_cmp(
                    builder,
                    pointer_type,
                    regs,
                    xz,
                    rr,
                    reg_w,
                    reg_s,
                    kind,
                    *d,
                    *l,
                    *r,
                )?;
            }
            // §11.4.11: a known condition picks an arm; an unknown one gives
            // the arm value when both arms are equal, else 0.0
            // (`Value::merge_unknown` on reals).
            Select(s) => {
                let (cv, cx) = ld2(builder, pointer_type, regs, xz, s.cond);
                let (ct, cf) = truthiness(builder, cv, cx);
                let a = f(builder, s.r#then)?;
                let b = f(builder, s.r#else)?;
                let same = builder.ins().fcmp(FloatCC::Equal, a, b);
                let ai = builder.ins().bitcast(types::I64, MemFlags::new(), a);
                let bi = builder.ins().bitcast(types::I64, MemFlags::new(), b);
                let zero = builder.ins().iconst(types::I64, 0);
                let merged = builder.ins().select(same, ai, zero);
                let on_f = builder.ins().select(cf, bi, merged);
                let out = builder.ins().select(ct, ai, on_f);
                st2(builder, pointer_type, regs, xz, s.dest, out, zero);
            }
            BlockingAssign(sig, val, _) => {
                let a = f(builder, *val)?;
                let bits = builder.ins().bitcast(types::I64, MemFlags::new(), a);
                let plain_k = refs.plain_real_targets.binary_search(&(*sig as usize)).ok();
                if let (Some(k), Some(pn)) = (plain_k, refs.plain.as_ref()) {
                    emit_plain_store(builder, refs, pn, k, *sig, bits, sim_ptr, pointer_type);
                    return Ok(());
                }
                let id = builder.ins().iconst(types::I64, *sig as i64);
                let bridge = if plain_k.is_some() {
                    refs.store_real_plain
                } else {
                    refs.store_real
                };
                builder.ins().call(bridge, &[sim_ptr, id, bits]);
            }
            TimeRead(d, kind) => {
                let k = match kind {
                    TimeReadKind::Time => 0,
                    TimeReadKind::STime => 1,
                    TimeReadKind::RealTime => 2,
                };
                let kc = builder.ins().iconst(types::I32, k);
                let call = builder.ins().call(refs.time_read, &[sim_ptr, kc]);
                let v = builder.inst_results(call)[0];
                let zero = builder.ins().iconst(types::I64, 0);
                st2(builder, pointer_type, regs, xz, *d, v, zero);
            }
            RealMath(d, a, b, op) => {
                // The §20.5 bit conversions and `$rtoi` read raw bits or
                // give an integral result, which this real-typed lowering
                // does not model.
                if !op.result_is_real() || op.reads_bits() {
                    return Err(());
                }
                let x = f(builder, *a)?;
                let res = match op {
                    // IEEE 754 correctly rounded / exact operations: the
                    // instruction computes what `f64::sqrt`/`floor`/`ceil` do.
                    M::Sqrt => builder.ins().sqrt(x),
                    M::Floor => builder.ins().floor(x),
                    M::Ceil => builder.ins().ceil(x),
                    _ => {
                        let y = f(builder, *b)?;
                        let fr = refs.math.iter().find(|(o, _)| o == op).ok_or(())?.1;
                        let call = builder.ins().call(fr, &[x, y]);
                        builder.inst_results(call)[0]
                    }
                };
                st_f64(builder, pointer_type, regs, xz, *d, res);
            }
            _ => return Err(()),
        }
        Ok(())
    }

    /// Diagnostic: name of the first insn `is_supported` rejects, for the
    /// XEZIM_COMB_PATHS coverage report. None = whole stream compilable.
    pub fn first_unsupported(insns: &[Insn]) -> Option<&'static str> {
        insns
            .iter()
            .find(|i| !is_supported(i))
            .map(crate::compiler::bytecode::insn_opcode_name)
    }

    /// Allowlist: MVP coverage. Keep in sync with `emit_insn` +
    /// the CFG-construction code in `codegen_block`.
    fn is_supported(insn: &Insn) -> bool {
        use Insn::*;
        // XEZIM_JIT_DENY=Op1,Op2 — runtime opt-out per opcode name
        // (as printed by `insn_opcode_name`), for bisecting a suspect
        // codegen arm without a rebuild.
        static DENY: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        let deny = DENY.get_or_init(|| {
            std::env::var("XEZIM_JIT_DENY")
                .map(|v| v.split(',').map(|x| x.trim().to_string()).collect())
                .unwrap_or_default()
        });
        if !deny.is_empty()
            && deny
                .iter()
                .any(|d| d == crate::compiler::bytecode::insn_opcode_name(insn))
        {
            return false;
        }
        // A fallback carrying register-backed locals needs the interpreter's
        // register file around the bridge call; native code keeps its
        // registers in stack slots the interpreter cannot see.
        if let StmtFallback(p) = insn {
            if !p.2.is_empty() {
                return false;
            }
        }
        matches!(
            insn,
            LoadConst(..)
                | LoadSignal(..)
                | LoadSignalSigned(..)
                | Move(..)
                | BlockingAssign(..)
                | NbaAssign(..)
                | NbaAssignRange(..)
                | Add(..)
                | Sub(..)
                | Mul(..)
                | BitAnd(..)
                | BitOr(..)
                | BitXor(..)
                | BitXnor(..)
                | BitNot(..)
                | LogAnd(..)
                | LogOr(..)
                | LogNot(..)
                | Negate(..)
                | Eq(..)
                | Neq(..)
                | CaseEq(..)
                | Lt(..)
                | Leq(..)
                | Gt(..)
                | Geq(..)
                | Shl(..)
                | Shr(..)
                | AShr(..)
                | ReduceOr(..)
                | ReduceXor(..)
                | SetSigned(..)
                | DropXz(..)
                | Resize(..)
                | BitSelect(..)
                | BitSelectConst(..)
                | RangeSelect(..)
                | RangeSelectConst(..)
                | LoadArrayElem(..)
                | BranchIfFalse(..)
                | Jump(..)
                | NbaAssignBitDyn(..)
                | NbaAssignRangeDyn(..)
                | BlockingAssignRangeDyn(..)
                | BlockingAssignRange(..)
                | Select(..)
                | BlockingAssignBitDyn(..)
                | LoadSignalBit(..)
                | LoadSignalRange(..)
                | ClearSigned(..)
                | Concat(..)
                | BlockingAssignArray(..)
                | BinOpConst(..)
                | NbaAssignConst(..)
                | NbaAssignArray(..)
                | StmtFallback(..)
                | NbaAssignArrayRead(..)
                | CmpBranch(..)
                | CmpBranchConst(..)
                | MoveResize(..)
                | Replicate(..)
                | CaseLut(..)
                | ReduceAnd(..)
                | BranchUnlessZero(..)
                | BranchIfSignalFalse(..)
                | CaseJump(..)
                | Nop
                // Only through the real-typed lowering (`jit_real`); an
                // integral `Div` has no arm and fails `emit_insn`.
                | Div(..)
                | Pow(..)
                | RealToInt(..)
                | TimeRead(..)
                | RealMath(..)
                | NbaAssignDelayedReg(..)
        )
    }
}
