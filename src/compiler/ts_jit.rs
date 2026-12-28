//! Native code for two-state streams (`XEZIM_TS_JIT=1`, jit feature).
//!
//! A lowered two-state stream (comb entry or edge block) becomes one
//! cranelift function `fn(sim, signal_table_base, map) -> u32` that does what
//! the control executor (`exec_two_state_ctrl`) does, instruction for
//! instruction:
//!
//! - registers are cranelift variables, so values stay in machine registers
//!   across statements, branches and loop back-edges;
//! - signal loads read the documented `Value` layout directly and leave with
//!   1 on a non-inline tag or any x/z bit (the executor's x-read bail);
//!   a division by zero, an out-of-range dynamic bit or a Ctrl-C poll leaves
//!   with 2 (the executor's abort);
//! - side effects call the simulator's own two-state store, NBA, hazard-save
//!   and delayed-NBA helpers, so the bookkeeping is the executor's;
//! - a signal stored (or loaded) earlier in the same straight-line region is
//!   read back from the register that holds it instead of from the table.
//!
//! On a nonzero return the caller restores the hazard saves and runs the
//! stream on the executor, which then takes its own x-plane or four-state
//! path: the native body is an exact fast path of the executor, never a
//! separate semantics.
//!
//! Same-shaped streams share one body (`TsJitModule::compile_batch`): signal
//! ids and `Const` values are taken out of the stream; those equal across
//! the blocks sharing the body stay constants in the code, the others are
//! read from a per-block map (`map[k]`).

#[cfg(feature = "jit")]
pub mod enabled {
    use super::super::bytecode::{RealMathOp, TsDelayNba, TsInsn};
    use super::super::simulator::Simulator;
    use cranelift::codegen::ir::immediates::Ieee64;
    use cranelift::codegen::ir::{
        BlockCall, JumpTableData, MemFlags, StackSlotData, StackSlotKind,
    };
    use cranelift::prelude::*;
    use cranelift_jit::{JITBuilder, JITModule as ClJitModule};
    use cranelift_module::{FuncId, Linkage, Module};
    use xezim_core::hasher::HashMap;
    use xezim_core::value::Value as XValue;

    pub type TsJitFn = unsafe extern "C" fn(sim: *mut u8, table: *const u8, map: *const u64) -> u32;

    // ---- Helpers native code calls (the executor's own store paths). ----

    pub unsafe extern "C" fn xezim_tsjit_store(sim: *mut u8, id: u32, v: u64, mask: u64) {
        unsafe { (*(sim as *mut Simulator)).ts_store(id as usize, v, mask) }
    }
    pub unsafe extern "C" fn xezim_tsjit_range_store(
        sim: *mut u8,
        id: u32,
        v: u64,
        lo: u32,
        hi: u32,
    ) {
        unsafe { (*(sim as *mut Simulator)).ts_range_store(id as usize, v, lo, hi) }
    }
    pub unsafe extern "C" fn xezim_tsjit_store_nba(sim: *mut u8, id: u32, v: u64, w: u32) {
        unsafe { (*(sim as *mut Simulator)).ts_store_nba(id as usize, v, w) }
    }
    pub unsafe extern "C" fn xezim_tsjit_range_store_nba(
        sim: *mut u8,
        id: u32,
        v: u64,
        lo: u32,
        hi: u32,
    ) {
        unsafe { (*(sim as *mut Simulator)).ts_range_store_nba(id as usize, lo, hi, v) }
    }
    pub unsafe extern "C" fn xezim_tsjit_store_xz(sim: *mut u8, id: u32, v: u64, x: u64) {
        unsafe { (*(sim as *mut Simulator)).ts_store_xz(id as usize, v, x) }
    }
    pub unsafe extern "C" fn xezim_tsjit_range_store_xz(
        sim: *mut u8,
        id: u32,
        v: u64,
        x: u64,
        lo: u32,
        hi: u32,
    ) {
        unsafe { (*(sim as *mut Simulator)).ts_range_store_xz(id as usize, v, x, lo, hi) }
    }
    /// `BitStoreDyn` on a destination of at most 64 bits (§11.5.1: an
    /// out-of-range index writes nothing).
    pub unsafe extern "C" fn xezim_tsjit_bit_store_dyn(
        sim: *mut u8,
        id: u32,
        idx: u64,
        bit: u64,
        w: u32,
    ) {
        if idx < w as u64 {
            unsafe {
                (*(sim as *mut Simulator)).ts_range_store(
                    id as usize,
                    bit & 1,
                    idx as u32,
                    idx as u32,
                )
            }
        }
    }
    /// `BitStoreNbaDyn`.
    pub unsafe extern "C" fn xezim_tsjit_bit_store_nba_dyn(
        sim: *mut u8,
        id: u32,
        idx: u64,
        bit: u64,
        w: u32,
    ) {
        if idx < w as u64 {
            unsafe { (*(sim as *mut Simulator)).ts_native_bit_store_nba(id, idx as u32, bit & 1) }
        }
    }
    /// `SaveSig`.
    pub unsafe extern "C" fn xezim_tsjit_save(sim: *mut u8, id: u32) {
        unsafe { (*(sim as *mut Simulator)).ts_native_save(id) }
    }
    /// `DelayNba` with integral value and delay registers.
    pub unsafe extern "C" fn xezim_tsjit_delay_nba(
        sim: *mut u8,
        p: *const TsDelayNba,
        val: u64,
        delay: u64,
    ) -> u32 {
        unsafe { (*(sim as *mut Simulator)).ts_native_delay_nba(&*p, val, delay) }
    }
    /// `FStore`: the executor's real store (change detection, shortreal
    /// rounding).
    pub unsafe extern "C" fn xezim_tsjit_fstore(sim: *mut u8, id: u32, bits: u64) {
        unsafe { (*(sim as *mut Simulator)).ts_store_real(id as usize, bits) }
    }
    /// `FStoreNba`.
    pub unsafe extern "C" fn xezim_tsjit_fstore_nba(sim: *mut u8, id: u32, bits: u64) {
        unsafe { (*(sim as *mut Simulator)).ts_native_fstore_nba(id, bits) }
    }
    /// `RealTime` (`kind` 0) and `TimeInt` (`kind` 1): the VM's time reads
    /// in the executing scope's unit.
    pub unsafe extern "C" fn xezim_tsjit_time(sim: *mut u8, kind: u32) -> u64 {
        unsafe { (*(sim as *mut Simulator)).ts_native_time(kind) }
    }
    /// `FToI` before its mask: `Value::from_real_wrapped`'s bits.
    pub extern "C" fn xezim_tsjit_ftoi(bits: u64) -> u64 {
        super::super::bytecode::ts_real_to_bits(f64::from_bits(bits))
    }
    /// Real math functions and the §20.5 conversions, by index in
    /// `MATH_OPS`, on register bits (`RealMathOp::apply_bits`).
    pub extern "C" fn xezim_tsjit_fmath(op: u32, a: u64, b: u64) -> u64 {
        MATH_OPS[op as usize].apply_bits(a, b)
    }
    const MATH_OPS: [RealMathOp; 28] = {
        use RealMathOp::*;
        [
            Ln,
            Log10,
            Log2,
            Exp,
            Sqrt,
            Floor,
            Ceil,
            Sin,
            Cos,
            Tan,
            Asin,
            Acos,
            Atan,
            Sinh,
            Cosh,
            Tanh,
            Asinh,
            Acosh,
            Atanh,
            Pow,
            Atan2,
            Hypot,
            BitsToReal,
            RealToBits,
            Rtoi,
            Itor,
            ShortRealToBits,
            BitsToShortReal,
        ]
    };

    /// `Fallback`: the statement on the interpreter, in the entry's scope;
    /// nonzero when it finished the simulation.
    pub unsafe extern "C" fn xezim_tsjit_fallback(
        sim: *mut u8,
        st: *const crate::ast::stmt::Statement,
    ) -> u32 {
        unsafe { (*(sim as *mut Simulator)).ts_native_fallback(&*st) }
    }

    /// The executor's back-edge poll: nonzero when Ctrl-C asked the run to
    /// stop.
    pub extern "C" fn xezim_tsjit_poll() -> u32 {
        u32::from(crate::compiler::interrupt::loop_stop_requested())
    }

    /// What native stores read to write a signal in place (filled by the
    /// caller before each native call; a boxed field of the simulator, so
    /// its address, baked into the code, stays put). `gate` is nonzero when
    /// a whole store may write the planes itself and defer the rest of the
    /// executor's store bookkeeping to one pass per changed signal
    /// (`Simulator::ts_native_store_gate`); with `gate` zero every store
    /// calls the executor's store.
    #[repr(C)]
    #[derive(Default, Debug)]
    pub struct TsNativeCtx {
        pub gate: u64,
        /// `signal_signed` (one byte per signal).
        pub signed: u64,
        /// The plane mirror (`[u64; 2]` per signal) and its length; 0 and 0
        /// without one.
        pub mirror: u64,
        pub mirror_len: u64,
        /// `signal_has_xz` and its length.
        pub has_xz: u64,
        pub has_xz_len: u64,
    }

    /// The deferred bookkeeping of in-place stores: `n` changed signals,
    /// in the order each first changed; entry `j` is store slot
    /// `order[j]`, whose signal id and accumulated changed bits are
    /// `ids[k]`, `masks[k]` (cleared here).
    pub unsafe extern "C" fn xezim_tsjit_flush(
        sim: *mut u8,
        order: *const u32,
        ids: *const u64,
        masks: *mut u64,
        n: u64,
    ) {
        unsafe {
            let sim = &mut *(sim as *mut Simulator);
            for j in 0..n as usize {
                let k = *order.add(j) as usize;
                let m = *masks.add(k);
                *masks.add(k) = 0;
                sim.ts_native_note_store(*ids.add(k) as usize, m);
            }
        }
    }

    // ---- Shapes: a stream with its operands taken out. ----

