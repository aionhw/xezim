//! X-plane two-state executor.
//!
//! The two-state executors bail on the first x/z bit they load and the
//! block re-runs on the four-state VM. On the SoC benchmarks most of what
//! the VM still executes is such re-runs: tiny muxes and range copies
//! whose unselected operand, or an unwritten register file, holds x.
//! This executor runs the SAME lowered stream on (value, x/z) register
//! pairs with the four-state rules the VM applies (`xezim_core::Value`):
//! bitwise ops are Kleene, `&&`/`||`/`!` reduce through "definite 1 /
//! definite 0 / unknown", equality is x unless a known bit differs,
//! ordering and arithmetic with any x operand are all-x, a shift by a
//! known amount moves both planes, `if (x)` takes the else arm, a `case`
//! selector with x takes the default arm, an x index reads all-x and
//! writes nothing. Stores go through the x-plane store helpers the
//! executors already have. It never aborts, so it is only entered after
//! the two-state run bailed on an x read (and the stores that run made
//! were restored), and only for streams the narrow banks can hold —
//! `TwoStateBlock::tsx` says which.
use super::*;
use crate::compiler::bytecode::TsInsn;

#[inline(always)]
fn t3(v: u64, x: u64) -> Option<bool> {
    if v & !x != 0 {
        Some(true)
    } else if x != 0 {
        None
    } else {
        Some(false)
    }
}
#[inline(always)]
fn from_t3(t: Option<bool>) -> (u64, u64) {
    match t {
        Some(true) => (1, 0),
        Some(false) => (0, 0),
        None => (0, 1),
    }
}
#[inline(always)]
fn and3(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}
#[inline(always)]
fn or3(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}
#[inline(always)]
fn not3(a: Option<bool>) -> Option<bool> {
    a.map(|t| !t)
}
#[inline(always)]
fn and_p(av: u64, ax: u64, bv: u64, bx: u64) -> (u64, u64) {
    let any = ax | bx;
    (av & bv & !any, any & !((!av & !ax) | (!bv & !bx)))
}
#[inline(always)]
fn or_p(av: u64, ax: u64, bv: u64, bx: u64) -> (u64, u64) {
    let known1 = (av & !ax) | (bv & !bx);
    (known1, (ax | bx) & !known1)
}
#[inline(always)]
fn xor_p(av: u64, ax: u64, bv: u64, bx: u64) -> (u64, u64) {
    let rx = ax | bx;
    ((av ^ bv) & !rx, rx)
}
/// `==` on same-width unsigned operands: known mismatch → 0, else x.
#[inline(always)]
fn eq_p(av: u64, ax: u64, bv: u64, bx: u64) -> (u64, u64) {
    if ax | bx == 0 {
        ((av == bv) as u64, 0)
    } else if (av ^ bv) & !ax & !bx != 0 {
        (0, 0)
    } else {
        (0, 1)
    }
}
#[inline(always)]
fn ne_p(av: u64, ax: u64, bv: u64, bx: u64) -> (u64, u64) {
    let (v, x) = eq_p(av, ax, bv, bx);
    if x != 0 { (0, 1) } else { (v ^ 1, 0) }
}
/// `c ? a : b` with an x selector: bits where both arms agree and are
/// known keep their value, everything else is x (`Value::merge_unknown`).
#[inline(always)]
fn merge_p(av: u64, ax: u64, bv: u64, bx: u64, mask: u64) -> (u64, u64) {
    let agree = !ax & !bx & !(av ^ bv);
    (av & agree, !agree & mask)
}
#[inline(always)]
fn xmask(w: u32) -> u64 {
    if w >= 64 { u64::MAX } else { (1u64 << w) - 1 }
}

impl Simulator {
    #[inline(always)]
    fn sig_planes(&self, sig: u32) -> (u64, u64) {
        match self.signal_inline_bits.get(sig as usize) {
            Some(sl) => (sl[0], sl[1]),
            None => self.signal_table[sig as usize].raw_bits(),
        }
    }

    fn ts_store_nba_xz(&mut self, id: usize, v: u64, x: u64, w: u32) {
        if x == 0 {
            self.ts_store_nba(id, v, w);
        } else {
            let mut val = Value::from_inline(v, x, w.max(1));
            val.is_signed = self.signal_signed.get(id).copied().unwrap_or(false);
            self.ts_store_nba_val(id, val);
        }
    }

    fn ts_range_store_nba_xz(&mut self, id: usize, lo: u32, hi: u32, v: u64, x: u64) {
        if let Some(i) = self.nba_slot(id) {
            let target = &mut self.nba_fast[i].value;
            let (base_v, base_x) = target.raw_bits();
            let (new_v, new_x) = Self::compose_inline_range_bits(base_v, base_x, v, x, lo, hi);
            target.set_inline_bits(new_v, new_x);
            target.is_signed = self.signal_signed[id];
            super::bytecode_runtime::nba_mask_union_range(
                &mut self.nba_fast[i], self.signal_widths[id], lo as i64, hi as i64,
            );
        } else {
            let (base_v, base_x) = self.signal_table[id].raw_bits();
            let (new_v, new_x) = Self::compose_inline_range_bits(base_v, base_x, v, x, lo, hi);
            // §10.4.2: NBA is the last assignment in the time step — always
            // queue (commit-time elision drops a no-op), carrying the mask.
            let mut nv = Value::from_inline(new_v, new_x, self.signal_widths[id]);
            nv.is_signed = self.signal_signed[id];
            let nba_mask = super::bytecode_runtime::nba_range_mask(
                self.signal_widths[id], lo as i64, hi as i64,
            );
            self.nba_fast_index.insert(id, self.nba_fast.len());
            self.nba_fast.push(NbaFast {
                block_index: 0,
                signal_id: id,
                value: nv,
                mask: Some(nba_mask),
            });
        }
    }