    /// Call `sig` on every signal-id field and `k` on every abstracted
    /// constant (`Const`, `ConstStoreNba`) of `i`; `p` on a `DelayNba`
    /// payload. False for an instruction native code does not handle.
    fn visit_operands(
        i: &mut TsInsn,
        sig: &mut dyn FnMut(&mut u32),
        k: &mut dyn FnMut(&mut u64),
        p: &mut dyn FnMut(&mut Box<TsDelayNba>),
    ) -> bool {
        use TsInsn as T;
        match i {
            T::LoadSig { sig: s, .. }
            | T::SigBit { sig: s, .. }
            | T::SigRange { sig: s, .. }
            | T::LoadSigNot { sig: s, .. }
            | T::SigRangeEqC { sig: s, .. }
            | T::LoadSigLogAnd { sig: s, .. }
            | T::LogAndStore { sig: s, .. }
            | T::AndRangeStore { sig: s, .. }
            | T::SigBitNot { sig: s, .. }
            | T::LoadSigBrNz { sig: s, .. }
            | T::BrFalseLoadSig { sig: s, .. }
            | T::LoadSigLogOr { sig: s, .. }
            | T::LoadSigAnd { sig: s, .. }
            | T::LoadSigRepl { sig: s, .. }
            | T::SigRangeAnd { sig: s, .. }
            | T::SigRangeEq { sig: s, .. }
            | T::LogOrStore { sig: s, .. }
            | T::OrRangeStore { sig: s, .. }
            | T::BitStoreNbaDyn { sig: s, .. }
            | T::BrSigFalse { sig: s, .. }
            | T::Store { sig: s, .. }
            | T::RangeStore { sig: s, .. }
            | T::StoreNba { sig: s, .. }
            | T::RangeStoreNba { sig: s, .. }
            | T::ConstStoreX { sig: s, .. }
            | T::BitStoreDyn { sig: s, .. }
            | T::FStore { sig: s, .. }
            | T::FStoreNba { sig: s, .. }
            | T::SaveSig { sig: s } => sig(s),
            T::RangeStoreX(b) => sig(&mut b.sig),
            T::LoadSig2 { sig1, sig2, .. }
            | T::SigBit2 { sig1, sig2, .. }
            | T::LoadSigSigRange {
                sig: sig1, sig2, ..
            } => {
                sig(sig1);
                sig(sig2);
            }
            T::Const { v, .. } => k(v),
            T::ConstStoreNba { sig: s, v, .. } => {
                sig(s);
                k(v);
            }
            T::DelayNba(b) => {
                let mut s = b.data.signal_id as u32;
                sig(&mut s);
                b.data.signal_id = s as _;
                p(b);
            }
            T::Bit { .. }
            | T::Range { .. }
            | T::Xor { .. }
            | T::And { .. }
            | T::Or { .. }
            | T::Sel { .. }
            | T::Not { .. }
            | T::XorC { .. }
            | T::EqC { .. }
            | T::Add { .. }
            | T::Sub { .. }
            | T::Eq { .. }
            | T::MaskEq { .. }
            | T::Neq { .. }
            | T::LogNotAnd { .. }
            | T::LogNotLogAnd { .. }
            | T::EqBrFalse { .. }
            | T::EqCBrFalse { .. }
            | T::ConstEq { .. }
            | T::AndOr { .. }
            | T::Lt { .. }
            | T::CmpS { .. }
            | T::BitDyn { .. }
            | T::RangeSelW { .. }
            | T::Leq { .. }
            | T::Gt { .. }
            | T::Geq { .. }
            | T::LogNot { .. }
            | T::LogAnd { .. }
            | T::LogOr { .. }
            | T::Concat { .. }
            | T::Concat2 { .. }
            | T::Concat3 { .. }
            | T::Mask { .. }
            | T::BrFalse { .. }
            | T::BrNz { .. }
            | T::Jmp { .. }
            | T::JmpPoll { .. }
            | T::LoopPoll
            | T::CaseJmp { .. }
            | T::CaseMaskJmp { .. }
            | T::RedOr { .. }
            | T::RedAnd { .. }
            | T::RedXor { .. }
            | T::Mod { .. }
            | T::Div { .. }
            | T::Mul { .. }
            | T::Negate { .. }
            | T::AShr { .. }
            | T::AddC { .. }
            | T::Shl { .. }
            | T::Shr { .. }
            | T::Repl { .. }
            | T::DropXz { .. }
            | T::FAdd { .. }
            | T::FSub { .. }
            | T::FMul { .. }
            | T::FDiv { .. }
            | T::FAddC { .. }
            | T::FSubC { .. }
            | T::FMulC { .. }
            | T::FCmp { .. }
            | T::FNeg { .. }
            | T::FNz { .. }
            | T::IToF { .. }
            | T::FToI { .. }
            | T::FMath { .. }
            | T::RealTime { .. }
            | T::TimeInt { .. }
            | T::Abort
            | T::DivS { .. }
            | T::Fallback(..) => {}
            // The element span stays in the stream (and in the sharing key).
            T::ElemLoad(op) | T::ElemStore(op) | T::ElemStoreNba(op) | T::FElemStore(op) => {
                if crate::compiler::simulator::is_packed_id(op.first)
                    || op.hi < op.lo
                    || crate::compiler::simulator::is_packed_id(op.first + (op.hi - op.lo) as usize)
                {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    /// A stream with its operands taken out: `canon` holds operand indices
    /// where the stream held signal ids (one index per distinct signal, so
    /// two fields naming one signal still name one operand) and constants;
    /// `ops` holds the values. `key` is the canonical stream's text, the
    /// sharing key.
    pub struct TsShape {
        pub key: String,
        canon: Vec<TsInsn>,
        num_regs: u32,
        pub ops: Vec<u64>,
    }

    fn shape_of(
        insns: &[TsInsn],
        num_regs: u32,
        payloads: &mut Vec<Box<TsDelayNba>>,
    ) -> Option<TsShape> {
        let mut canon: Vec<TsInsn> = insns.to_vec();
        let mut sigs: Vec<u32> = Vec::new();
        // Constants and `DelayNba` payload addresses, in stream order.
        let mut rest: Vec<u64> = Vec::new();
        let mut pending_payloads: Vec<usize> = Vec::new();
        for i in canon.iter_mut() {
            let rest_cell = std::cell::RefCell::new(&mut rest);
            let ok = visit_operands(
                i,
                &mut |s: &mut u32| {
                    let ix = match sigs.iter().position(|&x| x == *s) {
                        Some(ix) => ix,
                        None => {
                            sigs.push(*s);
                            sigs.len() - 1
                        }
                    };
                    *s = ix as u32;
                },
                &mut |v: &mut u64| {
                    let mut r = rest_cell.borrow_mut();
                    r.push(*v);
                    *v = (r.len() - 1) as u64;
                },
                &mut |b: &mut Box<TsDelayNba>| {
                    // The payload (with the instance's signal id) is owned
                    // by the module and handed to the helper by address, a
                    // per-block operand like a constant; the canonical
                    // payload names that operand in `delay_span.0`.
                    let mut r = rest_cell.borrow_mut();
                    r.push(0);
                    pending_payloads.push(r.len() - 1);
                    b.data.delay_span = ((r.len() - 1) as u32, 0);
                },
            );
            if !ok {
                return None;
            }
        }
        let mut pi = 0usize;
        for i in insns.iter() {
            if let TsInsn::DelayNba(b) = i {
                let own = b.clone();
                rest[pending_payloads[pi]] = &*own as *const TsDelayNba as u64;
                payloads.push(own);
                pi += 1;
            }
        }
        // Operands: the distinct signals, then the constants and payload
        // addresses; canonical constant fields name `nsig + their index`.
        let nsig = sigs.len();
        for i in canon.iter_mut() {
            visit_operands(
                i,
                &mut |_s: &mut u32| {},
                &mut |v: &mut u64| *v += nsig as u64,
                &mut |b: &mut Box<TsDelayNba>| b.data.delay_span.0 += nsig as u32,
            );
        }
        let mut ops: Vec<u64> = sigs.iter().map(|&s| s as u64).collect();
        ops.extend(rest);
        let key = format!("{nsig}|{num_regs}|{canon:?}");
        Some(TsShape {
            key,
            canon,
            num_regs,
            ops,
        })
    }

    /// How a body gets operand `p`: a constant in the code, or `map[slot]`.
    #[derive(Clone, Copy)]
    enum Opnd {
        Baked(u64),
        Mapped(u32),
    }

    struct Body {
        /// Operand indices read from the map, in map order.
        mapped: Vec<usize>,
        /// The baked values (meaningful at the unmapped indices).
        baked: Vec<u64>,
        fid: FuncId,
        f: Option<TsJitFn>,
    }

    struct Member {
        tag: u32,
        ops: Vec<u64>,
    }

    struct ShapeGroup {
        canon: Vec<TsInsn>,
        num_regs: u32,
        bodies: Vec<Body>,
        members: Vec<Member>,
        failed: bool,
    }

    pub struct TsJitModule {
        module: ClJitModule,
        next_id: u64,
        /// Bodies compiled.
        pub compiled: u64,
        /// Streams native code does not handle.
        pub rejected: u64,
        /// Blocks given a native body (one body can serve many).
        pub blocks: u64,
        pub code_bytes: u64,
        share: bool,
        groups: HashMap<String, ShapeGroup>,
        /// `DelayNba` payloads native code points at; never dropped while
        /// the module lives.
        payloads: Vec<Box<TsDelayNba>>,
        /// Address of the simulator's `TsNativeCtx`.
        ctx: u64,
    }

    impl TsJitModule {
        pub fn new(ctx: *const TsNativeCtx) -> Option<Self> {
            if !XValue::inline_layout_ok() {
                eprintln!("[TS-JIT] Value layout probe failed; native two-state path disabled");
                return None;
            }
            let isa_builder = cranelift_native::builder().ok()?;
            let mut flag_builder = settings::builder();
            // The egraph pass ("speed") doubled compile time without a
            // measurable gain on these bodies (straight register code
            // between calls).
            let _ = flag_builder.set("opt_level", "none");
            // The IR is generated, not written: skip the verifier pass.
            let _ = flag_builder.set("enable_verifier", "false");
            let isa = isa_builder
                .finish(settings::Flags::new(flag_builder))
                .ok()?;
            let mut builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
            // One reserved region for all streams: the default provider
            // starts a fresh page-sized mapping after every finalize.
            let reserve: usize = std::env::var("XEZIM_TS_JIT_RESERVE_MB")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(256)
                << 20;
            match cranelift_jit::ArenaMemoryProvider::new_with_size(reserve) {
                Ok(p) => {
                    builder.memory_provider(Box::new(p));
                }
                Err(e) => {
                    eprintln!(
                        "[TS-JIT] arena reserve failed ({e}); native two-state path disabled"
                    );
                    return None;
                }
            }
            for (name, ptr) in [
                ("xezim_tsjit_store", xezim_tsjit_store as *const u8),
                (
                    "xezim_tsjit_range_store",
                    xezim_tsjit_range_store as *const u8,
                ),
                ("xezim_tsjit_store_nba", xezim_tsjit_store_nba as *const u8),
                (
                    "xezim_tsjit_range_store_nba",
                    xezim_tsjit_range_store_nba as *const u8,
                ),
                ("xezim_tsjit_store_xz", xezim_tsjit_store_xz as *const u8),
                (
                    "xezim_tsjit_range_store_xz",
                    xezim_tsjit_range_store_xz as *const u8,
                ),
                (
                    "xezim_tsjit_bit_store_dyn",
                    xezim_tsjit_bit_store_dyn as *const u8,
                ),
                (
                    "xezim_tsjit_bit_store_nba_dyn",
                    xezim_tsjit_bit_store_nba_dyn as *const u8,
                ),
                ("xezim_tsjit_save", xezim_tsjit_save as *const u8),
                ("xezim_tsjit_delay_nba", xezim_tsjit_delay_nba as *const u8),
                ("xezim_tsjit_poll", xezim_tsjit_poll as *const u8),
                ("xezim_tsjit_fstore", xezim_tsjit_fstore as *const u8),
                (
                    "xezim_tsjit_fstore_nba",
                    xezim_tsjit_fstore_nba as *const u8,
                ),
                ("xezim_tsjit_time", xezim_tsjit_time as *const u8),
                ("xezim_tsjit_ftoi", xezim_tsjit_ftoi as *const u8),
                ("xezim_tsjit_fmath", xezim_tsjit_fmath as *const u8),
                ("xezim_tsjit_fallback", xezim_tsjit_fallback as *const u8),
                ("xezim_tsjit_flush", xezim_tsjit_flush as *const u8),
            ] {
                builder.symbol(name, ptr);
            }
            Some(Self {
                module: ClJitModule::new(builder),
                next_id: 0,
                compiled: 0,
                rejected: 0,
                blocks: 0,
                code_bytes: 0,
                share: std::env::var("XEZIM_TS_JIT_SHARE").as_deref() != Ok("0"),
                groups: HashMap::default(),
                payloads: Vec::new(),
                ctx: ctx as u64,
            })
        }

        /// Number of distinct bodies serving more than one block.
        pub fn shared_bodies(&self) -> (u64, u64) {
            let mut bodies = 0u64;
            let mut members = 0u64;
            for g in self.groups.values() {
                if g.members.len() > 1 {
                    bodies += g.bodies.len() as u64;
                    members += g.members.len() as u64;
                }
            }
            (bodies, members)
        }

        /// Compile a batch of streams `(tag, insns, num_regs)`. Returns the
        /// native body and map of every block whose body is new or changed:
        /// the batch's blocks, and earlier blocks of a shape whose body this
        /// batch generalized. Tags the module refused come back in the
        /// second list.
        pub fn compile_batch(
            &mut self,
            items: &[(u32, &[TsInsn], u32)],
        ) -> (Vec<(u32, TsJitFn, Vec<u64>)>, Vec<u32>) {
            let mut refused: Vec<u32> = Vec::new();
            let mut touched: Vec<String> = Vec::new();
            let mut pending: Vec<(String, Vec<u64>, u32)> = Vec::new();
            for &(tag, insns, num_regs) in items {
                let Some(shape) = shape_of(insns, num_regs, &mut self.payloads) else {
                    self.rejected += 1;
                    refused.push(tag);
                    continue;
                };
                let key = if self.share {
                    shape.key
                } else {
                    format!("{tag}#{}", shape.key)
                };
                let g = self
                    .groups
                    .entry(key.clone())
                    .or_insert_with(|| ShapeGroup {
                        canon: shape.canon,
                        num_regs: shape.num_regs,
                        bodies: Vec::new(),
                        members: Vec::new(),
                        failed: false,
                    });
                if g.failed {
                    refused.push(tag);
                    continue;
                }
                if !touched.contains(&key) {
                    touched.push(key.clone());
                }
                pending.push((key, shape.ops, tag));
            }
            // Assign each new block a body: an existing one whose baked
            // operands match, else a new body general enough for every
            // member of its shape.
            let mut out_members: Vec<(String, usize)> = Vec::new();
            let mut need_new: Vec<String> = Vec::new();
            for (key, ops, tag) in pending {
                let g = self.groups.get_mut(&key).unwrap();
                let fits = g.bodies.iter().rposition(|b| {
                    b.f.is_some()
                        && ops
                            .iter()
                            .enumerate()
                            .all(|(p, v)| b.mapped.contains(&p) || b.baked[p] == *v)
                });
                g.members.push(Member { tag, ops });
                let mi = g.members.len() - 1;
                out_members.push((key.clone(), mi));
                if fits.is_none() && !need_new.contains(&key) {
                    need_new.push(key.clone());
                }
            }
            let mut new_bodies: Vec<(String, usize)> = Vec::new();
            for key in &need_new {
                let g = self.groups.get_mut(key).unwrap();
                let rep = g.members[0].ops.clone();
                let mapped: Vec<usize> = (0..rep.len())
                    .filter(|&p| g.members.iter().any(|m| m.ops[p] != rep[p]))
                    .collect();
                let opk: Vec<Opnd> = (0..rep.len())
                    .map(|p| match mapped.iter().position(|&q| q == p) {
                        Some(slot) => Opnd::Mapped(slot as u32),
                        None => Opnd::Baked(rep[p]),
                    })
                    .collect();
                let canon = std::mem::take(&mut g.canon);
                let num_regs = g.num_regs;
                let r = self.codegen(&canon, num_regs, &opk);
                let g = self.groups.get_mut(key).unwrap();
                g.canon = canon;
                match r {
                    Ok(fid) => {
                        self.compiled += 1;
                        g.bodies.push(Body {
                            mapped,
                            baked: rep,
                            fid,
                            f: None,
                        });
                        new_bodies.push((key.clone(), g.bodies.len() - 1));
                    }
                    Err(()) => {
                        self.rejected += 1;
                        g.failed = true;
                        for m in &g.members {
                            refused.push(m.tag);
                        }
                    }
                }
            }
            if !new_bodies.is_empty() {
                if self.module.finalize_definitions().is_err() {
                    for (key, _) in &new_bodies {
                        if let Some(g) = self.groups.get_mut(key) {
                            g.failed = true;
                            g.bodies.retain(|b| b.f.is_some());
                            for m in &g.members {
                                refused.push(m.tag);
                            }
                        }
                    }
                    return (Vec::new(), refused);
                }
                for (key, bi) in &new_bodies {
                    let g = self.groups.get_mut(key).unwrap();
                    let code = self.module.get_finalized_function(g.bodies[*bi].fid);
                    g.bodies[*bi].f =
                        Some(unsafe { std::mem::transmute::<*const u8, TsJitFn>(code) });
                }
            }
            // Re-point: every member of a shape with a new body takes the
            // newest body that fits it (the new one fits all); the batch's
            // other blocks take their fitting body.
            let mut out: Vec<(u32, TsJitFn, Vec<u64>)> = Vec::new();
            let emit = |g: &ShapeGroup, m: &Member, out: &mut Vec<(u32, TsJitFn, Vec<u64>)>| {
                if let Some(b) = g.bodies.iter().rev().find(|b| {
                    b.f.is_some()
                        && m.ops
                            .iter()
                            .enumerate()
                            .all(|(p, v)| b.mapped.contains(&p) || b.baked[p] == *v)
                }) {
                    let map: Vec<u64> = b.mapped.iter().map(|&p| m.ops[p]).collect();
                    out.push((m.tag, b.f.unwrap(), map));
                }
            };
            let renewed: Vec<&String> = new_bodies.iter().map(|(k, _)| k).collect();
            for key in &touched {
                let Some(g) = self.groups.get(key) else {
                    continue;
                };
                if g.failed {
                    continue;
                }
                if renewed.contains(&key) {
                    for m in &g.members {
                        emit(g, m, &mut out);
                    }
                } else {
                    for (k2, mi) in &out_members {
                        if k2 == key {
                            emit(g, &g.members[*mi], &mut out);
                        }
                    }
                }
            }
            self.blocks = self
                .groups
                .values()
                .filter(|g| !g.failed)
                .map(|g| g.members.len() as u64)
                .sum();
            (out, refused)
        }

        fn codegen(&mut self, insns: &[TsInsn], num_regs: u32, opk: &[Opnd]) -> Result<FuncId, ()> {
            use TsInsn as T;
            let ptr_t = self.module.target_config().pointer_type();
            let i32t = types::I32;
            let i64t = types::I64;
            let mk_sig = |m: &ClJitModule, params: &[Type], ret: Option<Type>| {
                let mut s = m.make_signature();
                for &p in params {
                    s.params.push(AbiParam::new(p));
                }
                if let Some(r) = ret {
                    s.returns.push(AbiParam::new(r));
                }
                s
            };
            let decl = |m: &mut ClJitModule, name: &str, s: &cranelift::codegen::ir::Signature| {
                m.declare_function(name, Linkage::Import, s).map_err(|_| ())
            };
            let s_store = mk_sig(&self.module, &[ptr_t, i32t, i64t, i64t], None);
            let s_range = mk_sig(&self.module, &[ptr_t, i32t, i64t, i32t, i32t], None);
            let s_nba = mk_sig(&self.module, &[ptr_t, i32t, i64t, i32t], None);
            let s_rxz = mk_sig(&self.module, &[ptr_t, i32t, i64t, i64t, i32t, i32t], None);
            let s_bit = mk_sig(&self.module, &[ptr_t, i32t, i64t, i64t, i32t], None);
            let s_save = mk_sig(&self.module, &[ptr_t, i32t], None);
            let s_dnba = mk_sig(&self.module, &[ptr_t, ptr_t, i64t, i64t], Some(i32t));
            let s_poll = mk_sig(&self.module, &[], Some(i32t));
            let f_store = decl(&mut self.module, "xezim_tsjit_store", &s_store)?;
            let f_range = decl(&mut self.module, "xezim_tsjit_range_store", &s_range)?;
            let f_nba = decl(&mut self.module, "xezim_tsjit_store_nba", &s_nba)?;
            let f_rnba = decl(&mut self.module, "xezim_tsjit_range_store_nba", &s_range)?;
            let f_sxz = decl(&mut self.module, "xezim_tsjit_store_xz", &s_store)?;
            let f_rxz = decl(&mut self.module, "xezim_tsjit_range_store_xz", &s_rxz)?;
            let f_bit = decl(&mut self.module, "xezim_tsjit_bit_store_dyn", &s_bit)?;
            let f_bitn = decl(&mut self.module, "xezim_tsjit_bit_store_nba_dyn", &s_bit)?;
            let f_save = decl(&mut self.module, "xezim_tsjit_save", &s_save)?;
            let f_dnba = decl(&mut self.module, "xezim_tsjit_delay_nba", &s_dnba)?;
            let f_poll = decl(&mut self.module, "xezim_tsjit_poll", &s_poll)?;
            let s_fst = mk_sig(&self.module, &[ptr_t, i32t, i64t], None);
            let s_time = mk_sig(&self.module, &[ptr_t, i32t], Some(i64t));
            let s_ftoi = mk_sig(&self.module, &[i64t], Some(i64t));
            let s_fmath = mk_sig(&self.module, &[i32t, i64t, i64t], Some(i64t));
            let f_fst = decl(&mut self.module, "xezim_tsjit_fstore", &s_fst)?;
            let f_fstn = decl(&mut self.module, "xezim_tsjit_fstore_nba", &s_fst)?;
            let f_time = decl(&mut self.module, "xezim_tsjit_time", &s_time)?;
            let f_ftoi = decl(&mut self.module, "xezim_tsjit_ftoi", &s_ftoi)?;
            let f_fmath = decl(&mut self.module, "xezim_tsjit_fmath", &s_fmath)?;
            let s_fb = mk_sig(&self.module, &[ptr_t, ptr_t], Some(i32t));
            let f_fb = decl(&mut self.module, "xezim_tsjit_fallback", &s_fb)?;
            let s_flush = mk_sig(&self.module, &[ptr_t, ptr_t, ptr_t, ptr_t, i64t], None);
            let f_flush = decl(&mut self.module, "xezim_tsjit_flush", &s_flush)?;

            let n = insns.len();
            // Branch targets and the instruction after each branch start a
            // block; index `n` is the exit.
            let mut label = vec![false; n + 1];
            label[n] = true;
            {
                let mark = |t: u32, label: &mut Vec<bool>| -> Result<(), ()> {
                    if t as usize > n {
                        return Err(());
                    }
                    label[t as usize] = true;
                    Ok(())
                };
                for (i, insn) in insns.iter().enumerate() {
                    match insn {
                        T::BitStoreDyn { w, .. } if *w > 64 => return Err(()),
                        T::BrSigFalse { bit, .. } if *bit != u32::MAX && *bit >= 64 => {
                            return Err(());
                        }
                        _ => {}
                    }
                    match insn {
                        T::BrSigFalse { t, .. }
                        | T::BrFalse { t, .. }
                        | T::BrNz { t, .. }
                        | T::Jmp { t }
                        | T::JmpPoll { t }
                        | T::LoadSigBrNz { t, .. }
                        | T::BrFalseLoadSig { t, .. }
                        | T::EqBrFalse { t, .. }
                        | T::EqCBrFalse { t, .. } => {
                            mark(*t, &mut label)?;
                            label[i + 1] = true;
                        }
                        T::CaseJmp { cj, .. } => {
                            if cj.table.len() > 4096 {
                                return Err(());
                            }
                            for &t in cj.table.iter() {
                                mark(t, &mut label)?;
                            }
                            mark(cj.default, &mut label)?;
                            label[i + 1] = true;
                        }
                        T::CaseMaskJmp { mj, .. } => {
                            if mj.mj.table.len() > 4096
                                || (mj.wmask as u128 + 1) != mj.mj.table.len() as u128
                            {
                                return Err(());
                            }
                            for &t in mj.mj.table.iter() {
                                mark(t, &mut label)?;
                            }
                            label[i + 1] = true;
                        }
                        _ => {}
                    }
                }
            }

            let mut ctx = self.module.make_context();
            ctx.func.signature.params.push(AbiParam::new(ptr_t));
            ctx.func.signature.params.push(AbiParam::new(ptr_t));
            ctx.func.signature.params.push(AbiParam::new(ptr_t));
            ctx.func.signature.returns.push(AbiParam::new(i32t));
            let mut fbc = FunctionBuilderContext::new();
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
            let r_store = self.module.declare_func_in_func(f_store, b.func);
            let r_range = self.module.declare_func_in_func(f_range, b.func);
            let r_nba = self.module.declare_func_in_func(f_nba, b.func);
            let r_rnba = self.module.declare_func_in_func(f_rnba, b.func);
            let r_sxz = self.module.declare_func_in_func(f_sxz, b.func);
            let r_rxz = self.module.declare_func_in_func(f_rxz, b.func);
            let r_bit = self.module.declare_func_in_func(f_bit, b.func);
            let r_bitn = self.module.declare_func_in_func(f_bitn, b.func);
            let r_save = self.module.declare_func_in_func(f_save, b.func);
            let r_dnba = self.module.declare_func_in_func(f_dnba, b.func);
            let r_poll = self.module.declare_func_in_func(f_poll, b.func);
            let r_fst = self.module.declare_func_in_func(f_fst, b.func);
            let r_fstn = self.module.declare_func_in_func(f_fstn, b.func);
            let r_time = self.module.declare_func_in_func(f_time, b.func);
            let r_ftoi = self.module.declare_func_in_func(f_ftoi, b.func);
            let r_fmath = self.module.declare_func_in_func(f_fmath, b.func);
            let r_fb = self.module.declare_func_in_func(f_fb, b.func);
            let r_flush = self.module.declare_func_in_func(f_flush, b.func);

            let entry = b.create_block();
            let bail_x = b.create_block();
            let bail_abort = b.create_block();
            let blocks: Vec<Option<Block>> = label
                .iter()
                .map(|&l| if l { Some(b.create_block()) } else { None })
                .collect();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let sim = b.block_params(entry)[0];
            let table = b.block_params(entry)[1];
            let map = b.block_params(entry)[2];
            let flags = MemFlags::trusted();
            let nr = num_regs as usize;
            let vars: Vec<Variable> = (0..nr).map(|_| b.declare_var(i64t)).collect();
            {
                let zero = b.ins().iconst(i64t, 0);
                for &v in &vars {
                    b.def_var(v, zero);
                }
            }
            // Signal values known in the current straight-line region, by
            // operand index (cleared at every label).
            let mut known: HashMap<u32, Value> = HashMap::default();
            // The x/z test of the signal loads since the last check: one
            // branch before the next side effect, branch or label instead of
            // one per load (nothing in between has an effect).
            let mut pend_bad: Option<Value> = None;
            macro_rules! check {
                () => {{
                    if let Some(p) = pend_bad.take() {
                        let ok = b.create_block();
                        b.ins().brif(p, bail_x, &[], ok, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                    }
                }};
            }

            // In-place whole stores (`TsNativeCtx`): one slot per stored
            // signal operand, holding its id and the bits changed since the
            // last flush; `order` lists the slots in first-change order.
            let mut store_slot: HashMap<u32, u32> = HashMap::default();
            for insn in insns {
                if let T::Store { sig, .. }
                | T::FStore { sig, .. }
                | T::LogAndStore { sig, .. }
                | T::LogOrStore { sig, .. } = insn
                {
                    let k = store_slot.len() as u32;
                    store_slot.entry(*sig).or_insert(k);
                }
            }
            // Dense arrays stored at a run-time index: one slot per element
            // (small arrays only; larger ones store through the executor).
            let mut arr_slot: HashMap<(usize, i64), u32> = HashMap::default();
            let mut nslots = store_slot.len() as u32;
            for insn in insns {
                if let T::ElemStore(op) | T::FElemStore(op) = insn {
                    let len = (op.hi - op.lo + 1) as u32;
                    if len <= 64 && !arr_slot.contains_key(&(op.first, op.lo)) {
                        arr_slot.insert((op.first, op.lo), nslots);
                        nslots += len;
                    }
                }
            }
            let nk = nslots;
            let mk_slot = |b: &mut FunctionBuilder, bytes: u32| {
                b.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    bytes.max(8),
                    3,
                ))
            };
            let ss_mask = mk_slot(&mut b, 8 * nk);
            let ss_ids = mk_slot(&mut b, 8 * nk);
            let ss_order = mk_slot(&mut b, 4 * (nk + 1));
            let ss_dummy = mk_slot(&mut b, 16);
            let nvar = b.declare_var(i64t);
            let zero64 = b.ins().iconst(i64t, 0);
            b.def_var(nvar, zero64);
            let (c_gate, c_signed, c_mir, c_mir_len, c_hx, c_hx_len) = if nk > 0 {
                let cp = b.ins().iconst(ptr_t, self.ctx as i64);
                let ld = |b: &mut FunctionBuilder, off: i32| b.ins().load(i64t, flags, cp, off);
                let v = (
                    ld(&mut b, 0),
                    ld(&mut b, 8),
                    ld(&mut b, 16),
                    ld(&mut b, 24),
                    ld(&mut b, 32),
                    ld(&mut b, 40),
                );
                for k in 0..nk {
                    b.ins().stack_store(zero64, ss_mask, (k * 8) as i32);
                }
                v
            } else {
                (zero64, zero64, zero64, zero64, zero64, zero64)
            };
            // Deferred bookkeeping now (before an exit, a bail, or a call
            // that could observe it).
            macro_rules! flush {
                () => {{
                    if nk > 0 {
                        let nv = b.use_var(nvar);
                        let do_b = b.create_block();
                        let cont = b.create_block();
                        b.ins().brif(nv, do_b, &[], cont, &[]);
                        b.switch_to_block(do_b);
                        b.seal_block(do_b);
                        let op = b.ins().stack_addr(ptr_t, ss_order, 0);
                        let ip = b.ins().stack_addr(ptr_t, ss_ids, 0);
                        let mp = b.ins().stack_addr(ptr_t, ss_mask, 0);
                        b.ins().call(r_flush, &[sim, op, ip, mp, nv]);
                        let z = b.ins().iconst(i64t, 0);
                        b.def_var(nvar, z);
                        b.ins().jump(cont, &[]);
                        b.switch_to_block(cont);
                        b.seal_block(cont);
                    }
                }};
            }
            // Note a store of slot `kv` (i64) to signal `idv` that changed
            // bits `delta` (0: unchanged), branch-free: the slot joins the
            // order list on its first change.
            macro_rules! record {
                ($kv:expr, $idv:expr, $delta:expr) => {{
                    let kv = $kv;
                    let delta = $delta;
                    let off = b.ins().imul_imm(kv, 8);
                    let mb = b.ins().stack_addr(ptr_t, ss_mask, 0);
                    let ma = b.ins().iadd(mb, off);
                    let m_old = b.ins().load(i64t, flags, ma, 0);
                    let was0 = b.ins().icmp_imm(IntCC::Equal, m_old, 0);
                    let now = b.ins().icmp_imm(IntCC::NotEqual, delta, 0);
                    let first = b.ins().band(was0, now);
                    let first64 = b.ins().uextend(i64t, first);
                    let nv = b.use_var(nvar);
                    let oa = b.ins().stack_addr(ptr_t, ss_order, 0);
                    let o4 = b.ins().imul_imm(nv, 4);
                    let at = b.ins().iadd(oa, o4);
                    let kc = b.ins().ireduce(i32t, kv);
                    b.ins().store(flags, kc, at, 0);
                    let n1 = b.ins().iadd(nv, first64);
                    b.def_var(nvar, n1);
                    let ib = b.ins().stack_addr(ptr_t, ss_ids, 0);
                    let ia = b.ins().iadd(ib, off);
                    b.ins().store(flags, $idv, ia, 0);
                    let m_new = b.ins().bor(m_old, delta);
                    b.ins().store(flags, m_new, ma, 0);
                }};
            }
            // `sync_mirror` of signal `idv` holding `v` with no x bits,
            // branch-free (an id past the mirror writes a scratch slot).
            macro_rules! mirror_write {
                ($idv:expr, $v:expr) => {{
                    let idv = $idv;
                    let dummy = b.ins().stack_addr(ptr_t, ss_dummy, 0);
                    let inm = b.ins().icmp(IntCC::UnsignedLessThan, idv, c_mir_len);
                    let o = b.ins().imul_imm(idv, 16);
                    let ra = b.ins().iadd(c_mir, o);
                    let a = b.ins().select(inm, ra, dummy);
                    let z = b.ins().iconst(i64t, 0);
                    b.ins().store(flags, $v, a, 0);
                    b.ins().store(flags, z, a, 8);
                    let inh0 = b.ins().icmp(IntCC::UnsignedLessThan, idv, c_hx_len);
                    let inh = b.ins().band(inm, inh0);
                    let rh = b.ins().iadd(c_hx, idv);
                    let ha = b.ins().select(inh, rh, dummy);
                    let z8 = b.ins().iconst(types::I8, 0);
                    b.ins().store(flags, z8, ha, 0);
                }};
            }

            macro_rules! reg {
                ($r:expr) => {{
                    let i = $r as usize;
                    if i >= nr {
                        return Err(());
                    }
                    b.use_var(vars[i])
                }};
            }
            macro_rules! set {
                ($r:expr, $v:expr) => {{
                    let i = $r as usize;
                    if i >= nr {
                        return Err(());
                    }
                    let __v = $v;
                    b.def_var(vars[i], __v);
                }};
            }
            macro_rules! opnd {
                ($o:expr) => {{
                    let o = $o as usize;
                    match opk.get(o).copied() {
                        Some(Opnd::Baked(v)) => b.ins().iconst(i64t, v as i64),
                        Some(Opnd::Mapped(slot)) => {
                            b.ins().load(i64t, flags, map, (slot as i32) * 8)
                        }
                        None => return Err(()),
                    }
                }};
            }
            macro_rules! sig_id {
                ($o:expr) => {{
                    let o = $o as usize;
                    match opk.get(o).copied() {
                        Some(Opnd::Baked(v)) => b.ins().iconst(i32t, v as u32 as i64),
                        Some(Opnd::Mapped(slot)) => {
                            b.ins().load(i32t, flags, map, (slot as i32) * 8)
                        }
                        None => return Err(()),
                    }
                }};
            }
            macro_rules! sig_base {
                ($o:expr) => {{
                    let o = $o as usize;
                    let sz = std::mem::size_of::<XValue>() as i64;
                    match opk.get(o).copied() {
                        Some(Opnd::Baked(v)) => b.ins().iadd_imm(table, (v as i64) * sz),
                        Some(Opnd::Mapped(slot)) => {
                            let id = b.ins().load(i64t, flags, map, (slot as i32) * 8);
                            let off = b.ins().imul_imm(id, sz);
                            b.ins().iadd(table, off)
                        }
                        None => return Err(()),
                    }
                }};
            }
            // Whole-signal value, x-free (else the x-read bail).
            macro_rules! load_sig {
                ($o:expr) => {{
                    let o = $o as u32;
                    if let Some(v) = known.get(&o) {
                        *v
                    } else {
                        let base = sig_base!(o);
                        let tag =
                            b.ins()
                                .load(types::I8, flags, base, XValue::INLINE_TAG_OFFSET as i32);
                        let tag64 = b.ins().uextend(i64t, tag);
                        let x = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_XZ_OFFSET as i32);
                        let bad = b.ins().bor(tag64, x);
                        pend_bad = Some(match pend_bad {
                            Some(p) => b.ins().bor(p, bad),
                            None => bad,
                        });
                        let v = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_VAL_OFFSET as i32);
                        known.insert(o, v);
                        v
                    }
                }};
            }
            // A whole integral store (`ts_store`) of `v` to the signal at
            // `base` (id `id`, i32) through store slot `kv` (i64): in place
            // when the gate is open and the stored value is inline, else the
            // executor's store. `None` slot: always the executor's store.
            macro_rules! store_int {
                ($base:expr, $id:expr, $kv:expr, $v:expr, $mask:expr) => {{
                    let id = $id;
                    let v = $v;
                    let mask: u64 = $mask;
                    let kv: Option<Value> = $kv;
                    if let Some(kv) = kv {
                        let base = $base;
                        let fast = b.create_block();
                        let slow = b.create_block();
                        let done = b.create_block();
                        let tag =
                            b.ins()
                                .load(types::I8, flags, base, XValue::INLINE_TAG_OFFSET as i32);
                        let t_ok = b.ins().icmp_imm(IntCC::Equal, tag, 0);
                        let g_ok = b.ins().icmp_imm(IntCC::NotEqual, c_gate, 0);
                        let ok = b.ins().band(t_ok, g_ok);
                        b.ins().brif(ok, fast, &[], slow, &[]);
                        b.switch_to_block(fast);
                        b.seal_block(fast);
                        let dv = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_VAL_OFFSET as i32);
                        let dx = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_XZ_OFFSET as i32);
                        let dvm = b.ins().band_imm(dv, mask as i64);
                        let dxm = b.ins().band_imm(dx, mask as i64);
                        let ne1 = b.ins().icmp(IntCC::NotEqual, v, dvm);
                        let ne2 = b.ins().icmp_imm(IntCC::NotEqual, dxm, 0);
                        let ch = b.ins().bor(ne1, ne2);
                        // `ts_store`: a changed value replaces both planes
                        // (bits `(v ^ old) | old_x` changed); an unchanged
                        // one is written back as it was.
                        let x1 = b.ins().bxor(v, dv);
                        let ch_bits = b.ins().bor(x1, dx);
                        let z = b.ins().iconst(i64t, 0);
                        let changed = b.ins().select(ch, ch_bits, z);
                        let nv = b.ins().select(ch, v, dv);
                        let nx = b.ins().select(ch, z, dx);
                        b.ins()
                            .store(flags, nv, base, XValue::INLINE_VAL_OFFSET as i32);
                        b.ins()
                            .store(flags, nx, base, XValue::INLINE_XZ_OFFSET as i32);
                        let idv = b.ins().uextend(i64t, id);
                        // Only a changed value reaches the mirror (an
                        // unchanged one is already there).
                        let mid = b.ins().select(ch, idv, c_mir_len);
                        mirror_write!(mid, v);
                        record!(kv, idv, changed);
                        b.ins().jump(done, &[]);
                        b.switch_to_block(slow);
                        b.seal_block(slow);
                        flush!();
                        let m = b.ins().iconst(i64t, mask as i64);
                        b.ins().call(r_store, &[sim, id, v, m]);
                        b.ins().jump(done, &[]);
                        b.switch_to_block(done);
                        b.seal_block(done);
                    } else {
                        flush!();
                        let m = b.ins().iconst(i64t, mask as i64);
                        b.ins().call(r_store, &[sim, id, v, m]);
                    }
                }};
            }
            // A real store (`ts_store_real`), in place under the same rule
            // when the stored value already has the real header.
            macro_rules! store_real {
                ($base:expr, $id:expr, $kv:expr, $v:expr) => {{
                    let id = $id;
                    let v = $v;
                    let kv: Option<Value> = $kv;
                    if let Some(kv) = kv {
                        let base = $base;
                        let fast = b.create_block();
                        let slow = b.create_block();
                        let done = b.create_block();
                        let idv = b.ins().uextend(i64t, id);
                        // `Value` header: tag (inline 0), is_signed at 1,
                        // is_real at 2 (the layout core asserts).
                        let tag =
                            b.ins()
                                .load(types::I8, flags, base, XValue::INLINE_TAG_OFFSET as i32);
                        let sgn = b.ins().load(types::I8, flags, base, 1);
                        let real = b.ins().load(types::I8, flags, base, 2);
                        let sa = b.ins().iadd(c_signed, idv);
                        let esg = b.ins().load(types::I8, flags, sa, 0);
                        let t_ok = b.ins().icmp_imm(IntCC::Equal, tag, 0);
                        let r_ok = b.ins().icmp_imm(IntCC::Equal, real, 1);
                        let s_ok = b.ins().icmp(IntCC::Equal, sgn, esg);
                        let g_ok = b.ins().icmp_imm(IntCC::NotEqual, c_gate, 0);
                        let ok1 = b.ins().band(t_ok, r_ok);
                        let ok2 = b.ins().band(s_ok, g_ok);
                        let ok = b.ins().band(ok1, ok2);
                        b.ins().brif(ok, fast, &[], slow, &[]);
                        b.switch_to_block(fast);
                        b.seal_block(fast);
                        let dv = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_VAL_OFFSET as i32);
                        let dx = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_XZ_OFFSET as i32);
                        let ne1 = b.ins().icmp(IntCC::NotEqual, v, dv);
                        let ne2 = b.ins().icmp_imm(IntCC::NotEqual, dx, 0);
                        let ch = b.ins().bor(ne1, ne2);
                        let z = b.ins().iconst(i64t, 0);
                        let all = b.ins().iconst(i64t, -1);
                        let changed = b.ins().select(ch, all, z);
                        let nv = b.ins().select(ch, v, dv);
                        let nx = b.ins().select(ch, z, dx);
                        b.ins()
                            .store(flags, nv, base, XValue::INLINE_VAL_OFFSET as i32);
                        b.ins()
                            .store(flags, nx, base, XValue::INLINE_XZ_OFFSET as i32);
                        let mid = b.ins().select(ch, idv, c_mir_len);
                        mirror_write!(mid, v);
                        record!(kv, idv, changed);
                        b.ins().jump(done, &[]);
                        b.switch_to_block(slow);
                        b.seal_block(slow);
                        flush!();
                        b.ins().call(r_fst, &[sim, id, v]);
                        b.ins().jump(done, &[]);
                        b.switch_to_block(done);
                        b.seal_block(done);
                    } else {
                        flush!();
                        b.ins().call(r_fst, &[sim, id, v]);
                    }
                }};
            }
            // Store slot of a signal operand.
            macro_rules! op_slot {
                ($sig:expr) => {{
                    match store_slot.get(&$sig) {
                        Some(&k) => Some(b.ins().iconst(i64t, k as i64)),
                        None => None,
                    }
                }};
            }
            macro_rules! bool64 {
                ($c:expr) => {{
                    let c = $c;
                    b.ins().uextend(i64t, c)
                }};
            }
            macro_rules! kmask {
                ($m:expr) => {{ b.ins().iconst(i64t, $m as i64) }};
            }
            macro_rules! iconst32 {
                ($v:expr) => {{ b.ins().iconst(i32t, $v as i64) }};
            }
            macro_rules! target {
                ($t:expr) => {{
                    match blocks.get($t as usize).copied().flatten() {
                        Some(bl) => bl,
                        None => return Err(()),
                    }
                }};
            }
            macro_rules! next {
                ($i:expr) => {{
                    match blocks.get($i + 1).copied().flatten() {
                        Some(bl) => bl,
                        None => return Err(()),
                    }
                }};
            }

            let mut live = true;
            for (i, insn) in insns.iter().enumerate() {
                if let Some(bl) = blocks[i] {
                    if live {
                        check!();
                        b.ins().jump(bl, &[]);
                    }
                    pend_bad = None;
                    b.switch_to_block(bl);
                    known.clear();
                    live = true;
                }
                if !live {
                    // Unreachable (after a jump, before the next label).
                    continue;
                }
                if !ts_pure(insn) {
                    check!();
                }
                // Each fused instruction is its components run back to back.
                match insn {
                    T::LoadSig { d, sig } => {
                        let v = load_sig!(*sig);
                        set!(*d, v);
                    }
                    T::Const { d, v } => {
                        let c = opnd!(*v);
                        set!(*d, c);
                    }
                    T::SigBit { d, sig, bit } => {
                        let v = load_sig!(*sig);
                        let s = b.ins().ushr_imm(v, *bit as i64);
                        let r = b.ins().band_imm(s, 1);
                        set!(*d, r);
                    }
                    T::SigRange { d, sig, lo, mask } => {
                        let v = load_sig!(*sig);
                        let s = b.ins().ushr_imm(v, *lo as i64);
                        let r = b.ins().band_imm(s, *mask as i64);
                        set!(*d, r);
                    }
                    T::Bit { d, s, bit } => {
                        let sv = reg!(*s);
                        let t = b.ins().ushr_imm(sv, *bit as i64);
                        let r = b.ins().band_imm(t, 1);
                        set!(*d, r);
                    }
                    T::Range { d, s, lo, mask } => {
                        let sv = reg!(*s);
                        let t = b.ins().ushr_imm(sv, *lo as i64);
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::Xor { d, a, b: bb } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = b.ins().bxor(x, y);
                        set!(*d, r);
                    }
                    T::And { d, a, b: bb } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = b.ins().band(x, y);
                        set!(*d, r);
                    }
                    T::Or { d, a, b: bb } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = b.ins().bor(x, y);
                        set!(*d, r);
                    }
                    T::Sel { d, c, a, b: bb, .. } => {
                        let (cv, x, y) = (reg!(*c), reg!(*a), reg!(*bb));
                        let r = b.ins().select(cv, x, y);
                        set!(*d, r);
                    }
                    T::Not { d, s, mask } => {
                        let sv = reg!(*s);
                        let nv = b.ins().bnot(sv);
                        let r = b.ins().band_imm(nv, *mask as i64);
                        set!(*d, r);
                    }
                    T::XorC { d, s, k } => {
                        let sv = reg!(*s);
                        let r = b.ins().bxor_imm(sv, *k as i64);
                        set!(*d, r);
                    }
                    T::EqC { d, s, k } => {
                        let sv = reg!(*s);
                        let c = b.ins().icmp_imm(IntCC::Equal, sv, *k as i64);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::MaskEq { d, s, mask, v } => {
                        let sv = reg!(*s);
                        let t = b.ins().band_imm(sv, *mask as i64);
                        let c = b.ins().icmp_imm(IntCC::Equal, t, *v as i64);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::Add { d, a, b: bb, mask }
                    | T::Sub { d, a, b: bb, mask }
                    | T::Mul { d, a, b: bb, mask } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let t = match insn {
                            T::Add { .. } => b.ins().iadd(x, y),
                            T::Sub { .. } => b.ins().isub(x, y),
                            _ => b.ins().imul(x, y),
                        };
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::AddC { d, s, k, mask } => {
                        let sv = reg!(*s);
                        let t = b.ins().iadd_imm(sv, *k as i64);
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::Div { d, a, b: bb, mask } | T::Mod { d, a, b: bb, mask } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let ok = b.create_block();
                        b.ins().brif(y, ok, &[], bail_abort, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                        let t = if matches!(insn, T::Div { .. }) {
                            b.ins().udiv(x, y)
                        } else {
                            b.ins().urem(x, y)
                        };
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::DivS {
                        d,
                        a,
                        b: bb,
                        sa,
                        sb,
                        rem,
                        mask,
                    } => {
                        if *sa >= 64 || *sb >= 64 {
                            return Err(());
                        }
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let x = b.ins().ishl_imm(x, *sa as i64);
                        let x = b.ins().sshr_imm(x, *sa as i64);
                        let y = b.ins().ishl_imm(y, *sb as i64);
                        let y = b.ins().sshr_imm(y, *sb as i64);
                        let ok = b.create_block();
                        b.ins().brif(y, ok, &[], bail_abort, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                        // `wrapping_div`/`wrapping_rem`: a divisor of -1 (whose
                        // MIN quotient would trap) negates / gives 0.
                        let m1 = b.ins().icmp_imm(IntCC::Equal, y, -1);
                        let one = b.ins().iconst(i64t, 1);
                        let ys = b.ins().select(m1, one, y);
                        let t = if *rem {
                            let r0 = b.ins().srem(x, ys);
                            let zero = b.ins().iconst(i64t, 0);
                            b.ins().select(m1, zero, r0)
                        } else {
                            let q0 = b.ins().sdiv(x, ys);
                            let nx = b.ins().ineg(x);
                            b.ins().select(m1, nx, q0)
                        };
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::Negate { d, s, mask } => {
                        let sv = reg!(*s);
                        let t = b.ins().ineg(sv);
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::Eq { d, a, b: bb }
                    | T::Neq { d, a, b: bb }
                    | T::Lt { d, a, b: bb }
                    | T::Leq { d, a, b: bb }
                    | T::Gt { d, a, b: bb }
                    | T::Geq { d, a, b: bb } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let cc = match insn {
                            T::Eq { .. } => IntCC::Equal,
                            T::Neq { .. } => IntCC::NotEqual,
                            T::Lt { .. } => IntCC::UnsignedLessThan,
                            T::Leq { .. } => IntCC::UnsignedLessThanOrEqual,
                            T::Gt { .. } => IntCC::UnsignedGreaterThan,
                            _ => IntCC::UnsignedGreaterThanOrEqual,
                        };
                        let c = b.ins().icmp(cc, x, y);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::CmpS {
                        d,
                        a,
                        b: bb,
                        kind,
                        sa,
                        sb,
                    } => {
                        if *sa >= 64 || *sb >= 64 {
                            return Err(());
                        }
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let xs = b.ins().ishl_imm(x, *sa as i64);
                        let xs = b.ins().sshr_imm(xs, *sa as i64);
                        let ys = b.ins().ishl_imm(y, *sb as i64);
                        let ys = b.ins().sshr_imm(ys, *sb as i64);
                        let cc = match *kind {
                            0 => IntCC::SignedLessThan,
                            1 => IntCC::SignedLessThanOrEqual,
                            2 => IntCC::SignedGreaterThan,
                            _ => IntCC::SignedGreaterThanOrEqual,
                        };
                        let c = b.ins().icmp(cc, xs, ys);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::LogNot { d, s } => {
                        let sv = reg!(*s);
                        let c = b.ins().icmp_imm(IntCC::Equal, sv, 0);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::LogAnd { d, a, b: bb } | T::LogOr { d, a, b: bb } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let cx = b.ins().icmp_imm(IntCC::NotEqual, x, 0);
                        let cy = b.ins().icmp_imm(IntCC::NotEqual, y, 0);
                        let c = if matches!(insn, T::LogAnd { .. }) {
                            b.ins().band(cx, cy)
                        } else {
                            b.ins().bor(cx, cy)
                        };
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::RedOr { d, s } => {
                        let sv = reg!(*s);
                        let c = b.ins().icmp_imm(IntCC::NotEqual, sv, 0);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::RedAnd { d, s, mask } => {
                        let sv = reg!(*s);
                        let c = b.ins().icmp_imm(IntCC::Equal, sv, *mask as i64);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::RedXor { d, s } => {
                        let sv = reg!(*s);
                        let p = b.ins().popcnt(sv);
                        let r = b.ins().band_imm(p, 1);
                        set!(*d, r);
                    }
                    T::Mask { d, mask } => {
                        let sv = reg!(*d);
                        let r = b.ins().band_imm(sv, *mask as i64);
                        set!(*d, r);
                    }
                    T::Shl {
                        d,
                        a,
                        b: bb,
                        w,
                        mask,
                    } => {
                        let (x, amt) = (reg!(*a), reg!(*bb));
                        let ge =
                            b.ins()
                                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, amt, *w as i64);
                        let t = b.ins().ishl(x, amt);
                        let shifted = b.ins().band_imm(t, *mask as i64);
                        let zero = b.ins().iconst(i64t, 0);
                        let r = b.ins().select(ge, zero, shifted);
                        set!(*d, r);
                    }
                    T::Shr { d, a, b: bb, w } => {
                        let (x, amt) = (reg!(*a), reg!(*bb));
                        let ge =
                            b.ins()
                                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, amt, *w as i64);
                        let shifted = b.ins().ushr(x, amt);
                        let zero = b.ins().iconst(i64t, 0);
                        let r = b.ins().select(ge, zero, shifted);
                        set!(*d, r);
                    }
                    T::AShr { d, s, amt, w } => {
                        // The executor's arm, term for term.
                        let w = *w;
                        let x = reg!(*s);
                        let nn = reg!(*amt);
                        let m: u64 = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                        let zero = b.ins().iconst(i64t, 0);
                        let sign = if w > 0 && w <= 64 {
                            let t = b.ins().ushr_imm(x, (w - 1) as i64);
                            b.ins().band_imm(t, 1)
                        } else {
                            zero
                        };
                        let mm = kmask!(m);
                        let full = b.ins().select(sign, mm, zero);
                        let sh = b.ins().ushr(x, nn);
                        let wv = b.ins().iconst(i64t, w as i64);
                        let vac = b.ins().isub(wv, nn);
                        let one = b.ins().iconst(i64t, 1);
                        let pw = b.ins().ishl(one, nn);
                        let low = b.ins().iadd_imm(pw, -1);
                        let fillv = b.ins().ishl(low, vac);
                        let vac_lt = b.ins().icmp_imm(IntCC::UnsignedLessThan, vac, 64);
                        let vac_lt = bool64!(vac_lt);
                        let fill_on = b.ins().band(vac_lt, sign);
                        let fill = b.ins().select(fill_on, fillv, zero);
                        let or = b.ins().bor(sh, fill);
                        let part = b.ins().band_imm(or, m as i64);
                        let ge = b
                            .ins()
                            .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, nn, w as i64);
                        let r = b.ins().select(ge, full, part);
                        set!(*d, r);
                    }
                    T::BitDyn { d, s, i: ix, w } => {
                        let (sv, idx) = (reg!(*s), reg!(*ix));
                        let oob =
                            b.ins()
                                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, idx, *w as i64);
                        let ok = b.create_block();
                        b.ins().brif(oob, bail_abort, &[], ok, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                        let t = b.ins().ushr(sv, idx);
                        let r = b.ins().band_imm(t, 1);
                        set!(*d, r);
                    }
                    T::RangeSelW {
                        d,
                        s,
                        i: ix,
                        w,
                        down,
                        mask,
                    } => {
                        let (sv, idx) = (reg!(*s), reg!(*ix));
                        let lo = if *down {
                            b.ins().iadd_imm(idx, -(*w as i64 - 1))
                        } else {
                            idx
                        };
                        let zero = b.ins().iconst(i64t, 0);
                        let neg = b.ins().icmp_imm(IntCC::SignedLessThan, lo, 0);
                        let lo = b.ins().select(neg, zero, lo);
                        let in_range = b.ins().icmp_imm(IntCC::UnsignedLessThan, lo, 64);
                        let t = b.ins().ushr(sv, lo);
                        let t = b.ins().band_imm(t, *mask as i64);
                        let r = b.ins().select(in_range, t, zero);
                        set!(*d, r);
                    }
                    T::Repl { d, s, w, count } => {
                        let part = reg!(*s);
                        let r = emit_repl(&mut b, part, *w, *count);
                        set!(*d, r);
                    }
                    T::Concat { d, parts } => {
                        let mut acc = match parts.first() {
                            Some(&(r, _)) => reg!(r),
                            None => b.ins().iconst(i64t, 0),
                        };
                        for &(r, w) in parts.iter().skip(1) {
                            let pv = reg!(r);
                            let sh = b.ins().ishl_imm(acc, w as i64);
                            acc = b.ins().bor(sh, pv);
                        }
                        set!(*d, acc);
                    }
                    T::Concat2 {
                        d, a, b: bb, wb, ..
                    } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let sh = b.ins().ishl_imm(x, *wb as i64);
                        let r = b.ins().bor(sh, y);
                        set!(*d, r);
                    }
                    T::Concat3 {
                        d,
                        a,
                        b: bb,
                        wb,
                        c,
                        wc,
                        ..
                    } => {
                        let (x, y, z) = (reg!(*a), reg!(*bb), reg!(*c));
                        let sh = b.ins().ishl_imm(x, *wb as i64);
                        let acc = b.ins().bor(sh, y);
                        let sh = b.ins().ishl_imm(acc, *wc as i64);
                        let r = b.ins().bor(sh, z);
                        set!(*d, r);
                    }
                    T::DropXz { .. } => {}
                    // ---- fused pairs (components back to back) ----
                    T::LoadSigNot { dl, d, sig } => {
                        let v = load_sig!(*sig);
                        set!(*dl, v);
                        let c = b.ins().icmp_imm(IntCC::Equal, v, 0);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::SigRangeEqC {
                        dr,
                        d,
                        sig,
                        lo,
                        w,
                        k,
                    } => {
                        let mask: u64 = if *w >= 64 { u64::MAX } else { (1u64 << *w) - 1 };
                        let v = load_sig!(*sig);
                        let s = b.ins().ushr_imm(v, *lo as i64);
                        let rv = b.ins().band_imm(s, mask as i64);
                        set!(*dr, rv);
                        let c = b.ins().icmp_imm(IntCC::Equal, rv, *k as i64);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::LoadSigLogAnd {
                        dl,
                        sig,
                        d,
                        a,
                        b: bb,
                    }
                    | T::LoadSigLogOr {
                        dl,
                        sig,
                        d,
                        a,
                        b: bb,
                    }
                    | T::LoadSigAnd {
                        dl,
                        sig,
                        d,
                        a,
                        b: bb,
                    } => {
                        let v = load_sig!(*sig);
                        set!(*dl, v);
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = match insn {
                            T::LoadSigAnd { .. } => b.ins().band(x, y),
                            _ => {
                                let cx = b.ins().icmp_imm(IntCC::NotEqual, x, 0);
                                let cy = b.ins().icmp_imm(IntCC::NotEqual, y, 0);
                                let c = if matches!(insn, T::LoadSigLogAnd { .. }) {
                                    b.ins().band(cx, cy)
                                } else {
                                    b.ins().bor(cx, cy)
                                };
                                bool64!(c)
                            }
                        };
                        set!(*d, r);
                    }
                    T::LogNotAnd { dn, s, d, a, b: bb }
                    | T::LogNotLogAnd { dn, s, d, a, b: bb } => {
                        let sv = reg!(*s);
                        let c = b.ins().icmp_imm(IntCC::Equal, sv, 0);
                        let nv = bool64!(c);
                        set!(*dn, nv);
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = if matches!(insn, T::LogNotAnd { .. }) {
                            b.ins().band(x, y)
                        } else {
                            let cx = b.ins().icmp_imm(IntCC::NotEqual, x, 0);
                            let cy = b.ins().icmp_imm(IntCC::NotEqual, y, 0);
                            let c = b.ins().band(cx, cy);
                            bool64!(c)
                        };
                        set!(*d, r);
                    }
                    T::SigBitNot { db, d, sig, bit } => {
                        let v = load_sig!(*sig);
                        let s = b.ins().ushr_imm(v, *bit as i64);
                        let bv = b.ins().band_imm(s, 1);
                        set!(*db, bv);
                        let c = b.ins().icmp_imm(IntCC::Equal, bv, 0);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::LoadSig2 { d1, sig1, d2, sig2 } => {
                        let v = load_sig!(*sig1);
                        set!(*d1, v);
                        let v = load_sig!(*sig2);
                        set!(*d2, v);
                    }
                    T::SigBit2 {
                        d1,
                        sig1,
                        bit1,
                        d2,
                        sig2,
                        bit2,
                    } => {
                        let v = load_sig!(*sig1);
                        let s = b.ins().ushr_imm(v, *bit1 as i64);
                        let r = b.ins().band_imm(s, 1);
                        set!(*d1, r);
                        let v = load_sig!(*sig2);
                        let s = b.ins().ushr_imm(v, *bit2 as i64);
                        let r = b.ins().band_imm(s, 1);
                        set!(*d2, r);
                    }
                    T::LoadSigRepl {
                        dl,
                        sig,
                        d,
                        w,
                        count,
                    } => {
                        let v = load_sig!(*sig);
                        set!(*dl, v);
                        let r = emit_repl(&mut b, v, *w, *count);
                        set!(*d, r);
                    }
                    T::LoadSigSigRange {
                        dl,
                        sig,
                        d,
                        sig2,
                        lo,
                        mask,
                    } => {
                        let v = load_sig!(*sig);
                        set!(*dl, v);
                        let v2 = load_sig!(*sig2);
                        let s = b.ins().ushr_imm(v2, *lo as i64);
                        let r = b.ins().band_imm(s, *mask as i64);
                        set!(*d, r);
                    }
                    T::SigRangeAnd {
                        dr,
                        sig,
                        lo,
                        mask,
                        d,
                        a,
                        b: bb,
                    }
                    | T::SigRangeEq {
                        dr,
                        sig,
                        lo,
                        mask,
                        d,
                        a,
                        b: bb,
                    } => {
                        let v = load_sig!(*sig);
                        let s = b.ins().ushr_imm(v, *lo as i64);
                        let rv = b.ins().band_imm(s, *mask as i64);
                        set!(*dr, rv);
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = if matches!(insn, T::SigRangeAnd { .. }) {
                            b.ins().band(x, y)
                        } else {
                            let c = b.ins().icmp(IntCC::Equal, x, y);
                            bool64!(c)
                        };
                        set!(*d, r);
                    }
                    T::ConstEq { dc, v, d, a, b: bb } => {
                        let c = b.ins().iconst(i64t, *v as i64);
                        set!(*dc, c);
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let cc = b.ins().icmp(IntCC::Equal, x, y);
                        let r = bool64!(cc);
                        set!(*d, r);
                    }
                    T::AndOr {
                        d1,
                        a1,
                        b1,
                        d,
                        a,
                        b: bb,
                    } => {
                        let (x, y) = (reg!(*a1), reg!(*b1));
                        let r = b.ins().band(x, y);
                        set!(*d1, r);
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let r = b.ins().bor(x, y);
                        set!(*d, r);
                    }
                    T::LogAndStore {
                        d,
                        a,
                        b: bb,
                        sig,
                        mask,
                    }
                    | T::LogOrStore {
                        d,
                        a,
                        b: bb,
                        sig,
                        mask,
                    } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let cx = b.ins().icmp_imm(IntCC::NotEqual, x, 0);
                        let cy = b.ins().icmp_imm(IntCC::NotEqual, y, 0);
                        let c = if matches!(insn, T::LogAndStore { .. }) {
                            b.ins().band(cx, cy)
                        } else {
                            b.ins().bor(cx, cy)
                        };
                        let rv = bool64!(c);
                        set!(*d, rv);
                        let v = b.ins().band_imm(rv, *mask as i64);
                        let base = sig_base!(*sig);
                        let id = sig_id!(*sig);
                        let kv = op_slot!(*sig);
                        store_int!(base, id, kv, v, *mask);
                        known.insert(*sig, v);
                    }
                    T::AndRangeStore {
                        d,
                        a,
                        b: bb,
                        sig,
                        hi,
                        lo,
                    }
                    | T::OrRangeStore {
                        d,
                        a,
                        b: bb,
                        sig,
                        hi,
                        lo,
                    } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let rv = if matches!(insn, T::AndRangeStore { .. }) {
                            b.ins().band(x, y)
                        } else {
                            b.ins().bor(x, y)
                        };
                        set!(*d, rv);
                        let width = hi.wrapping_sub(*lo).wrapping_add(1);
                        let mask: u64 = if width >= 64 {
                            u64::MAX
                        } else {
                            (1u64 << width) - 1
                        };
                        let v = b.ins().band_imm(rv, mask as i64);
                        let id = sig_id!(*sig);
                        let l = iconst32!(*lo);
                        let h = iconst32!(*hi);
                        flush!();
                        b.ins().call(r_range, &[sim, id, v, l, h]);
                        known.remove(sig);
                    }
                    // ---- control flow ----
                    T::BrFalse { s, t } => {
                        let c = reg!(*s);
                        let (tb, fb) = (target!(*t), next!(i));
                        b.ins().brif(c, fb, &[], tb, &[]);
                        live = false;
                    }
                    T::BrNz { s, t } => {
                        let c = reg!(*s);
                        let (tb, fb) = (target!(*t), next!(i));
                        b.ins().brif(c, tb, &[], fb, &[]);
                        live = false;
                    }
                    T::Jmp { t } => {
                        let tb = target!(*t);
                        b.ins().jump(tb, &[]);
                        live = false;
                    }
                    T::JmpPoll { t } => {
                        let tb = target!(*t);
                        let call = b.ins().call(r_poll, &[]);
                        let stop = b.inst_results(call)[0];
                        b.ins().brif(stop, bail_abort, &[], tb, &[]);
                        live = false;
                    }
                    T::LoopPoll => {
                        let call = b.ins().call(r_poll, &[]);
                        let stop = b.inst_results(call)[0];
                        let ok = b.create_block();
                        b.ins().brif(stop, bail_abort, &[], ok, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                    }
                    T::BrSigFalse { sig, bit, t } => {
                        let cond = if *bit == u32::MAX {
                            load_sig!(*sig)
                        } else if let Some(v) = known.get(sig).copied() {
                            let s = b.ins().ushr_imm(v, *bit as i64);
                            b.ins().band_imm(s, 1)
                        } else {
                            // Only the tested bit's x matters (raw_bits_slice).
                            let base = sig_base!(*sig);
                            let tag = b.ins().load(
                                types::I8,
                                flags,
                                base,
                                XValue::INLINE_TAG_OFFSET as i32,
                            );
                            let tag64 = b.ins().uextend(i64t, tag);
                            let x =
                                b.ins()
                                    .load(i64t, flags, base, XValue::INLINE_XZ_OFFSET as i32);
                            let xs = b.ins().ushr_imm(x, *bit as i64);
                            let xb = b.ins().band_imm(xs, 1);
                            let bad = b.ins().bor(tag64, xb);
                            pend_bad = Some(match pend_bad {
                                Some(p) => b.ins().bor(p, bad),
                                None => bad,
                            });
                            let v =
                                b.ins()
                                    .load(i64t, flags, base, XValue::INLINE_VAL_OFFSET as i32);
                            let s = b.ins().ushr_imm(v, *bit as i64);
                            b.ins().band_imm(s, 1)
                        };
                        check!();
                        let (tb, fb) = (target!(*t), next!(i));
                        b.ins().brif(cond, fb, &[], tb, &[]);
                        live = false;
                    }
                    T::LoadSigBrNz { dl, sig, t } => {
                        let v = load_sig!(*sig);
                        set!(*dl, v);
                        check!();
                        let (tb, fb) = (target!(*t), next!(i));
                        b.ins().brif(v, tb, &[], fb, &[]);
                        live = false;
                    }
                    T::BrFalseLoadSig { s, t, dl, sig } => {
                        let c = reg!(*s);
                        let (tb, fb) = (target!(*t), next!(i));
                        // The load runs on the fall-through path only.
                        let cont = b.create_block();
                        b.ins().brif(c, cont, &[], tb, &[]);
                        b.switch_to_block(cont);
                        b.seal_block(cont);
                        let v = load_sig!(*sig);
                        set!(*dl, v);
                        check!();
                        b.ins().jump(fb, &[]);
                        live = false;
                    }
                    T::EqBrFalse { d, a, b: bb, t } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let c = b.ins().icmp(IntCC::Equal, x, y);
                        let rv = bool64!(c);
                        set!(*d, rv);
                        let (tb, fb) = (target!(*t), next!(i));
                        b.ins().brif(rv, fb, &[], tb, &[]);
                        live = false;
                    }
                    T::EqCBrFalse { d, s, k, t } => {
                        let x = reg!(*s);
                        let c = b.ins().icmp_imm(IntCC::Equal, x, *k as i64);
                        let rv = bool64!(c);
                        set!(*d, rv);
                        let (tb, fb) = (target!(*t), next!(i));
                        b.ins().brif(rv, fb, &[], tb, &[]);
                        live = false;
                    }
                    T::CaseJmp { s, cj } => {
                        let v = reg!(*s);
                        let default_b = target!(cj.default);
                        let len = cj.table.len() as i64;
                        let oob = b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, v, len);
                        let disp = b.create_block();
                        b.ins().brif(oob, default_b, &[], disp, &[]);
                        b.switch_to_block(disp);
                        b.seal_block(disp);
                        let idx32 = b.ins().ireduce(i32t, v);
                        let mut arms = Vec::with_capacity(cj.table.len());
                        for &t in cj.table.iter() {
                            arms.push(target!(t));
                        }
                        let pool = &mut b.func.dfg.value_lists;
                        let dcall = BlockCall::new(default_b, core::iter::empty(), pool);
                        let calls: Vec<BlockCall> = arms
                            .iter()
                            .map(|&bl| BlockCall::new(bl, core::iter::empty(), pool))
                            .collect();
                        let jt = b.create_jump_table(JumpTableData::new(dcall, &calls));
                        b.ins().br_table(idx32, jt);
                        live = false;
                    }
                    T::CaseMaskJmp { s, mj } => {
                        let v = reg!(*s);
                        let m = b.ins().band_imm(v, mj.mask as i64);
                        let sh = b.ins().ushr_imm(m, mj.lo as i64);
                        let ix = b.ins().band_imm(sh, mj.wmask as i64);
                        let idx32 = b.ins().ireduce(i32t, ix);
                        let mut arms = Vec::with_capacity(mj.mj.table.len());
                        for &t in mj.mj.table.iter() {
                            arms.push(target!(t));
                        }
                        // Every index is in the table (wmask + 1 entries);
                        // the default is never taken.
                        let default_b = arms[0];
                        let pool = &mut b.func.dfg.value_lists;
                        let dcall = BlockCall::new(default_b, core::iter::empty(), pool);
                        let calls: Vec<BlockCall> = arms
                            .iter()
                            .map(|&bl| BlockCall::new(bl, core::iter::empty(), pool))
                            .collect();
                        let jt = b.create_jump_table(JumpTableData::new(dcall, &calls));
                        b.ins().br_table(idx32, jt);
                        live = false;
                    }
                    // ---- side effects ----
                    T::Store { sig, s, mask } => {
                        let sv = reg!(*s);
                        let v = b.ins().band_imm(sv, *mask as i64);
                        let base = sig_base!(*sig);
                        let id = sig_id!(*sig);
                        let kv = op_slot!(*sig);
                        store_int!(base, id, kv, v, *mask);
                        // A whole store leaves the table holding `v` with
                        // no x (the mask is the declared width).
                        known.insert(*sig, v);
                    }
                    T::RangeStore {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    } => {
                        let sv = reg!(*s);
                        let v = b.ins().band_imm(sv, *mask as i64);
                        let id = sig_id!(*sig);
                        let l = iconst32!(*lo);
                        let h = iconst32!(*hi);
                        flush!();
                        b.ins().call(r_range, &[sim, id, v, l, h]);
                        known.remove(sig);
                    }
                    T::StoreNba { sig, s, w, mask } => {
                        let sv = reg!(*s);
                        let v = b.ins().band_imm(sv, *mask as i64);
                        let id = sig_id!(*sig);
                        let ww = iconst32!(*w);
                        b.ins().call(r_nba, &[sim, id, v, ww]);
                    }
                    T::ConstStoreNba { sig, v, w } => {
                        let vv = opnd!(*v);
                        let id = sig_id!(*sig);
                        let ww = iconst32!(*w);
                        b.ins().call(r_nba, &[sim, id, vv, ww]);
                    }
                    T::RangeStoreNba {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    } => {
                        let sv = reg!(*s);
                        let v = b.ins().band_imm(sv, *mask as i64);
                        let id = sig_id!(*sig);
                        let l = iconst32!(*lo);
                        let h = iconst32!(*hi);
                        b.ins().call(r_rnba, &[sim, id, v, l, h]);
                    }
                    T::ConstStoreX { sig, v, x } => {
                        let vv = b.ins().iconst(i64t, *v as i64);
                        let xx = b.ins().iconst(i64t, *x as i64);
                        let id = sig_id!(*sig);
                        flush!();
                        b.ins().call(r_sxz, &[sim, id, vv, xx]);
                        known.remove(sig);
                    }
                    T::RangeStoreX(p) => {
                        let vv = b.ins().iconst(i64t, p.v as i64);
                        let xx = b.ins().iconst(i64t, p.x as i64);
                        let id = sig_id!(p.sig);
                        let l = iconst32!(p.lo);
                        let h = iconst32!(p.hi);
                        flush!();
                        b.ins().call(r_rxz, &[sim, id, vv, xx, l, h]);
                        known.remove(&p.sig);
                    }
                    T::BitStoreDyn { sig, i: ix, s, w } => {
                        let idx = reg!(*ix);
                        let bit = reg!(*s);
                        let id = sig_id!(*sig);
                        let ww = iconst32!(*w);
                        flush!();
                        b.ins().call(r_bit, &[sim, id, idx, bit, ww]);
                        known.remove(sig);
                    }
                    T::BitStoreNbaDyn { sig, i: ix, s, w } => {
                        let idx = reg!(*ix);
                        let bit = reg!(*s);
                        let id = sig_id!(*sig);
                        let ww = iconst32!(*w);
                        b.ins().call(r_bitn, &[sim, id, idx, bit, ww]);
                    }
                    T::SaveSig { sig } => {
                        let id = sig_id!(*sig);
                        b.ins().call(r_save, &[sim, id]);
                    }
                    // ---- reals (§6.12): f64 bits in the u64 registers ----
                    T::FAdd { d, a, b: bb }
                    | T::FSub { d, a, b: bb }
                    | T::FMul { d, a, b: bb }
                    | T::FDiv { d, a, b: bb } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let fx = b.ins().bitcast(types::F64, MemFlags::new(), x);
                        let fy = b.ins().bitcast(types::F64, MemFlags::new(), y);
                        let fr = match insn {
                            T::FAdd { .. } => b.ins().fadd(fx, fy),
                            T::FSub { .. } => b.ins().fsub(fx, fy),
                            T::FMul { .. } => b.ins().fmul(fx, fy),
                            _ => b.ins().fdiv(fx, fy),
                        };
                        let r = b.ins().bitcast(i64t, MemFlags::new(), fr);
                        set!(*d, r);
                    }
                    T::FAddC { d, s, k } | T::FSubC { d, s, k } | T::FMulC { d, s, k } => {
                        let x = reg!(*s);
                        let fx = b.ins().bitcast(types::F64, MemFlags::new(), x);
                        let fk = b.ins().f64const(Ieee64::with_bits(*k));
                        let fr = match insn {
                            T::FAddC { .. } => b.ins().fadd(fx, fk),
                            T::FSubC { .. } => b.ins().fsub(fx, fk),
                            _ => b.ins().fmul(fx, fk),
                        };
                        let r = b.ins().bitcast(i64t, MemFlags::new(), fr);
                        set!(*d, r);
                    }
                    T::FCmp { d, a, b: bb, kind } => {
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let fx = b.ins().bitcast(types::F64, MemFlags::new(), x);
                        let fy = b.ins().bitcast(types::F64, MemFlags::new(), y);
                        // Ordered compares are false on NaN; `!=` is
                        // `!(a == b)`, true on NaN (cranelift `ne` is
                        // unordered-or-not-equal).
                        let cc = match *kind {
                            0 => FloatCC::LessThan,
                            1 => FloatCC::LessThanOrEqual,
                            2 => FloatCC::GreaterThan,
                            3 => FloatCC::GreaterThanOrEqual,
                            4 => FloatCC::Equal,
                            _ => FloatCC::NotEqual,
                        };
                        let c = b.ins().fcmp(cc, fx, fy);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::FNeg { d, s } => {
                        let x = reg!(*s);
                        let fx = b.ins().bitcast(types::F64, MemFlags::new(), x);
                        let fr = b.ins().fneg(fx);
                        let r = b.ins().bitcast(i64t, MemFlags::new(), fr);
                        set!(*d, r);
                    }
                    T::FNz { d, s } => {
                        let x = reg!(*s);
                        let fx = b.ins().bitcast(types::F64, MemFlags::new(), x);
                        let z = b.ins().f64const(Ieee64::with_bits(0));
                        let c = b.ins().fcmp(FloatCC::NotEqual, fx, z);
                        let r = bool64!(c);
                        set!(*d, r);
                    }
                    T::IToF { d, s, sh, signed } => {
                        let x = reg!(*s);
                        let fr = if *signed {
                            if *sh >= 64 {
                                return Err(());
                            }
                            let t = b.ins().ishl_imm(x, *sh as i64);
                            let t = b.ins().sshr_imm(t, *sh as i64);
                            b.ins().fcvt_from_sint(types::F64, t)
                        } else {
                            b.ins().fcvt_from_uint(types::F64, x)
                        };
                        let r = b.ins().bitcast(i64t, MemFlags::new(), fr);
                        set!(*d, r);
                    }
                    T::FToI { d, s, mask } => {
                        let x = reg!(*s);
                        let call = b.ins().call(r_ftoi, &[x]);
                        let t = b.inst_results(call)[0];
                        let r = b.ins().band_imm(t, *mask as i64);
                        set!(*d, r);
                    }
                    T::FMath { d, a, b: bb, op } => {
                        let Some(ix) = MATH_OPS.iter().position(|o| o == op) else {
                            return Err(());
                        };
                        let (x, y) = (reg!(*a), reg!(*bb));
                        let k = iconst32!(ix);
                        let call = b.ins().call(r_fmath, &[k, x, y]);
                        let r = b.inst_results(call)[0];
                        set!(*d, r);
                    }
                    T::RealTime { d } | T::TimeInt { d, .. } => {
                        let kind = iconst32!(u32::from(matches!(insn, T::TimeInt { .. })));
                        let call = b.ins().call(r_time, &[sim, kind]);
                        let t = b.inst_results(call)[0];
                        let r = match insn {
                            T::TimeInt { mask, .. } => b.ins().band_imm(t, *mask as i64),
                            _ => t,
                        };
                        set!(*d, r);
                    }
                    T::FStore { sig, s } => {
                        let v = reg!(*s);
                        let base = sig_base!(*sig);
                        let id = sig_id!(*sig);
                        let kv = op_slot!(*sig);
                        store_real!(base, id, kv, v);
                        // A shortreal store rounds: read the variable back.
                        known.remove(sig);
                    }
                    T::FStoreNba { sig, s } => {
                        let v = reg!(*s);
                        let id = sig_id!(*sig);
                        b.ins().call(r_fstn, &[sim, id, v]);
                    }
                    T::Abort => {
                        b.ins().jump(bail_abort, &[]);
                        live = false;
                    }
                    T::Fallback(st) => {
                        let p = b.ins().iconst(ptr_t, &**st as *const _ as i64);
                        flush!();
                        let call = b.ins().call(r_fb, &[sim, p]);
                        let fin = b.inst_results(call)[0];
                        let cont = b.create_block();
                        let exit = blocks[n].ok_or(())?;
                        b.ins().brif(fin, exit, &[], cont, &[]);
                        b.switch_to_block(cont);
                        b.seal_block(cont);
                        // The statement may write any signal.
                        known.clear();
                    }
                    // ---- dense array elements (§7.4.6) ----
                    T::ElemLoad(op) => {
                        // An x element or an out-of-range index aborts, as
                        // in the executor (the four-state re-run reads it).
                        let i = reg!(op.idx);
                        let lo_ok = b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, i, op.lo);
                        let hi_ok = b.ins().icmp_imm(IntCC::SignedLessThanOrEqual, i, op.hi);
                        let inb = b.ins().band(lo_ok, hi_ok);
                        let ok = b.create_block();
                        b.ins().brif(inb, ok, &[], bail_abort, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                        let off = b.ins().iadd_imm(i, (op.first as i64) - op.lo);
                        let off = b.ins().imul_imm(off, std::mem::size_of::<XValue>() as i64);
                        let base = b.ins().iadd(table, off);
                        let tag =
                            b.ins()
                                .load(types::I8, flags, base, XValue::INLINE_TAG_OFFSET as i32);
                        let tag64 = b.ins().uextend(i64t, tag);
                        let x = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_XZ_OFFSET as i32);
                        let bad = b.ins().bor(tag64, x);
                        let ok2 = b.create_block();
                        b.ins().brif(bad, bail_abort, &[], ok2, &[]);
                        b.switch_to_block(ok2);
                        b.seal_block(ok2);
                        let v = b
                            .ins()
                            .load(i64t, flags, base, XValue::INLINE_VAL_OFFSET as i32);
                        set!(op.s, v);
                    }
                    T::ElemStore(op) | T::ElemStoreNba(op) | T::FElemStore(op) => {
                        // An out-of-range index writes nothing.
                        let i = reg!(op.idx);
                        let v = reg!(op.s);
                        let lo_ok = b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, i, op.lo);
                        let hi_ok = b.ins().icmp_imm(IntCC::SignedLessThanOrEqual, i, op.hi);
                        let inb = b.ins().band(lo_ok, hi_ok);
                        let st = b.create_block();
                        let join = b.create_block();
                        b.ins().brif(inb, st, &[], join, &[]);
                        b.switch_to_block(st);
                        b.seal_block(st);
                        let eid = b.ins().iadd_imm(i, (op.first as i64) - op.lo);
                        let id = b.ins().ireduce(i32t, eid);
                        // A journaled store saves the element first, as
                        // the executor's arm does (`TsElemOp::journal`).
                        if op.journal && !matches!(insn, T::ElemStoreNba(..)) {
                            b.ins().call(r_save, &[sim, id]);
                        }
                        let off = b.ins().imul_imm(eid, std::mem::size_of::<XValue>() as i64);
                        let base = b.ins().iadd(table, off);
                        let kv = arr_slot
                            .get(&(op.first, op.lo))
                            .copied()
                            .map(|k0| b.ins().iadd_imm(i, k0 as i64 - op.lo));
                        match insn {
                            T::FElemStore(..) => {
                                store_real!(base, id, kv, v);
                            }
                            T::ElemStore(..) => {
                                let vm = b.ins().band_imm(v, op.mask as i64);
                                store_int!(base, id, kv, vm, op.mask);
                            }
                            _ => {
                                let vm = b.ins().band_imm(v, op.mask as i64);
                                let ww = iconst32!(op.w);
                                b.ins().call(r_nba, &[sim, id, vm, ww]);
                            }
                        }
                        b.ins().jump(join, &[]);
                        b.switch_to_block(join);
                        // An element of the span may alias a forwarded
                        // signal; forget them all.
                        known.clear();
                    }
                    T::DelayNba(p) => {
                        let pp = opnd!(p.data.delay_span.0);
                        let val = reg!(p.val.0);
                        let del = reg!(p.delay.0);
                        let call = b.ins().call(r_dnba, &[sim, pp, val, del]);
                        let ab = b.inst_results(call)[0];
                        let ok = b.create_block();
                        b.ins().brif(ab, bail_abort, &[], ok, &[]);
                        b.switch_to_block(ok);
                        b.seal_block(ok);
                    }
                    _ => return Err(()),
                }
            }
            let exit = blocks[n].ok_or(())?;
            if live {
                check!();
                b.ins().jump(exit, &[]);
            }
            b.switch_to_block(exit);
            flush!();
            let zero = b.ins().iconst(i32t, 0);
            b.ins().return_(&[zero]);
            b.switch_to_block(bail_x);
            flush!();
            let one = b.ins().iconst(i32t, 1);
            b.ins().return_(&[one]);
            b.switch_to_block(bail_abort);
            flush!();
            let two = b.ins().iconst(i32t, 2);
            b.ins().return_(&[two]);
            b.seal_all_blocks();
            b.finalize();
            if std::env::var_os("XEZIM_TS_JIT_CLIF").is_some() {
                eprintln!("[TS-JIT CLIF]\n{}", ctx.func.display());
            }
            self.next_id += 1;
            let name = format!("xezim_ts_{}", self.next_id);
            let fid = self
                .module
                .declare_function(&name, Linkage::Export, &ctx.func.signature)
                .map_err(|_| ())?;
            self.module.define_function(fid, &mut ctx).map_err(|_| ())?;
            if let Some(cc) = ctx.compiled_code() {
                self.code_bytes += cc.code_info().total_size as u64;
            }
            self.module.clear_context(&mut ctx);
            Ok(fid)
        }
    }

    /// An instruction with no effect but its register writes (its signal
    /// reads' x/z test may wait for the next instruction that has one).
    fn ts_pure(i: &TsInsn) -> bool {
        use TsInsn as T;
        matches!(
            i,
            T::LoadSig { .. }
                | T::Const { .. }
                | T::SigBit { .. }
                | T::SigRange { .. }
                | T::Bit { .. }
                | T::Range { .. }
                | T::Xor { .. }
                | T::And { .. }
                | T::Or { .. }
                | T::Sel { .. }
                | T::Not { .. }
                | T::XorC { .. }
                | T::EqC { .. }
                | T::MaskEq { .. }
                | T::Add { .. }
                | T::Sub { .. }
                | T::Mul { .. }
                | T::AddC { .. }
                | T::Eq { .. }
                | T::Neq { .. }
                | T::Lt { .. }
                | T::Leq { .. }
                | T::Gt { .. }
                | T::Geq { .. }
                | T::CmpS { .. }
                | T::LogNot { .. }
                | T::LogAnd { .. }
                | T::LogOr { .. }
                | T::RedOr { .. }
                | T::RedAnd { .. }
                | T::RedXor { .. }
                | T::Mask { .. }
                | T::Shl { .. }
                | T::Shr { .. }
                | T::AShr { .. }
                | T::Repl { .. }
                | T::Concat { .. }
                | T::Concat2 { .. }
                | T::Concat3 { .. }
                | T::DropXz { .. }
                | T::Negate { .. }
                | T::RangeSelW { .. }
                | T::LoadSigNot { .. }
                | T::SigRangeEqC { .. }
                | T::LoadSigLogAnd { .. }
                | T::LogNotAnd { .. }
                | T::LogNotLogAnd { .. }
                | T::SigBitNot { .. }
                | T::LoadSig2 { .. }
                | T::SigBit2 { .. }
                | T::LoadSigLogOr { .. }
                | T::LoadSigAnd { .. }
                | T::LoadSigRepl { .. }
                | T::LoadSigSigRange { .. }
                | T::SigRangeAnd { .. }
                | T::SigRangeEq { .. }
                | T::ConstEq { .. }
                | T::AndOr { .. }
                | T::FAdd { .. }
                | T::FSub { .. }
                | T::FMul { .. }
                | T::FDiv { .. }
                | T::FAddC { .. }
                | T::FSubC { .. }
                | T::FMulC { .. }
                | T::FCmp { .. }
                | T::FNeg { .. }
                | T::FNz { .. }
                | T::IToF { .. }
                | T::FToI { .. }
                | T::FMath { .. }
        )
    }

    /// `replicate_narrow(part, width, count)`, unrolled for constant
    /// `width` and `count`.
    fn emit_repl(b: &mut FunctionBuilder, part: Value, width: u8, count: u8) -> Value {
        let i64t = types::I64;
        if count == 0 {
            return b.ins().iconst(i64t, 0);
        }
        if count == 1 {
            return part;
        }
        let total = width as u16 * count as u16;
        let word = match width {
            1 => {
                let p = b.ins().band_imm(part, 1);
                Some(b.ins().ineg(p))
            }
            2 | 4 | 8 | 16 | 32 => {
                let (m, k): (u64, u64) = match width {
                    2 => (0x3, 0x5555_5555_5555_5555),
                    4 => (0xf, 0x1111_1111_1111_1111),
                    8 => (0xff, 0x0101_0101_0101_0101),
                    16 => (0xffff, 0x0001_0001_0001_0001),
                    _ => (0xffff_ffff, 0x0000_0001_0000_0001),
                };
                let p = b.ins().band_imm(part, m as i64);
                Some(b.ins().imul_imm(p, k as i64))
            }
            64 => Some(part),
            _ => None,
        };
        if let Some(word) = word {
            return if total >= 64 {
                word
            } else {
                b.ins().band_imm(word, ((1u64 << total) - 1) as i64)
            };
        }
        let mut acc = b.ins().iconst(i64t, 0);
        let mut chunk = part;
        let mut chunk_width = width as u32;
        let mut copies = count;
        while copies != 0 {
            if copies & 1 != 0 {
                let sh = if chunk_width >= 64 {
                    b.ins().iconst(i64t, 0)
                } else {
                    b.ins().ishl_imm(acc, chunk_width as i64)
                };
                acc = b.ins().bor(sh, chunk);
            }
            copies >>= 1;
            if copies != 0 {
                let sh = if chunk_width >= 64 {
                    b.ins().iconst(i64t, 0)
                } else {
                    b.ins().ishl_imm(chunk, chunk_width as i64)
                };
                chunk = b.ins().bor(chunk, sh);
                chunk_width *= 2;
            }
        }
        acc
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn shared_bodies_take_differing_operands_from_the_map() {
            let Some(mut jit) = TsJitModule::new(Box::leak(Box::new(TsNativeCtx::default())))
            else {
                return; // Native code generation is unavailable on this target.
            };
            // Two constant-only streams of one shape: one body, the constant
            // read from each block's map.
            let a = [
                TsInsn::Const { d: 0, v: 7 },
                TsInsn::EqC { d: 1, s: 0, k: 7 },
            ];
            let c = [
                TsInsn::Const { d: 0, v: 9 },
                TsInsn::EqC { d: 1, s: 0, k: 7 },
            ];
            let (out, refused) = jit.compile_batch(&[(1, &a, 2), (2, &c, 2)]);
            assert!(refused.is_empty());
            assert_eq!(out.len(), 2);
            assert_eq!(jit.compiled, 1);
            assert!(out[0].1 as usize == out[1].1 as usize);
            for (_, f, map) in &out {
                // The stream touches neither simulator nor table.
                assert_eq!(
                    unsafe { f(std::ptr::null_mut(), std::ptr::null(), map.as_ptr()) },
                    0
                );
            }
            // A stream with an unsupported instruction is refused.
            let bad = [TsInsn::CovHit(0)];
            let (out, refused) = jit.compile_batch(&[(3, &bad, 1)]);
            assert!(out.is_empty());
            assert_eq!(refused, vec![3]);
        }

        #[test]
        fn division_by_zero_aborts() {
            let Some(mut jit) = TsJitModule::new(Box::leak(Box::new(TsNativeCtx::default())))
            else {
                return;
            };
            let s = [
                TsInsn::Const { d: 0, v: 7 },
                TsInsn::Const { d: 1, v: 0 },
                TsInsn::Div {
                    d: 2,
                    a: 0,
                    b: 1,
                    mask: u64::MAX,
                },
            ];
            let (out, _) = jit.compile_batch(&[(1, &s, 3)]);
            let (_, f, map) = &out[0];
            assert_eq!(
                unsafe { f(std::ptr::null_mut(), std::ptr::null(), map.as_ptr()) },
                2
            );
        }
    }
}