    fn ts_wide_range_store_nba_xz(&mut self, id: usize, lo: u32, hi: u32, v: u64, x: u64) {
        let n = (hi - lo + 1) as usize;
        if let Some(i) = self.nba_slot(id) {
            self.nba_fast[i].value.splice_bits64(lo as usize, v, x, n);
            super::bytecode_runtime::nba_mask_union_range(
                &mut self.nba_fast[i], self.signal_widths[id], lo as i64, hi as i64,
            );
        } else {
            let mut nv = self.signal_table[id].clone();
            nv.splice_bits64(lo as usize, v, x, n);
            // §10.4.2: NBA is the last assignment in the time step — always
            // queue (commit-time elision drops a no-op), carrying the mask.
            nv.is_signed = self.signal_signed[id];
            let nba_mask = super::bytecode_runtime::nba_range_mask(
                self.signal_widths[id], lo as i64, hi as i64,
            );
            self.nba_fast_index.insert(id, self.nba_fast.len());
            self.nba_fast.push(NbaFast {
                block_index: 0,
                signal_id: id,
                value: nv,
                mask: Some(nba_mask),
            });
        }
    }

    /// Run a narrow two-state stream on x-planes. Returns false only for
    /// an instruction the executor does not carry (the stream was not
    /// screened) — the caller then takes the four-state VM as before.
    #[inline(never)]
    pub(super) fn exec_two_state_x(&mut self, insns: &[TsInsn], num_regs: u32) -> bool {
        let n = num_regs as usize;
        let mut values = Self::take_ts_registers(&mut self.ts_regs, n);
        let mut xz = Self::take_ts_registers(&mut self.ts_xregs, n);
        let ok = self.exec_two_state_x_inner(insns, &mut values, &mut xz);
        self.ts_regs = values;
        self.ts_xregs = xz;
        ok
    }

    fn exec_two_state_x_inner(
        &mut self, insns: &[TsInsn], values: &mut [u64], xz: &mut [u64],
    ) -> bool {
        let vp = values.as_mut_ptr();
        let xp = xz.as_mut_ptr();
        macro_rules! v {
            ($i:expr) => {
                (*vp.add($i as usize))
            };
        }
        macro_rules! x {
            ($i:expr) => {
                (*xp.add($i as usize))
            };
        }
        macro_rules! set {
            ($d:expr, $p:expr) => {{
                let (pv, px) = $p;
                v!($d) = pv;
                x!($d) = px;
            }};
        }
        let len = insns.len();
        let mut pc = 0usize;
        while pc < len {
            let insn = &insns[pc];
            pc += 1;
            // SAFETY: the compiler supplies register indices within the
            // detached banks. Neither allocation can move during execution.
            unsafe {
                match insn {
                    TsInsn::LoadSig { d, sig } => set!(*d, self.sig_planes(*sig)),
                    TsInsn::Const { d, v } => set!(*d, (*v, 0)),
                    TsInsn::SigBit { d, sig, bit } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*d, ((v >> bit) & 1, (x >> bit) & 1));
                    }
                    TsInsn::SigRange { d, sig, lo, mask } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*d, ((v >> lo) & mask, (x >> lo) & mask));
                    }
                    TsInsn::SigBitW { d, sig, bit } => {
                        set!(
                            *d,
                            Self::raw_bits_slice(&self.signal_table[*sig as usize], *bit, 1)
                        );
                    }
                    TsInsn::SigRangeW {
                        d,
                        sig,
                        lo,
                        w,
                        mask,
                    } => {
                        let (v, x) =
                            Self::raw_bits_slice(&self.signal_table[*sig as usize], *lo, *w);
                        set!(*d, (v & mask, x & mask));
                    }
                    TsInsn::Bit { d, s, bit } => {
                        set!(*d, ((v!(*s) >> bit) & 1, (x!(*s) >> bit) & 1))
                    }
                    TsInsn::Range { d, s, lo, mask } => {
                        set!(*d, ((v!(*s) >> lo) & mask, (x!(*s) >> lo) & mask))
                    }
                    TsInsn::Xor { d, a, b } => set!(*d, xor_p(v!(*a), x!(*a), v!(*b), x!(*b))),
                    TsInsn::And { d, a, b } => set!(*d, and_p(v!(*a), x!(*a), v!(*b), x!(*b))),
                    TsInsn::Or { d, a, b } => set!(*d, or_p(v!(*a), x!(*a), v!(*b), x!(*b))),
                    TsInsn::Sel { d, c, a, b, m } => {
                        // §11.4.11: a known 1 makes the condition true, whatever
                        // its other bits hold.
                        let p = match t3(v!(*c), x!(*c)) {
                            Some(true) => (v!(*a), x!(*a)),
                            Some(false) => (v!(*b), x!(*b)),
                            None => merge_p(v!(*a), x!(*a), v!(*b), x!(*b), *m),
                        };
                        set!(*d, p);
                    }
                    TsInsn::Not { d, s, mask } => {
                        set!(*d, (!v!(*s) & !x!(*s) & mask, x!(*s) & mask))
                    }
                    TsInsn::XorC { d, s, k } => set!(*d, ((v!(*s) ^ k) & !x!(*s), x!(*s))),
                    TsInsn::MaskEq { d, s, mask, v } => {
                        set!(*d, eq_p(v!(*s) & mask, x!(*s) & mask, *v, 0))
                    }
                    TsInsn::EqC { d, s, k } => set!(*d, eq_p(v!(*s), x!(*s), *k, 0)),
                    TsInsn::Add { d, a, b, mask } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, *mask)
                        } else {
                            (v!(*a).wrapping_add(v!(*b)) & mask, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::AddC { d, s, k, mask } => {
                        let p = if x!(*s) != 0 {
                            (0, *mask)
                        } else {
                            (v!(*s).wrapping_add(*k) & mask, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::Sub { d, a, b, mask } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, *mask)
                        } else {
                            (v!(*a).wrapping_sub(v!(*b)) & mask, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::Mul { d, a, b, mask } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, *mask)
                        } else {
                            (v!(*a).wrapping_mul(v!(*b)) & mask, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::Shl { d, a, b, w, mask } => {
                        let p = if x!(*b) != 0 {
                            (0, *mask)
                        } else {
                            let amt = v!(*b);
                            if amt >= *w as u64 {
                                (0, 0)
                            } else {
                                ((v!(*a) << amt) & mask, (x!(*a) << amt) & mask)
                            }
                        };
                        set!(*d, p);
                    }
                    TsInsn::Shr { d, a, b, w } => {
                        let p = if x!(*b) != 0 {
                            (0, xmask(*w))
                        } else {
                            let amt = v!(*b);
                            if amt >= *w as u64 {
                                (0, 0)
                            } else {
                                (v!(*a) >> amt, x!(*a) >> amt)
                            }
                        };
                        set!(*d, p);
                    }
                    TsInsn::Eq { d, a, b } => set!(*d, eq_p(v!(*a), x!(*a), v!(*b), x!(*b))),
                    TsInsn::Neq { d, a, b } => set!(*d, ne_p(v!(*a), x!(*a), v!(*b), x!(*b))),
                    TsInsn::Lt { d, a, b } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, 1)
                        } else {
                            ((v!(*a) < v!(*b)) as u64, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::Leq { d, a, b } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, 1)
                        } else {
                            ((v!(*a) <= v!(*b)) as u64, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::Gt { d, a, b } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, 1)
                        } else {
                            ((v!(*a) > v!(*b)) as u64, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::Geq { d, a, b } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, 1)
                        } else {
                            ((v!(*a) >= v!(*b)) as u64, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::CmpS {
                        d,
                        a,
                        b,
                        kind,
                        sa,
                        sb,
                    } => {
                        let p = if x!(*a) | x!(*b) != 0 {
                            (0, 1)
                        } else {
                            let xa = ((v!(*a) << *sa) as i64) >> *sa;
                            let yb = ((v!(*b) << *sb) as i64) >> *sb;
                            (
                                match *kind {
                                    0 => xa < yb,
                                    1 => xa <= yb,
                                    2 => xa > yb,
                                    _ => xa >= yb,
                                } as u64,
                                0,
                            )
                        };
                        set!(*d, p);
                    }
                    TsInsn::LoadSigNot { dl, d, sig } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*dl, (v, x));
                        set!(*d, from_t3(not3(t3(v, x))));
                    }
                    TsInsn::SigRangeEqC {
                        dr,
                        d,
                        sig,
                        lo,
                        w,
                        k,
                    } => {
                        let mask = xmask(*w as u32);
                        let (v, x) = self.sig_planes(*sig);
                        let (rv, rx) = ((v >> lo) & mask, (x >> lo) & mask);
                        set!(*dr, (rv, rx));
                        set!(*d, eq_p(rv, rx, *k, 0));
                    }
                    TsInsn::LoadSigLogAnd { dl, sig, d, a, b } => {
                        set!(*dl, self.sig_planes(*sig));
                        set!(*d, from_t3(and3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b)))));
                    }
                    TsInsn::LogNotAnd { dn, s, d, a, b } => {
                        set!(*dn, from_t3(not3(t3(v!(*s), x!(*s)))));
                        set!(*d, and_p(v!(*a), x!(*a), v!(*b), x!(*b)));
                    }
                    TsInsn::LogNotLogAnd { dn, s, d, a, b } => {
                        set!(*dn, from_t3(not3(t3(v!(*s), x!(*s)))));
                        set!(*d, from_t3(and3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b)))));
                    }
                    TsInsn::LogAndStore { d, a, b, sig, mask } => {
                        let (rv, rx) = from_t3(and3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b))));
                        set!(*d, (rv, rx));
                        self.ts_store_xz(*sig as usize, rv & mask, rx & mask);
                    }
                    TsInsn::AndRangeStore {
                        d,
                        a,
                        b,
                        sig,
                        hi,
                        lo,
                    } => {
                        let mask = xmask(*hi - *lo + 1);
                        let (rv, rx) = and_p(v!(*a), x!(*a), v!(*b), x!(*b));
                        set!(*d, (rv, rx));
                        self.ts_range_store_xz(*sig as usize, rv & mask, rx & mask, *lo, *hi);
                    }
                    TsInsn::SigBitNot { db, d, sig, bit } => {
                        let (v, x) = self.sig_planes(*sig);
                        let (bv, bx) = ((v >> bit) & 1, (x >> bit) & 1);
                        set!(*db, (bv, bx));
                        set!(*d, from_t3(not3(t3(bv, bx))));
                    }
                    TsInsn::LoadSig2 { d1, sig1, d2, sig2 } => {
                        set!(*d1, self.sig_planes(*sig1));
                        set!(*d2, self.sig_planes(*sig2));
                    }
                    TsInsn::SigBit2 {
                        d1,
                        sig1,
                        bit1,
                        d2,
                        sig2,
                        bit2,
                    } => {
                        let (v, x) = self.sig_planes(*sig1);
                        set!(*d1, ((v >> bit1) & 1, (x >> bit1) & 1));
                        let (v, x) = self.sig_planes(*sig2);
                        set!(*d2, ((v >> bit2) & 1, (x >> bit2) & 1));
                    }
                    TsInsn::LoadSigBrNz { dl, sig, t } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*dl, (v, x));
                        // Jump unless definite zero, as `BrNz` below.
                        if t3(v, x) != Some(false) {
                            pc = *t as usize;
                            continue;
                        }
                    }
                    TsInsn::BrFalseLoadSig { s, t, dl, sig } => {
                        if t3(v!(*s), x!(*s)) != Some(true) {
                            pc = *t as usize;
                            continue;
                        }
                        set!(*dl, self.sig_planes(*sig));
                    }
                    TsInsn::EqBrFalse { d, a, b, t } => {
                        let (rv, rx) = eq_p(v!(*a), x!(*a), v!(*b), x!(*b));
                        set!(*d, (rv, rx));
                        if t3(rv, rx) != Some(true) {
                            pc = *t as usize;
                            continue;
                        }
                    }
                    TsInsn::EqCBrFalse { d, s, k, t } => {
                        let (rv, rx) = eq_p(v!(*s), x!(*s), *k, 0);
                        set!(*d, (rv, rx));
                        if t3(rv, rx) != Some(true) {
                            pc = *t as usize;
                            continue;
                        }
                    }
                    TsInsn::LoadSigLogOr { dl, sig, d, a, b } => {
                        set!(*dl, self.sig_planes(*sig));
                        set!(*d, from_t3(or3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b)))));
                    }
                    TsInsn::LoadSigAnd { dl, sig, d, a, b } => {
                        set!(*dl, self.sig_planes(*sig));
                        set!(*d, and_p(v!(*a), x!(*a), v!(*b), x!(*b)));
                    }
                    TsInsn::LoadSigRepl {
                        dl,
                        sig,
                        d,
                        w,
                        count,
                    } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*dl, (v, x));
                        set!(
                            *d,
                            (
                                replicate_narrow(v, *w, *count),
                                replicate_narrow(x, *w, *count)
                            )
                        );
                    }
                    TsInsn::LoadSigSigRange {
                        dl,
                        sig,
                        d,
                        sig2,
                        lo,
                        mask,
                    } => {
                        set!(*dl, self.sig_planes(*sig));
                        let (v, x) = self.sig_planes(*sig2);
                        set!(*d, ((v >> lo) & mask, (x >> lo) & mask));
                    }
                    TsInsn::SigRangeAnd {
                        dr,
                        sig,
                        lo,
                        mask,
                        d,
                        a,
                        b,
                    } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*dr, ((v >> lo) & mask, (x >> lo) & mask));
                        set!(*d, and_p(v!(*a), x!(*a), v!(*b), x!(*b)));
                    }
                    TsInsn::SigRangeEq {
                        dr,
                        sig,
                        lo,
                        mask,
                        d,
                        a,
                        b,
                    } => {
                        let (v, x) = self.sig_planes(*sig);
                        set!(*dr, ((v >> lo) & mask, (x >> lo) & mask));
                        set!(*d, eq_p(v!(*a), x!(*a), v!(*b), x!(*b)));
                    }
                    TsInsn::ConstEq { dc, v, d, a, b } => {
                        set!(*dc, (*v, 0));
                        set!(*d, eq_p(v!(*a), x!(*a), v!(*b), x!(*b)));
                    }
                    TsInsn::LogOrStore { d, a, b, sig, mask } => {
                        let (rv, rx) = from_t3(or3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b))));
                        set!(*d, (rv, rx));
                        self.ts_store_xz(*sig as usize, rv & mask, rx & mask);
                    }
                    TsInsn::AndOr {
                        d1,
                        a1,
                        b1,
                        d,
                        a,
                        b,
                    } => {
                        set!(*d1, and_p(v!(*a1), x!(*a1), v!(*b1), x!(*b1)));
                        set!(*d, or_p(v!(*a), x!(*a), v!(*b), x!(*b)));
                    }
                    TsInsn::OrRangeStore {
                        d,
                        a,
                        b,
                        sig,
                        hi,
                        lo,
                    } => {
                        let mask = xmask(*hi - *lo + 1);
                        let (rv, rx) = or_p(v!(*a), x!(*a), v!(*b), x!(*b));
                        set!(*d, (rv, rx));
                        self.ts_range_store_xz(*sig as usize, rv & mask, rx & mask, *lo, *hi);
                    }
                    TsInsn::LogNot { d, s } => set!(*d, from_t3(not3(t3(v!(*s), x!(*s))))),
                    TsInsn::LogAnd { d, a, b } => {
                        set!(*d, from_t3(and3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b)))))
                    }
                    TsInsn::LogOr { d, a, b } => {
                        set!(*d, from_t3(or3(t3(v!(*a), x!(*a)), t3(v!(*b), x!(*b)))))
                    }
                    TsInsn::RedOr { d, s } => set!(*d, from_t3(t3(v!(*s), x!(*s)))),
                    TsInsn::RedAnd { d, s, mask } => {
                        let (sv, sx) = (v!(*s), x!(*s));
                        let p = if !sv & !sx & mask != 0 {
                            (0, 0)
                        } else if sx & mask != 0 {
                            (0, 1)
                        } else {
                            (1, 0)
                        };
                        set!(*d, p);
                    }
                    TsInsn::RedXor { d, s } => {
                        let (sv, sx) = (v!(*s), x!(*s));
                        set!(
                            *d,
                            if sx != 0 {
                                (0, 1)
                            } else {
                                ((sv.count_ones() & 1) as u64, 0)
                            }
                        );
                    }
                    TsInsn::Mod { d, a, b, mask } => {
                        let (av, ax, bv, bx) = (v!(*a), x!(*a), v!(*b), x!(*b));
                        set!(
                            *d,
                            if (ax | bx) != 0 || bv == 0 {
                                (0, *mask)
                            } else {
                                ((av % bv) & mask, 0)
                            }
                        );
                    }
                    TsInsn::Div { d, a, b, mask } => {
                        let (av, ax, bv, bx) = (v!(*a), x!(*a), v!(*b), x!(*b));
                        set!(
                            *d,
                            if (ax | bx) != 0 || bv == 0 {
                                (0, *mask)
                            } else {
                                ((av / bv) & mask, 0)
                            }
                        );
                    }
                    TsInsn::Negate { d, s, mask } => {
                        let (sv, sx) = (v!(*s), x!(*s));
                        set!(
                            *d,
                            if sx != 0 {
                                (0, *mask)
                            } else {
                                ((!sv).wrapping_add(1) & mask, 0)
                            }
                        );
                    }
                    TsInsn::AShr { d, s, amt, w } => {
                        let m = if *w >= 64 { u64::MAX } else { (1u64 << *w) - 1 };
                        let (sv, sx) = (v!(*s), x!(*s));
                        let n = v!(*amt);
                        // An unknown amount, or an unknown sign bit, poisons the
                        // sign-fill (4-state yields all-X for either). An unknown
                        // sign bit only matters when a sign-fill is actually
                        // needed (`n > 0`): `x >>> 0` is `x`, never poisoned.
                        let amtx = x!(*amt) != 0;
                        let signx = (n > 0) && (*w > 0) && ((sx >> (*w - 1)) & 1) != 0;
                        if amtx || signx {
                            set!(*d, (0, m));
                        } else {
                            let sign = (*w > 0) && ((sv >> (*w - 1)) & 1) != 0;
                            let (rv, rx) = if n >= *w as u64 {
                                if sign { (m, 0) } else { (0, 0) }
                            } else {
                                let vac = (*w as u64) - n;
                                let fill = if sign && vac < 64 {
                                    ((1u64 << n).wrapping_sub(1)) << vac
                                } else {
                                    0
                                };
                                (((sv >> n) | fill) & m, (sx >> n) & m)
                            };
                            set!(*d, (rv, rx));
                        }
                    }
                    TsInsn::RangeSelW { d, s, i, w, down, mask } => {
                        let idx = v!(*i) as i64;
                        // An unknown index poisons the whole result.
                        if x!(*i) != 0 {
                            set!(*d, (0, *mask));
                        } else {
                            let mut lo = if *down { idx - (*w as i64 - 1) } else { idx };
                            if lo < 0 {
                                lo = 0;
                            }
                            // An index whose low bit is at or beyond the base
                            // word's 64 bits reads x, matching the reference.
                            if (lo as u64) < 64 {
                                set!(*d, ((v!(*s) >> lo as u64) & mask, (x!(*s) >> lo as u64) & mask));
                            } else {
                                set!(*d, (0, *mask));
                            }
                        }
                    }
                    TsInsn::Concat { d, parts } => {
                        // §11.4.12: preserve both planes of a full-word
                        // first part without shifting zero by 64.
                        let (mut av, mut ax) =
                            parts.first().map_or((0, 0), |&(r, _)| (v!(r), x!(r)));
                        for &(r, w) in parts.iter().skip(1) {
                            // A 64-bit later part follows only zero-width
                            // parts (`{{0{b}}, word}`): it IS the result.
                            if w >= 64 {
                                av = v!(r);
                                ax = x!(r);
                            } else {
                                av = (av << w) | v!(r);
                                ax = (ax << w) | x!(r);
                            }
                        }
                        set!(*d, (av, ax));
                    }
                    TsInsn::Concat2 { d, a, wa: _, b, wb } => {
                        set!(*d, ((v!(*a) << *wb) | v!(*b), (x!(*a) << *wb) | x!(*b)))
                    }
                    TsInsn::Concat3 {
                        d,
                        a,
                        wa: _,
                        b,
                        wb,
                        c,
                        wc,
                    } => {
                        let av = ((v!(*a) << *wb) | v!(*b)) << *wc | v!(*c);
                        let ax = ((x!(*a) << *wb) | x!(*b)) << *wc | x!(*c);
                        set!(*d, (av, ax));
                    }
                    TsInsn::Mask { d, mask } => {
                        v!(*d) &= mask;
                        x!(*d) &= mask;
                    }
                    TsInsn::Repl { d, s, w, count } => {
                        set!(
                            *d,
                            (
                                replicate_narrow(v!(*s), *w, *count),
                                replicate_narrow(x!(*s), *w, *count)
                            )
                        )
                    }
                    TsInsn::Abort => return false,
                    TsInsn::BitDyn { d, s, i, w } => {
                        let p = if x!(*i) != 0 || v!(*i) >= *w as u64 {
                            (0, 1)
                        } else {
                            let idx = v!(*i);
                            ((v!(*s) >> idx) & 1, (x!(*s) >> idx) & 1)
                        };
                        set!(*d, p);
                    }
                    // ---- control ----
                    TsInsn::BrSigFalse { sig, bit, t } => {
                        let (v, x) = if *bit == u32::MAX {
                            self.signal_table[*sig as usize].raw_bits()
                        } else {
                            Self::raw_bits_slice(&self.signal_table[*sig as usize], *bit as u16, 1)
                        };
                        if t3(v, x) != Some(true) {
                            pc = *t as usize;
                            continue;
                        }
                    }
                    TsInsn::BrFalse { s, t } => {
                        if t3(v!(*s), x!(*s)) != Some(true) {
                            pc = *t as usize;
                            continue;
                        }
                    }
                    // §12.4: `BranchUnlessZero` (the fused `LogNot` +
                    // `BranchIfFalse` of `if (!r)`) jumps unless the
                    // condition is a definite 0, as in the four-state VM,
                    // the JIT and the AOT code: `!r` with r = x is x, which
                    // is false, so the branch to the else arm is taken.
                    // Jumping only on a definite 1 ran the then-arm on x.
                    TsInsn::BrNz { s, t } => {
                        if t3(v!(*s), x!(*s)) != Some(false) {
                            pc = *t as usize;
                            continue;
                        }
                    }
                    TsInsn::Jmp { t } => {
                        pc = *t as usize;
                        continue;
                    }
                    // This executor has no bail path; stop the run here.
                    TsInsn::JmpPoll { t } => {
                        if loop_stop_requested() {
                            self.take_interrupt();
                            return true;
                        }
                        pc = *t as usize;
                        continue;
                    }
                    TsInsn::CaseJmp { s, cj } => {
                        pc = if x!(*s) != 0 {
                            cj.default as usize
                        } else {
                            cj.table.get(v!(*s) as usize).copied().unwrap_or(cj.default) as usize
                        };
                        continue;
                    }
                    TsInsn::CaseMaskJmp { s, mj: cm } => {
                        let (mask, lo, wmask, mj) = (&cm.mask, &cm.lo, &cm.wmask, &cm.mj);
                        pc = if x!(*s) & *mask != 0 {
                            mj.xz_path as usize
                        } else {
                            mj.table[(((v!(*s) & *mask) >> *lo) & *wmask) as usize] as usize
                        };
                        continue;
                    }
                    // ---- dynamic index ----
                    TsInsn::SigRangeDyn {
                        d,
                        sig,
                        i,
                        w,
                        sw,
                        mask,
                    } => {
                        let lo = v!(*i);
                        let p = if x!(*i) != 0 || lo.saturating_add(*w as u64) > *sw as u64 {
                            (0, *mask)
                        } else {
                            let (v, x) = Self::raw_bits_slice(
                                &self.signal_table[*sig as usize],
                                lo as u16,
                                *w,
                            );
                            (v & mask, x & mask)
                        };
                        set!(*d, p);
                    }
                    TsInsn::RangeStoreDyn {
                        sig,
                        i,
                        s,
                        iw,
                        w,
                        sw,
                        mask,
                    }
                    | TsInsn::RangeStoreNbaDyn {
                        sig,
                        i,
                        s,
                        iw,
                        w,
                        sw,
                        mask,
                    } => {
                        // §11.5.1: only the bits inside the signal are
                        // written. This executor can't bail, so it clips.
                        let base = if *iw == 0 {
                            i64::try_from(v!(*i)).unwrap_or(i64::MAX)
                        } else {
                            let sh = 64 - u32::from(*iw);
                            ((v!(*i) << sh) as i64) >> sh
                        };
                        let end = base.saturating_add(*w as i64).min(*sw as i64);
                        let lo = base.max(0);
                        if x!(*i) == 0 && lo < end {
                            let cut = (lo - base) as u32;
                            let keep = u64::MAX >> (64 - (end - lo));
                            let (pv, px) = (
                                (v!(*s) & mask) >> cut & keep,
                                (x!(*s) & mask) >> cut & keep,
                            );
                            let (id, lo, hi) = (*sig as usize, lo as u32, end as u32 - 1);
                            let nba = matches!(insn, TsInsn::RangeStoreNbaDyn { .. });
                            match (nba, *sw > 64) {
                                (false, true) => self.ts_wide_range_store(id, lo, hi, pv, px),
                                (false, false) => self.ts_range_store_xz(id, pv, px, lo, hi),
                                (true, true) => self.ts_wide_range_store_nba_xz(id, lo, hi, pv, px),
                                (true, false) => self.ts_range_store_nba_xz(id, lo, hi, pv, px),
                            }
                        }
                    }
                    TsInsn::BitStoreDyn { sig, i, s, w }
                    | TsInsn::BitStoreNbaDyn { sig, i, s, w } => {
                        let idx = v!(*i);
                        if x!(*i) == 0 && idx < *w as u64 {
                            let (bv, bx) = (v!(*s) & 1, x!(*s) & 1);
                            let (id, b) = (*sig as usize, idx as u32);
                            let nba = matches!(insn, TsInsn::BitStoreNbaDyn { .. });
                            match (nba, *w > 64) {
                                (false, true) => self.ts_wide_range_store(id, b, b, bv, bx),
                                (false, false) => self.ts_range_store_xz(id, bv, bx, b, b),
                                (true, true) => self.ts_wide_range_store_nba_xz(id, b, b, bv, bx),
                                (true, false) => self.ts_range_store_nba_xz(id, b, b, bv, bx),
                            }
                        }
                    }
                    // ---- stores ----
                    TsInsn::Store { sig, s, mask } => {
                        self.ts_store_xz(*sig as usize, v!(*s) & mask, x!(*s) & mask);
                    }
                    TsInsn::RangeStore {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    } => {
                        self.ts_range_store_xz(
                            *sig as usize,
                            v!(*s) & mask,
                            x!(*s) & mask,
                            *lo,
                            *hi,
                        );
                    }
                    TsInsn::StoreNba { sig, s, w, mask } => {
                        self.ts_store_nba_xz(*sig as usize, v!(*s) & mask, x!(*s) & mask, *w);
                    }
                    TsInsn::ConstStoreNba { sig, v, w } => self.ts_store_nba(*sig as usize, *v, *w),
                    TsInsn::RangeStoreNba {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    } => {
                        self.ts_range_store_nba_xz(
                            *sig as usize,
                            *lo,
                            *hi,
                            v!(*s) & mask,
                            x!(*s) & mask,
                        );
                    }
                    TsInsn::RangeStoreW {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    } => {
                        self.ts_wide_range_store(
                            *sig as usize,
                            *lo,
                            *hi,
                            v!(*s) & mask,
                            x!(*s) & mask,
                        );
                    }
                    TsInsn::RangeStoreNbaW {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    } => {
                        self.ts_wide_range_store_nba_xz(
                            *sig as usize,
                            *lo,
                            *hi,
                            v!(*s) & mask,
                            x!(*s) & mask,
                        );
                    }
                    TsInsn::ConstStoreX { sig, v, x } => self.ts_store_xz(*sig as usize, *v, *x),
                    TsInsn::RangeStoreX(p) => {
                        self.ts_range_store_xz(p.sig as usize, p.v, p.x, p.lo, p.hi);
                    }
                    TsInsn::RangeStoreXW(p) => {
                        self.ts_wide_range_store(p.sig as usize, p.lo, p.hi, p.v, p.x);
                    }
                    TsInsn::RangeFillW { sig, hi, lo, bit } => {
                        self.ts_wide_range_fill(*sig as usize, *lo, *hi, *bit);
                    }
                    TsInsn::RangeFillNbaW { sig, hi, lo, bit } => {
                        self.ts_wide_range_fill_nba(*sig as usize, *lo, *hi, *bit);
                    }
                    TsInsn::RangeFillXW { sig, hi, lo, v } => {
                        self.ts_wide_range_fill_xz(*sig as usize, *lo, *hi, *v);
                    }
                    TsInsn::RangeFillNbaXW { sig, hi, lo, v } => {
                        self.ts_wide_range_fill_nba_xz(*sig as usize, *lo, *hi, *v);
                    }
                    TsInsn::ConstStoreNbaX(p) => {
                        let w = p.hi.saturating_sub(p.lo) + 1;
                        self.ts_store_nba_xz(p.sig as usize, p.v, p.x, w);
                    }
                    TsInsn::DropXz { r } => {
                        let (rv, rx) = (v!(*r), x!(*r));
                        set!(*r, (rv & !rx, 0));
                    }
                    // ---- array elements (§7.4.6 / §11.5.1: an x or out-of-range
                    // index reads all-x and writes nothing) ----
                    TsInsn::ElemLoad(op) => {
                        let ew = if op.w > 0 {
                            op.w
                        } else if is_packed_id(op.first) {
                            self.packed.width(op.first)
                        } else {
                            self.signal_widths[op.first]
                        };
                        let i = v!(op.idx) as i64;
                        let p = if x!(op.idx) != 0 || i < op.lo || i > op.hi {
                            (0, if op.two_state { 0 } else { xmask(ew) })
                        } else {
                            let eid = op.first + (i - op.lo) as usize;
                            if is_packed_id(eid) {
                                let (v, x, _) = self.packed.raw(eid);
                                (v, x)
                            } else {
                                self.signal_table[eid].raw_bits()
                            }
                        };
                        set!(op.s, p);
                    }
                    TsInsn::ElemStore(op) | TsInsn::ElemStoreNba(op) => {
                        let i = v!(op.idx) as i64;
                        if x!(op.idx) == 0 && i >= op.lo && i <= op.hi {
                            let eid = op.first + (i - op.lo) as usize;
                            let (pv, px) = (v!(op.s) & op.mask, x!(op.s) & op.mask);
                            if matches!(insn, TsInsn::ElemStoreNba(..)) {
                                self.ts_store_nba_xz(eid, pv, px, op.w);
                            } else {
                                self.ts_store_xz(eid, pv, px);
                            }
                        }
                    }
                    TsInsn::ElemStoreNbaFromSig(f) => {
                        let op = &f.op;
                        let (sv, sx) = self.signal_table[f.sig as usize].raw_bits();
                        set!(f.dl, (sv, sx));
                        let i = v!(op.idx) as i64;
                        if x!(op.idx) == 0 && i >= op.lo && i <= op.hi {
                            let eid = op.first + (i - op.lo) as usize;
                            self.ts_store_nba_xz(eid, sv & op.mask, sx & op.mask, op.w);
                        }
                    }
                    TsInsn::NbaFromElem(op) | TsInsn::WNbaFromElem(op) => {
                        let (iv, ix) = self.sig_planes(op.idx_sig);
                        let i = iv as i64;
                        if ix != 0 || i < op.lo || i > op.hi {
                            let mut v = if op.two_state {
                                Value::zero(op.w.max(1))
                            } else {
                                Value::new(op.w.max(1))
                            };
                            v.is_signed = self
                                .signal_signed
                                .get(op.dst as usize)
                                .copied()
                                .unwrap_or(false);
                            self.ts_store_nba_val(op.dst as usize, v);
                        } else {
                            let eid = op.first + (i - op.lo) as usize;
                            if matches!(insn, TsInsn::WNbaFromElem(..)) {
                                let mut v = if is_packed_id(eid) {
                                    self.packed.read(eid)
                                } else {
                                    self.signal_table[eid].clone()
                                };
                                v.is_signed = self
                                    .signal_signed
                                    .get(op.dst as usize)
                                    .copied()
                                    .unwrap_or(false);
                                self.ts_store_nba_val(op.dst as usize, v);
                            } else {
                                let (ev, ex) = if is_packed_id(eid) {
                                    let (v, x, _) = self.packed.raw(eid);
                                    (v, x)
                                } else {
                                    self.signal_table[eid].raw_bits()
                                };
                                let m = xmask(op.w);
                                self.ts_store_nba_xz(op.dst as usize, ev & m, ex & m, op.w);
                            }
                        }
                    }
                    // Hazard saves exist for the abort path; this executor
                    // never aborts.
                    TsInsn::SaveSig { .. } | TsInsn::SaveSigW { .. } => {}
                    TsInsn::CovHit(c) => self.ts_cov_hit(*c),
                    // This executor has no bail path; stop the run here.
                    TsInsn::LoopPoll => {
                        if loop_stop_requested() {
                            self.take_interrupt();
                            return true;
                        }
                    }
                    TsInsn::Fallback(..)
                    | TsInsn::QualViolation(..)
                    | TsInsn::QualCheck(..)
                    | TsInsn::DivS { .. }
                    | TsInsn::WaitEdge { .. }
                    | TsInsn::WaitDelayRaw { .. }
                    | TsInsn::WaitDelayInt { .. }
                    | TsInsn::WRedOr { .. }
                    | TsInsn::WRedAnd { .. }
                    | TsInsn::WSel { .. }
                    | TsInsn::WLoadSig { .. }
                    | TsInsn::WConst { .. }
                    | TsInsn::WXor { .. }
                    | TsInsn::WAnd { .. }
                    | TsInsn::WOr { .. }
                    | TsInsn::WNot { .. }
                    | TsInsn::WRange { .. }
                    | TsInsn::WAShr { .. }
                    | TsInsn::RangeFromW { .. }
                    | TsInsn::BitFromW { .. }
                    | TsInsn::WConcat { .. }
                    | TsInsn::WMask { .. }
                    | TsInsn::WFromN { .. }
                    | TsInsn::NFromW { .. }
                    | TsInsn::WStore { .. }
                    | TsInsn::WStoreNba { .. }
                    | TsInsn::WRangeStore { .. }
                    | TsInsn::WRangeStoreNba { .. }
                    | TsInsn::WSigRange { .. }
                    | TsInsn::WRepl { .. }
                    | TsInsn::WElemLoad(..)
                    | TsInsn::WElemStore(..)
                    | TsInsn::WElemStoreNba(..)
                    // Real blocks stay off this executor (`tsx_insn_ok`).
                    | TsInsn::FAdd { .. }
                    | TsInsn::FSub { .. }
                    | TsInsn::FMul { .. }
                    | TsInsn::FDiv { .. }
                    | TsInsn::FAddC { .. }
                    | TsInsn::FSubC { .. }
                    | TsInsn::FMulC { .. }
                    | TsInsn::FCmp { .. }
                    | TsInsn::FNeg { .. }
                    | TsInsn::FNz { .. }
                    | TsInsn::IToF { .. }
                    | TsInsn::FToI { .. }
                    | TsInsn::FMath { .. }
                    | TsInsn::RealTime { .. }
                    | TsInsn::TimeInt { .. }
                    | TsInsn::FStore { .. }
                    | TsInsn::FStoreNba { .. }
                    | TsInsn::FElemStore(..)
                    | TsInsn::DelayNba(..) => return false,
                }
            }
        }
        true
    }
}
