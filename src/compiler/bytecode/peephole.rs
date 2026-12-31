//! Peephole passes over compiled instruction streams.

use super::*;
use std::collections::{HashMap, HashSet};

/// Exactly the width and signedness the register a `dest`-defining `insn`
/// produces, when both are determinable without evaluating. Returns `None`
/// (no tracking) whenever either is uncertain — under-tracking only makes the
/// peephole's strength-reduction folds more conservative, never wrong.
///
/// Mirrors the §11.8 width/signedness rules the VM applies: binary int ops
/// take the max operand width and are signed only if BOTH operands signed,
/// shifts/power take the magnitude operand's width/sign, comparisons and
/// logical/reduction ops yield unsigned 1-bit, and a concat/replicate/select
/// is unsigned (select width = max arm width; sign tracked only when both arms
/// agree).
fn measure_ws(
    insn: &Insn,
    ws: &HashMap<RegId, u32>,
    sg: &HashMap<RegId, bool>,
    signal_widths: &[u32],
) -> Option<(u32, bool)> {
    use Insn::*;
    let w = |r: RegId| ws.get(&r).copied();
    let sgn = |r: RegId| sg.get(&r).copied();
    // max-width binary int op, signed iff both signed. Both operands' exact
    // widths must be known to give an exact result width: an unknown operand
    // (None) propagates, so the reduction stays conservative rather than
    // silently taking the other operand's width (which could mis-state a
    // wider/narrower result).
    let max2 = |a: RegId, b: RegId| Some((w(a)?.max(w(b)?), sgn(a)? && sgn(b)?));
    match insn {
        LoadConst(_, k) => Some((k.width, k.is_signed)),
        LoadSignal(_, sig) => {
            let width = signal_widths.get(*sig as usize).copied()?;
            Some((width, matches!(insn, LoadSignalSigned(..))))
        }, LoadSignalSigned(_, sig) => {
            let width = signal_widths.get(*sig as usize).copied()?;
            Some((width, matches!(insn, LoadSignalSigned(..))))
        }
        // LoadProcessLocal / LoadStaticLocal / LoadProcessStatus / Resize /
        // Range/bit selects / LoadArrayElem / LoadDynElem / Format / StrOp /
        // CaseLut / LoadSignalRange: width or sign not determinable here.
        Add(_, a, b) => {
            max2(*a, *b)
        }, Sub(_, a, b) => {
            max2(*a, *b)
        }, Mul(_, a, b) => {
            max2(*a, *b)
        }, Div(_, a, b) => {
            max2(*a, *b)
        }, Mod(_, a, b) => {
            max2(*a, *b)
        }, BitAnd(_, a, b) => {
            max2(*a, *b)
        }, BitOr(_, a, b) => {
            max2(*a, *b)
        }, BitXor(_, a, b) => {
            max2(*a, *b)
        }, BitXnor(_, a, b) => {
            max2(*a, *b)
        }
        Pow(_, a, _) => Some((w(*a)?, sgn(*a)?)), Shl(_, a, _) => Some((w(*a)?, sgn(*a)?)), Shr(_, a, _) => Some((w(*a)?, sgn(*a)?)), AShr(_, a, _) => Some((w(*a)?, sgn(*a)?)), BitNot(_, a) => Some((w(*a)?, sgn(*a)?)), Negate(_, a) => Some((w(*a)?, sgn(*a)?)), DropXz(a) => Some((w(*a)?, sgn(*a)?)),
        Move(_, src) => Some((w(*src)?, sgn(*src)?)),
        MoveResize(_, src, wd) => Some((*wd, sgn(*src)?)),
        SetSigned(_) => None, ClearSigned(_) => None, RealToInt(_) => None,
        Eq(..) => Some((1, false)), Neq(..) => Some((1, false)), CaseEq(..) => Some((1, false)), CasezEq(..) => Some((1, false)), CasexEq(..) => Some((1, false)), Lt(..) => Some((1, false)), Leq(..) => Some((1, false)), Gt(..) => Some((1, false)), Geq(..) => Some((1, false)), LogAnd(..) => Some((1, false)), LogOr(..) => Some((1, false)), LogNot(..) => Some((1, false)), ReduceAnd(..) => Some((1, false)), ReduceOr(..) => Some((1, false)), ReduceXor(..) => Some((1, false)),
        Insn::Select(b_select) => {let (_, _, a, b) = (&b_select.dest, &b_select.cond, &b_select.r#then, &b_select.r#else);
            if b_select.kind != SelectKind::Bits {
                return None;
            }
            let wa = w(*a)?;
            let wb = w(*b)?;
            let sa = sgn(*a)?;
            if sa != sgn(*b)? {
                return None;
            }
            Some((wa.max(wb), sa))
        }
        Concat(_, parts) => {
            let mut tw = 0u32;
            for &p in parts.iter() {
                tw = tw.checked_add(w(p)?)?;
            }
            Some((tw, false))
        }
        Replicate(_, src, n) => Some((w(*src)?.saturating_mul(*n as u32), false)),
        Insn::BinOpConst(b_bin_op_const) => {let (_, _sr, k, _) = (&b_bin_op_const.dest, &b_bin_op_const.src, &b_bin_op_const.val, &b_bin_op_const.kind);
            Some((w(*_sr).map(|x| x.max(k.width))?, sgn(*_sr)? && k.is_signed))
        }
        // Everything else this loop treats as a 1-reg define is opaque.
        _ => None,
    }
}

/// Is this definition provably 2-state (x/z-free)? A register is ``2-state''
/// only when we can prove it never holds an unknown bit: a known-clean
/// constant, a `DropXz`/`RealToInt` (which discard x/z by construction), an
/// in-place value-preserving op over an already-proven-2-state dest, or an
/// operator whose every source is itself proven 2-state. A live signal load,
/// call, array/process/queue load — or any op over an unknown source — is NOT
/// provable regardless of the runtime value, so the §11.4.3 algebraic
/// reductions (`x+0->x`, `x*1->x`, `x*0->0`, unsigned `x/2^k->>>k`, ...) stay
/// sound. Conservative: under-proving only disables folds, never changes a
/// result.
fn define_is_2state(insn: &Insn, known_2state: &HashSet<RegId>) -> bool {
    use Insn::*;
    let s = |r: RegId| known_2state.contains(&r);
    match insn {
        LoadConst(_, k) => !k.has_xz(),
        DropXz(_) | RealToInt(_) => true,
        Move(_, src) => s(*src),
        MoveResize(_, src, _) => s(*src),
        // In-place value-preserving ops keep a proven-2-state dest 2-state.
        Resize(a, _) | SetSigned(a) | ClearSigned(a) => s(*a),
        Add(_, l, r) | Sub(_, l, r) | Mul(_, l, r)
        | BitAnd(_, l, r) | BitOr(_, l, r) | BitXor(_, l, r) | BitXnor(_, l, r)
        | LogAnd(_, l, r) | LogOr(_, l, r) | Eq(_, l, r) | Neq(_, l, r)
        | CaseEq(_, l, r) | CasezEq(_, l, r) | CasexEq(_, l, r)
        | Lt(_, l, r) | Leq(_, l, r) | Gt(_, l, r) | Geq(_, l, r)
        | Shl(_, l, r) | Shr(_, l, r) | AShr(_, l, r) => s(*l) && s(*r),
        BitNot(_, a) | LogNot(_, a) | Negate(_, a) | ReduceAnd(_, a) | ReduceOr(_, a)
        | ReduceXor(_, a) => s(*a),
        // Zero divisors and invalid powers can produce X from known operands.
        Div(..) | Mod(..) | Pow(..) => false,
        Insn::Select(sel) => {
            sel.kind == SelectKind::Bits && s(sel.cond) && s(sel.r#then) && s(sel.r#else)
        }
        Replicate(_, src, _) => s(*src),
        _ => false,
    }
}

impl<'a> BytecodeCompiler<'a> {
    /// Does `insn` read register `r`? Conservative: unknown/AST-fallback
    /// instructions report `true`. Used by the fuse peephole's liveness
    /// check — a wrong `false` here would fuse away a load whose register
    /// is still consumed later, so every variant must be enumerated.
    /// (pub(crate): the FSM native generator in `aot.rs` uses this to prove
    /// a Real tick literal feeds only a delay wait.)
    pub(crate) fn insn_reads_reg(insn: &Insn, r: RegId) -> bool {
        let mut hit = false;
        !Self::insn_read_regs(insn, &mut |x| hit |= x == r) || hit
    }

    /// Every register occurrence `insn` reads (one read twice is reported
    /// twice). Returns `false` for the AST fallbacks, which may read any
    /// register. `insn_reads_reg` is defined through this, so the two cannot
    /// disagree.
    pub(crate) fn insn_read_regs(insn: &Insn, f: &mut impl FnMut(RegId)) -> bool {
        match insn {
            // §7.4, §7.5: a frame-array operation reads its index, size and
            // value registers.
            Insn::FrameArray(op) => op.read_regs(f),
            Insn::WaitDelayReg(d) => f(*d),
            Insn::WaitEdge(..) => {}, Insn::CovHit(..) => {}
            // #1920: reads exactly the predicate register.
            Insn::AssertImm(p, ..) => f(*p),
            Insn::QualViolation(..) => {}
            Insn::QualCheck(d) => d.regs.iter().for_each(|&r| f(r)),
            Insn::CmpBranch(b_cmp_branch) => {let (_, l, rr, _, _) = (&b_cmp_branch.kind, &b_cmp_branch.l, &b_cmp_branch.r, &b_cmp_branch.r#tmp, &b_cmp_branch.target);
                f(*l);
                f(*rr);
            }
            Insn::MoveResize(_, s, _) => f(*s),
            Insn::CmpBranchConst(d) => f(d.src),
            Insn::CaseLut(b_case_lut) => { let (_, src, _, _) = (&b_case_lut.dest, &b_case_lut.base, &b_case_lut.table, &b_case_lut.default); f(*src)},
            Insn::CaseJump(src, _) => f(*src),
            Insn::CaseMaskJump(src, _) => f(*src),
            Insn::Format(_, fs) => fs.args.iter().for_each(|&a| f(a)),
            // §21.3.1: the descriptor, then the template's arguments.
            Insn::FormatWrite(d) => {
                if let Some(fd) = d.fd { f(fd); }
                d.fmt.args.iter().for_each(|&a| f(a));
            }
            Insn::StrOp(b_str_op) => { let (_, _, args) = (&b_str_op.dest, &b_str_op.kind, &b_str_op.args); args.iter().for_each(|&a| f(a))},
            Insn::BlockingAssignString(_, v) => f(*v),
            Insn::AppendStruct(h, _, _) => {f(*h);}
            Insn::NewSequence(h, n, _) => {f(*h); f(*n);}
            Insn::InsideEq(_, a, b) => { f(*a); f(*b); }
            Insn::ClassParameter(..) => {}
            Insn::FlushChannels(fd) => {
                if let Some(r) = fd { f(*r); }
            }
            Insn::Urandom(..) => {}
            Insn::DynamicBits(..) => {}
            Insn::BitQuery(_, s, _) => f(*s),
            Insn::LoadProcessStatus(_d, h) => {
                f(*h);
            }
            Insn::LoadSignalRangeDyn(b_load_signal_range_dyn) => { let (_, _, lo, _) = (&b_load_signal_range_dyn.dest, &b_load_signal_range_dyn.signal_id, &b_load_signal_range_dyn.lo_reg, &b_load_signal_range_dyn.width); f(*lo)},
            Insn::LoadConst(..)
            | Insn::LoadSignal(..)
            | Insn::LoadSignalSigned(..)
            | Insn::LoadProcessLocal(..)
            | Insn::LoadStaticLocal(..)
            | Insn::MethodStaticUnset(..)
            | Insn::LoadMethodStatic(..)
            | Insn::LoadSignalRange(..)
            | Insn::LoadSignalBit(..)
            | Insn::NbaAssignConst(..)
            | Insn::BranchIfSignalFalse(..)
            // Reads its index straight out of the signal table; no registers.
            | Insn::NbaAssignArrayRead(..)
            // §20.3: a time read reads the clock, no registers.
            | Insn::ScopedTime(..)
            | Insn::TimeRead(..)
            | Insn::Jump(..)
            | Insn::Nop => {}
            Insn::BranchUnlessZero(c, _) => f(*c),
            // In-place mutators read their register.
            Insn::Resize(a, _) => f(*a), Insn::SetSigned(a) => f(*a), Insn::ClearSigned(a) => f(*a), Insn::DropXz(a) => f(*a), Insn::RealToInt(a) => f(*a),
            // Class-member access: Load reads the handle; Store reads the
            // handle AND the stored value register.
            Insn::LoadClassMember(d) | Insn::StoreClassMember(d) => {
                if let Some(idx) = d.cell.as_ref().and_then(|c| c.index) {
                    f(idx);
                }
                if matches!(insn, Insn::StoreClassMember(_)) {
                    f(d.reg0);
                }
                f(d.reg1);
            }
            Insn::CallMethod(d) => {
                f(d.handle_reg);
                for x in d.arg_start as usize..d.arg_start as usize + d.n_args as usize {
                    f(x as RegId);
                }
            }
            Insn::CallScopedMethod(d) => {
                f(d.this_reg);
                for x in d.arg_start as usize..d.arg_start as usize + d.n_args as usize {
                    f(x as RegId);
                }
            }
            Insn::ConstructObject(d) => {
                for x in d.arg_start as usize..d.arg_start as usize + d.n_args as usize {
                    f(x as RegId);
                }
            }
            Insn::ShallowCopy(_, s) => f(*s),
            // Step 9h: a class-scope static call reads its arg range only.
            Insn::CallStaticScoped(d) => {
                for x in d.arg_start as usize..d.arg_start as usize + d.n_args as usize {
                    f(x as RegId);
                }
            }
            // class-perf P2: a free-function call reads its arg range only.
            Insn::CallFreeFunction(d) => {
                for x in d.arg_start as usize..d.arg_start as usize + d.n_args as usize {
                    f(x as RegId);
                }
            }
            // class-perf collection-return: a contiguous arg range read.
            Insn::RetCollection(a, n) => {
                for x in *a as usize..*a as usize + *n as usize {
                    f(x as RegId);
                }
            }
            // class-perf collection-return store: reads the call's result.
            Insn::AssignPendingColl(d) => f(d.src),
            // Step 9g: a static-property READ has no register inputs.
            Insn::LoadClassStatic(..) => {}
            Insn::StoreClassStatic(_, src) => f(*src),
            Insn::StoreStaticLocal(d) | Insn::StoreMethodStatic(d) => f(d.src),
            Insn::CallCollMethod(d) => {
                f(d.handle_reg);
                for x in d.arg_start as usize..d.arg_start as usize + d.n_args as usize {
                    f(x as RegId);
                }
            }
            // Collection element access: Load reads handle + index; Store
            // reads handle + index + value.
            Insn::LoadCollElem(d) => {
                if let Some(regs)=&d.fixed_prefix {for r in regs.iter(){f(*r)}}
                if let Some(r)=d.row {f(r)}
                f(d.handle_reg);
                f(d.index_reg);
            }
            Insn::NbaMember(r,_)=>f(*r),
            Insn::StoreCollElem(d) => {
                if let Some(regs)=&d.fixed_prefix {for r in regs.iter(){f(*r)}}
                if let Some(p) = &d.packed {
                    f(p.original);
                    f(p.select);
                }
                f(d.handle_reg);
                f(d.index_reg);
                f(d.value_reg);
            }
            // Compiled foreach: ForeachKeys reads only the handle;
            // ForeachNext WRITES its var register (and the ok flag) — the
            // liveness check must not fuse away its load.
            Insn::ForeachKeys(d) => {f(d.handle_reg); if let Some(r)=d.row {f(r)}},
            Insn::ForeachNext(..) => {}
            // `$cast`: reads the source (and, for the register route, the
            // dest slot's current value for the width fit); the Member route
            // also reads the base handle.
            Insn::Cast(b_cast) => {let (c, _, s) = (&b_cast.insn, &b_cast.dest, &b_cast.src);
                let (dest, s) = (&c.dest, s);
                f(*s);
                match dest {
                    CastDest::Reg(d) => f(*d),
                    CastDest::Member(h, _) => f(*h),
                    CastDest::Scope => {}
                }
            }
            Insn::Pow(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Add(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Sub(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Mul(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Div(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Mod(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::BitAnd(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::BitOr(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::BitXor(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::BitXnor(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::LogAnd(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::LogOr(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Eq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Neq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::CaseEq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::CasezEq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::CasexEq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Lt(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Leq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Gt(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Geq(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Shl(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::Shr(_, l, rr) => {
                f(*l);
                f(*rr);
            }, Insn::AShr(_, l, rr) => {
                f(*l);
                f(*rr);
            }
            Insn::BitNot(_, s) => f(*s), Insn::LogNot(_, s) => f(*s), Insn::Negate(_, s) => f(*s), Insn::ReduceAnd(_, s) => f(*s), Insn::ReduceOr(_, s) => f(*s), Insn::ReduceXor(_, s) => f(*s), Insn::Move(_, s) => f(*s), Insn::Replicate(_, s, _) => f(*s),
            // Its other operand is the embedded constant, not a register.
            Insn::BinOpConst(b_bin_op_const1) => { let (_, s, _, _) = (&b_bin_op_const1.dest, &b_bin_op_const1.src, &b_bin_op_const1.val, &b_bin_op_const1.kind); f(*s)},
            Insn::BinOpConstAdd2(a) => {
                f(a.s1);
                f(a.s2);
            }
            Insn::BitSelect(_, b, i) => {
                f(*b);
                f(*i);
            }
            Insn::BitSelectConst(_, b, _) => f(*b),
            Insn::RangeSelect(b_range_select) => {let (_, b, l, rr) = (&b_range_select.dest, &b_range_select.base, &b_range_select.left, &b_range_select.right);
                f(*b);
                f(*l);
                f(*rr);
            }
            Insn::RangeSelectW(b_range_select_w) => {let (_, b, i, _, _) = (&b_range_select_w.dest, &b_range_select_w.base, &b_range_select_w.idx, &b_range_select_w.width, &b_range_select_w.up);
                f(*b);
                f(*i);
            }
            Insn::RangeSelectConst(b_range_select_const) => { let (_, b, _, _) = (&b_range_select_const.dest, &b_range_select_const.base, &b_range_select_const.left, &b_range_select_const.right); f(*b)},
            Insn::Concat(_, parts) => parts.iter().for_each(|&a| f(a)),
            Insn::BranchIfFalse(c, _) => f(*c),
            Insn::Select(b_select1) => {let (_, c, t, e) = (&b_select1.dest, &b_select1.cond, &b_select1.r#then, &b_select1.r#else);
                f(*c);
                f(*t);
                f(*e);
            }
            Insn::NbaAssign(_, v, _) => f(*v), Insn::BlockingAssign(_, v, _) => f(*v), Insn::BlockingAssignDelayed(b_blocking_assign_delayed) => { let (_, v, _) = (&b_blocking_assign_delayed.signal_id, &b_blocking_assign_delayed.value_reg, &b_blocking_assign_delayed.delay); f(*v) },
            Insn::BlockingAssignDelayedReg(d) => {
                f(d.value_reg);
                f(d.delay_reg);
            }
            Insn::BlockingAssignDelayedSliceReg(d) => {
                f(d.value_reg);
                f(d.delay_reg);
            }
            Insn::NbaAssignDelayedReg(d) => {
                f(d.value_reg);
                f(d.delay_reg);
            }
            // §20.8.2: one or two real operands (`b` repeats `a` for one).
            Insn::RealMath(_, a, b, _) => {
                f(*a);
                f(*b);
            }
            Insn::NbaAssignRange(b_nba_assign_range) => { let (_, _, _, v) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); f(*v) }, Insn::BlockingAssignRange(b_blocking_assign_range) => { let (_, _, _, v) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg); f(*v) },
            Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (_, h, l, v) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); {
                f(*h);
                f(*l);
                f(*v);
            } }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (_, h, l, v) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); {
                f(*h);
                f(*l);
                f(*v);
            } }
            Insn::NbaAssignBitDyn(_, i, v) => {
                f(*i);
                f(*v);
            }, Insn::BlockingAssignBitDyn(_, i, v) => {
                f(*i);
                f(*v);
            }
            Insn::LoadArrayElem(b_load_array_elem) => { let (_, _, i) = (&b_load_array_elem.dest, &b_load_array_elem.array, &b_load_array_elem.index_reg); f(*i) }, Insn::LoadDynElem(b_load_dyn_elem) => { let (_, _, i) = (&b_load_dyn_elem.dest, &b_load_dyn_elem.op, &b_load_dyn_elem.index_reg); f(*i) },
            Insn::NbaAssignArray(d) => {
                f(d.index_reg);
                f(d.value_reg);
            }
            Insn::BlockingAssignArray(d) => {
                f(d.index_reg);
                f(d.value_reg);
            }
            Insn::NbaAssignArrayRange(d) => {
                f(d.index_reg);
                f(d.hi_reg);
                f(d.lo_reg);
                f(d.value_reg);
            }
            Insn::BlockingAssignArrayRange(d) => {
                f(d.index_reg);
                f(d.hi_reg);
                f(d.lo_reg);
                f(d.value_reg);
            }
            // AST fallback can read anything through the interpreter.
            Insn::LoadVifSignal(..) | Insn::StmtFallback(..) => return false,
            // A local-collection declaration has storage side effects.
            Insn::InitLocalColl(..)
            | Insn::CopyLocalQueue(..)
            | Insn::TriggerMember(..)
            | Insn::ConcatMemberQueues(..) => return false,
            Insn::EvalExprFallback(b_eval_expr_fallback) => { let (_, _, _) = (&b_eval_expr_fallback.fallback, &b_eval_expr_fallback.dest, &b_eval_expr_fallback.width); return false }, Insn::QueuePop(..) => return false, Insn::StoreDynElem(b_store_dyn_elem) => { let (_, _, _) = (&b_store_dyn_elem.op, &b_store_dyn_elem.index_reg, &b_store_dyn_elem.value_reg); return false },
        }
        true
    }

    /// Peephole: fuse `LoadSignal(t, s); RangeSelectConst(d, t, l, r)` into
    /// `LoadSignalRange(d, s, l, r)` (and the BitSelectConst analogue) when
    /// the loaded register `t` is dead afterwards. The second slot becomes a
    /// `Nop` so every branch target in the block stays valid. Skipped when a
    /// jump lands ON the select (the fused load would then be bypassed), or
    /// when `t` is read again later — unless the select overwrote `t`
    /// itself (d == t), which destroys the raw value anyway.
    /// `XEZIM_FUSE=0` disables the pass (A/B escape hatch).
    pub(super) fn fuse_load_selects(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        // Bit-set: 1 = load+range, 2 = load+bit, 4 = const-NBA, 8 = branch
        // fusions. Default = all on; named values select one family for A/B
        // bisection.
        static MODE: OnceLock<u8> = OnceLock::new();
        let mode = *MODE.get_or_init(|| match std::env::var("XEZIM_FUSE").as_deref() {
            Ok("0") => 0,
            Ok("range") => 1,
            Ok("bit") => 2,
            Ok("nba") => 4,
            Ok("branch") => 8,
            _ => 0xF,
        });
        if mode == 0 || insns.len() < 2 {
            return;
        }
        // Branch targets: fusing must not change what a jump lands on.
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch1) if (b_cmp_branch1.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch1.kind, &b_cmp_branch1.l, &b_cmp_branch1.r, &b_cmp_branch1.r#tmp, &b_cmp_branch1.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        let mut rr = RegReaders::new(insns);
        // Second family: pairs whose fused form has NO destination register —
        // the first insn's register must simply be dead everywhere else.
        //   LoadConst K ; NbaAssign(sig, k, w)        → NbaAssignConst
        //   LogNot(d,s) ; BranchIfFalse(d, T)         → BranchUnlessZero(s, T)
        //   LoadSignal(t,s) ; BranchIfFalse(t, T)     → BranchIfSignalFalse(s, T)
        for i in 0..insns.len() - 1 {
            if is_target[i + 1] {
                continue;
            }
            let (dead_reg, repl) = match (&insns[i], &insns[i + 1]) {
                (Insn::LoadConst(c, k), &Insn::NbaAssign(sig, v, w))
                    if v == *c && (mode & 4) != 0 =>
                {
                    // Pre-resize at fuse time — the exec arm then only
                    // compares + clones-on-change, never resizes.
                    (
                        *c,
                        Insn::NbaAssignConst(NbaAssignConstData::boxed(
                            sig,
                            Box::new(k.resize_for_assign(w)),
                            w,
                        )),
                    )
                }
                (&Insn::LogNot(d, s), &Insn::BranchIfFalse(c, t)) if c == d && (mode & 8) != 0 => {
                    (d, Insn::BranchUnlessZero(s, t))
                }
                (&Insn::LoadSignal(r, sig), &Insn::BranchIfFalse(c, t))
                    if c == r && (mode & 8) != 0 =>
                {
                    (r, Insn::BranchIfSignalFalse(sig, t, u32::MAX))
                }
                _ => continue,
            };
            // The fused form never writes `dead_reg`, so ANY other read of it
            // in the block blocks the fusion (no d==t exemption here).
            if rr.read_outside(insns, dead_reg, &[i, i + 1]) {
                continue;
            }
            rr.remove(&insns[i]);
            rr.remove(&insns[i + 1]);
            rr.add(&repl);
            insns[i] = repl;
            insns[i + 1] = Insn::Nop;
        }

        // `if (a && b)` guard:
        //   LoadSignal(r1,s1); LoadSignal(r2,s2); LogAnd(d,r1,r2);
        //   BranchIfFalse(d,T)
        //       → BranchIfSignalFalse(s1,T); BranchIfSignalFalse(s2,T)
        // Equivalent under 4-state semantics: the body is skipped whenever
        // `a && b` is not true, and testing the operands in sequence skips in
        // exactly those cases (an X operand skips either way). Both operands
        // are bare signal loads, so dropping the second test on an early skip
        // loses no side effects.
        if (mode & 8) != 0 && insns.len() >= 4 {
            for i in 0..insns.len() - 3 {
                let (&Insn::LoadSignal(r1, s1), &Insn::LoadSignal(r2, s2)) =
                    (&insns[i], &insns[i + 1])
                else {
                    continue;
                };
                let Insn::LogAnd(d, a, b) = insns[i + 2] else {
                    continue;
                };
                if a != r1 || b != r2 {
                    continue;
                }
                let Insn::BranchIfFalse(cnd, t) = insns[i + 3] else {
                    continue;
                };
                if cnd != d {
                    continue;
                }
                if (i + 1..=i + 3).any(|x| is_target[x]) {
                    continue;
                }
                // r1, r2 and d must be dead outside the quad.
                let quad = [i, i + 1, i + 2, i + 3];
                if rr.read_outside(insns, r1, &quad)
                    || rr.read_outside(insns, r2, &quad)
                    || rr.read_outside(insns, d, &quad)
                {
                    continue;
                }
                for k in quad {
                    rr.remove(&insns[k]);
                }
                insns[i] = Insn::BranchIfSignalFalse(s1, t, u32::MAX);
                insns[i + 1] = Insn::BranchIfSignalFalse(s2, t, u32::MAX);
                insns[i + 2] = Insn::Nop;
                insns[i + 3] = Insn::Nop;
            }
        }

        for i in 0..insns.len() - 1 {
            let &Insn::LoadSignal(t, sig) = &insns[i] else {
                continue;
            };
            if is_target[i + 1] {
                continue;
            }
            let fused = match insns[i + 1] {
                Insn::RangeSelectConst(ref b_range_select_const1) if b_range_select_const1.base == t && (mode & 1) != 0 => {let (d, _b, l, r) = (b_range_select_const1.dest, b_range_select_const1.base, b_range_select_const1.left, b_range_select_const1.right);
                    Some((d, Insn::LoadSignalRange(LoadSignalRangeData::boxed(d, sig, l, r))))
                }
                Insn::BitSelectConst(d, b, idx) if b == t && (mode & 2) != 0 => {
                    Some((d, Insn::LoadSignalBit(d, sig, idx)))
                }
                _ => None,
            };
            let Some((d, repl)) = fused else { continue };
            // Liveness: the raw loaded value must not be consumed anywhere
            // else in the block. Registers are allocated fresh per value
            // (alloc_reg never reuses ids within a block), so any read of
            // `t` outside the pair consumes THIS load — scan the whole
            // block (not just later pcs) so backward jumps can't smuggle a
            // read of `t` past a suffix-only check. d == t overwrites the
            // raw value in the same pair, making later reads safe.
            if d != t && rr.read_outside(insns, t, &[i, i + 1]) {
                continue;
            }
            rr.remove(&insns[i]);
            rr.remove(&insns[i + 1]);
            rr.add(&repl);
            insns[i] = repl;
            insns[i + 1] = Insn::Nop;
        }

        // Third family — census-driven. The pass above rewrites
        // `LoadSignal;BitSelectConst` into `LoadSignalBit`, leaving a `Nop`
        // where the second instruction was. That newly-created `LoadSignalBit`
        // very often feeds a branch:
        //
        //   LoadSignalBit(d,sig,i) ; [Nop…] ; BranchIfFalse(d,T)
        //       → BranchIfSignalFalse(sig, T, i)
        //
        // On the C906 memcpy census this is the single most frequent adjacent
        // pair (25.4 M, 4.8% of executed instructions) — it is what `if
        // (vec[i])` lowers to. Fusing removes one dispatch and one 32-byte
        // register write per execution. It must run AFTER that pass, since the
        // pair does not exist in the input stream.
        for i in 0..insns.len() {
            let &Insn::LoadSignalBit(d, sig, idx) = &insns[i] else {
                continue;
            };
            if (mode & 8) == 0 {
                continue;
            }
            // Skip the `Nop` placeholders the previous pass just wrote; they
            // are removed by `compact_nops`, so these two really are adjacent
            // in the stream that executes.
            let mut j = i + 1;
            while j < insns.len() && matches!(insns[j], Insn::Nop) {
                j += 1;
            }
            if j >= insns.len() {
                continue;
            }
            // Control must fall through from i to j: nothing in between (nor j
            // itself) may be a branch target, or the fused form would swallow
            // an entry point.
            if (i + 1..=j).any(|k| is_target[k]) {
                continue;
            }
            let Insn::BranchIfFalse(c, t) = insns[j] else {
                continue;
            };
            if c != d {
                continue;
            }
            // The fused form has no destination register, so ANY other read of
            // `d` in the block blocks the fusion.
            if rr.read_outside(insns, d, &[i, j]) {
                continue;
            }
            rr.remove(&insns[i]);
            rr.remove(&insns[j]);
            insns[i] = Insn::BranchIfSignalFalse(sig, t, idx);
            insns[j] = Insn::Nop;
        }
    }

    /// Peephole: collapse the RTL "memory read feeding a flop" idiom
    ///
    ///   LoadSignal(r1, idx_sig)         ; r1 = the array index, from a signal
    ///   LoadArrayElem(r2, array, r1)    ; r2 = array[r1]
    ///   NbaAssign(dst, r2, w)           ; dst <= r2
    ///       → NbaAssignArrayRead(dst, array, idx_sig, w)
    ///
    /// into one instruction, removing two dispatches and two 32-byte VM
    /// register writes per execution.
    ///
    /// The opcode census only proves ADJACENCY; the operand chain is verified
    /// HERE. `LoadArrayElem`'s index register must be exactly the
    /// `LoadSignal`'s destination, `NbaAssign`'s value register exactly the
    /// `LoadArrayElem`'s destination, and — since the fused form writes no
    /// register at all — neither intermediate may be read anywhere else in the
    /// block. Registers are allocated fresh per value (`alloc_reg` never
    /// reuses an id within a block), so any read of `r1`/`r2` outside the
    /// triple consumes THIS chain; the scan covers the whole block, not just
    /// the suffix, so a backward jump cannot smuggle one past it.
    ///
    /// Runs after `elide_redundant_resizes` (a `Resize` that pass is about to
    /// delete would otherwise hide the triple) and before `compact_nops`,
    /// skipping the `Nop` placeholders earlier fusions left behind — those are
    /// removed before execution, so the three really are consecutive in the
    /// stream that runs. `XEZIM_FUSE_ARRNBA=0` disables the pass (A/B escape
    /// hatch).
    /// §5.7.1: `LoadConst` of a FILL literal (`'0`/`'1`/`'x`) immediately
    /// resized to a concrete width becomes one concrete `LoadConst` —
    /// `Value::resize` on a fill replicates the bit and clears `is_fill`.
    /// Fill constants otherwise keep whole blocks off every fast path (the
    /// two-state lowering and both native backends reject them), and the
    /// ibex ALU/controller blocks all start with exactly this pair.
    /// True when any branch in the block targets an earlier pc. Forward-only
    /// blocks (the common case/if lowering) permit LINEAR liveness reasoning:
    /// a register unread after position i is dead there. With a backward
    /// branch, re-entry can reach earlier reads, so callers must fall back to
    /// whole-block read checks.
    pub(super) fn has_backward_branch(insns: &[Insn]) -> bool {
        insns.iter().enumerate().any(|(i, insn)| match insn {
            Insn::BranchIfFalse(_, t) => (*t as usize) <= i, Insn::BranchUnlessZero(_, t) => (*t as usize) <= i, Insn::BranchIfSignalFalse(_, t, _) => (*t as usize) <= i, Insn::CmpBranch(b_cmp_branch2) => { let (_, _, _, _, t) = (&b_cmp_branch2.kind, &b_cmp_branch2.l, &b_cmp_branch2.r, &b_cmp_branch2.r#tmp, &b_cmp_branch2.target); (*t as usize) <= i }, Insn::Jump(t) => (*t as usize) <= i,
            Insn::CmpBranchConst(d) => (d.target as usize) <= i,
            Insn::CaseJump(_, cj) => cj
                .table
                .iter()
                .chain(std::iter::once(&cj.default))
                .any(|&t| (t as usize) <= i),
            Insn::CaseMaskJump(_, mj) => mj
                .table
                .iter()
                .chain(std::iter::once(&mj.xz_path))
                .any(|&t| (t as usize) <= i),
            _ => false,
        })
    }

    /// Producer -> `Move` copy propagation: when a pure register-producing
    /// insn is immediately followed by `Move(d, a)` of its destination and
    /// `a` is never read again, retarget the producer to write `d` directly
    /// and drop the Move. `LoadConst -> Move` alone was 4.9% of all executed
    /// insns on the ibex CoreMark census.
    /// The register an instruction DEFINES outright (its old contents are
    /// irrelevant afterwards). None for stores, branches and waits, which
    /// define nothing, and for the in-place and opaque shapes, which
    /// `in_place_reg` / `is_opaque_insn` classify instead.
    pub(crate) fn dest_reg(insn: &Insn) -> Option<RegId> {
        match insn {
            Insn::LoadProcessLocal(d) | Insn::MethodStaticUnset(d) | Insn::LoadMethodStatic(d) => {
                Some(d.dest)
            }
            Insn::LoadConst(d, _) => Some(*d), Insn::LoadSignal(d, _) => Some(*d), Insn::LoadSignalSigned(d, _) => Some(*d), Insn::LoadStaticLocal(d, _) => Some(*d), Insn::LoadProcessStatus(d, _) => Some(*d), Insn::LoadSignalRange(b_load_signal_range) => { let (d, _, _, _) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right); Some(*d) }, Insn::LoadSignalBit(d, _, _) => Some(*d), Insn::LoadSignalRangeDyn(b_load_signal_range_dyn1) => { let (d, _, _, _) = (&b_load_signal_range_dyn1.dest, &b_load_signal_range_dyn1.signal_id, &b_load_signal_range_dyn1.lo_reg, &b_load_signal_range_dyn1.width); Some(*d) }, Insn::LoadArrayElem(b_load_array_elem1) => { let (d, _, _) = (&b_load_array_elem1.dest, &b_load_array_elem1.array, &b_load_array_elem1.index_reg); Some(*d) }, Insn::LoadDynElem(b_load_dyn_elem1) => { let (d, _, _) = (&b_load_dyn_elem1.dest, &b_load_dyn_elem1.op, &b_load_dyn_elem1.index_reg); Some(*d) }, Insn::Pow(d, _, _) => Some(*d), Insn::Add(d, _, _) => Some(*d), Insn::Sub(d, _, _) => Some(*d), Insn::Mul(d, _, _) => Some(*d), Insn::Div(d, _, _) => Some(*d), Insn::Mod(d, _, _) => Some(*d), Insn::BitAnd(d, _, _) => Some(*d), Insn::BitOr(d, _, _) => Some(*d), Insn::BitXor(d, _, _) => Some(*d), Insn::BitXnor(d, _, _) => Some(*d), Insn::LogAnd(d, _, _) => Some(*d), Insn::LogOr(d, _, _) => Some(*d), Insn::Eq(d, _, _) => Some(*d), Insn::Neq(d, _, _) => Some(*d), Insn::CaseEq(d, _, _) => Some(*d), Insn::CasezEq(d, _, _) => Some(*d), Insn::CasexEq(d, _, _) => Some(*d), Insn::Lt(d, _, _) => Some(*d), Insn::Leq(d, _, _) => Some(*d), Insn::Gt(d, _, _) => Some(*d), Insn::Geq(d, _, _) => Some(*d), Insn::Shl(d, _, _) => Some(*d), Insn::Shr(d, _, _) => Some(*d), Insn::AShr(d, _, _) => Some(*d), Insn::BitNot(d, _) => Some(*d), Insn::LogNot(d, _) => Some(*d), Insn::Negate(d, _) => Some(*d), Insn::ReduceAnd(d, _) => Some(*d), Insn::ReduceOr(d, _) => Some(*d), Insn::ReduceXor(d, _) => Some(*d), Insn::Move(d, _) => Some(*d), Insn::MoveResize(d, _, _) => Some(*d), Insn::Replicate(d, _, _) => Some(*d), Insn::BinOpConst(b_bin_op_const2) => { let (d, _, _, _) = (&b_bin_op_const2.dest, &b_bin_op_const2.src, &b_bin_op_const2.val, &b_bin_op_const2.kind); Some(*d) }, Insn::BitSelect(d, _, _) => Some(*d), Insn::BitSelectConst(d, _, _) => Some(*d), Insn::RangeSelect(b_range_select1) => { let (d, _, _, _) = (&b_range_select1.dest, &b_range_select1.base, &b_range_select1.left, &b_range_select1.right); Some(*d) }, Insn::RangeSelectW(b_range_select_w1) => { let (d, _, _, _, _) = (&b_range_select_w1.dest, &b_range_select_w1.base, &b_range_select_w1.idx, &b_range_select_w1.width, &b_range_select_w1.up); Some(*d) }, Insn::RangeSelectConst(b_range_select_const2) => { let (d, _, _, _) = (&b_range_select_const2.dest, &b_range_select_const2.base, &b_range_select_const2.left, &b_range_select_const2.right); Some(*d) }, Insn::Concat(d, _) => Some(*d), Insn::Select(b_select2) => { let (d, _, _, _) = (&b_select2.dest, &b_select2.cond, &b_select2.r#then, &b_select2.r#else); Some(*d) }, Insn::CaseLut(b_case_lut1) => { let (d, _, _, _) = (&b_case_lut1.dest, &b_case_lut1.base, &b_case_lut1.table, &b_case_lut1.default); Some(*d) }, Insn::CmpBranch(b_cmp_branch3) => { let (_, _, _, d, _) = (&b_cmp_branch3.kind, &b_cmp_branch3.l, &b_cmp_branch3.r, &b_cmp_branch3.r#tmp, &b_cmp_branch3.target); Some(*d) },
            // §20.3: a time read replaces its destination.
            Insn::TimeRead(d, _) | Insn::ScopedTime(d, ..) => Some(*d),
            // §20.8.2: a real math function replaces its destination.
            Insn::RealMath(d, ..) => Some(*d),
            // Four-state execution leaves the dead lowering scratch untouched.
            Insn::CmpBranchConst(..) => None,
            _ => None,
        }
    }

    /// The register an instruction modifies IN PLACE (read and written).
    pub(crate) fn in_place_reg(insn: &Insn) -> Option<RegId> {
        match insn {
            Insn::Resize(a, _) => Some(*a), Insn::SetSigned(a) => Some(*a), Insn::ClearSigned(a) => Some(*a), Insn::DropXz(a) => Some(*a), Insn::RealToInt(a) => Some(*a),
            _ => None,
        }
    }

    /// Instructions whose register traffic this file's rewrites do not
    /// model: interpreter escapes, formatting, string ops, and the fused
    /// pair form that only exists after every rewrite has run.
    pub(crate) fn is_opaque_insn(insn: &Insn) -> bool {
        matches!(
            insn,
            Insn::StmtFallback(..)
                | Insn::InitLocalColl(..)
                | Insn::LoadVifSignal(..)
                | Insn::EvalExprFallback(..)
                | Insn::Format(..)
                | Insn::FormatWrite(..)
                | Insn::StrOp(..)
                | Insn::BinOpConstAdd2(..)
                | Insn::CallMethod(..)
                | Insn::CallScopedMethod(..)
                | Insn::CallStaticScoped(..)
                | Insn::CallFreeFunction(..)
                | Insn::CallCollMethod(..)
                | Insn::QueuePop(..)
                | Insn::StoreDynElem(..)
                | Insn::ConstructObject(..)
                | Insn::ShallowCopy(..)
                | Insn::ForeachNext(..)
                | Insn::Cast(..)
                | Insn::FrameArray(..)
        )
    }

    /// Rewrite every SOURCE operand `from` of `insn` to `to`. False when the
    /// instruction has a source this function does not know how to rewrite,
    /// in which case nothing was changed.
    pub(super) fn replace_read_reg(insn: &mut Insn, from: RegId, to: RegId) -> bool {
        let sub = |r: &mut RegId| {
            if *r == from {
                *r = to;
            }
        };
        match insn {
            Insn::Pow(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Add(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Sub(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Mul(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Div(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Mod(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::BitAnd(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::BitOr(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::BitXor(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::BitXnor(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::LogAnd(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::LogOr(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Eq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Neq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::CaseEq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::CasezEq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::CasexEq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Lt(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Leq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Gt(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Geq(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Shl(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::Shr(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::AShr(_, l, r) => {
                sub(l);
                sub(r);
            }, Insn::CmpBranch(b_cmp_branch4) => { let (_, l, r, _, _) = (&mut b_cmp_branch4.kind, &mut b_cmp_branch4.l, &mut b_cmp_branch4.r, &mut b_cmp_branch4.r#tmp, &mut b_cmp_branch4.target); {
                sub(l);
                sub(r);
            } }, Insn::BitSelect(_, l, r) => {
                sub(l);
                sub(r);
            }
            Insn::CmpBranchConst(d) => sub(&mut d.src),
            Insn::BitNot(_, a) => sub(a), Insn::LogNot(_, a) => sub(a), Insn::Negate(_, a) => sub(a), Insn::ReduceAnd(_, a) => sub(a), Insn::ReduceOr(_, a) => sub(a), Insn::ReduceXor(_, a) => sub(a), Insn::Move(_, a) => sub(a), Insn::MoveResize(_, a, _) => sub(a), Insn::Replicate(_, a, _) => sub(a), Insn::BinOpConst(b_bin_op_const3) => { let (_, a, _, _) = (&mut b_bin_op_const3.dest, &mut b_bin_op_const3.src, &mut b_bin_op_const3.val, &mut b_bin_op_const3.kind); sub(a) }, Insn::BitSelectConst(_, a, _) => sub(a), Insn::RangeSelectConst(b_range_select_const3) => { let (_, a, _, _) = (&mut b_range_select_const3.dest, &mut b_range_select_const3.base, &mut b_range_select_const3.left, &mut b_range_select_const3.right); sub(a) }, Insn::CaseLut(b_case_lut2) => { let (_, a, _, _) = (&mut b_case_lut2.dest, &mut b_case_lut2.base, &mut b_case_lut2.table, &mut b_case_lut2.default); sub(a) }, Insn::CaseJump(a, _) => sub(a), Insn::CaseMaskJump(a, _) => sub(a), Insn::BranchIfFalse(a, _) => sub(a), Insn::BranchUnlessZero(a, _) => sub(a), Insn::LoadSignalRangeDyn(b_load_signal_range_dyn2) => { let (_, _, a, _) = (&mut b_load_signal_range_dyn2.dest, &mut b_load_signal_range_dyn2.signal_id, &mut b_load_signal_range_dyn2.lo_reg, &mut b_load_signal_range_dyn2.width); sub(a) }, Insn::LoadArrayElem(b_load_array_elem2) => { let (_, _, a) = (&mut b_load_array_elem2.dest, &mut b_load_array_elem2.array, &mut b_load_array_elem2.index_reg); sub(a) }, Insn::LoadDynElem(b_load_dyn_elem2) => { let (_, _, a) = (&mut b_load_dyn_elem2.dest, &mut b_load_dyn_elem2.op, &mut b_load_dyn_elem2.index_reg); sub(a) }, Insn::NbaAssign(_, a, _) => sub(a), Insn::BlockingAssign(_, a, _) => sub(a), Insn::NbaAssignRange(b_nba_assign_range1) => { let (_, _, _, a) = (&mut b_nba_assign_range1.signal_id, &mut b_nba_assign_range1.hi, &mut b_nba_assign_range1.lo, &mut b_nba_assign_range1.value_reg); sub(a) }, Insn::BlockingAssignRange(b_blocking_assign_range1) => { let (_, _, _, a) = (&mut b_blocking_assign_range1.signal_id, &mut b_blocking_assign_range1.hi, &mut b_blocking_assign_range1.lo, &mut b_blocking_assign_range1.value_reg); sub(a) }, Insn::BlockingAssignString(_, a) => sub(a), Insn::WaitDelayReg(a) => sub(a), Insn::ShallowCopy(_, a) => sub(a),
            Insn::RangeSelect(b_range_select2) => {let (_, b, l, r) = (&mut b_range_select2.dest, &mut b_range_select2.base, &mut b_range_select2.left, &mut b_range_select2.right);
                sub(b);
                sub(l);
                sub(r);
            }
            Insn::RangeSelectW(b_range_select_w2) => {let (_, b, i, _, _) = (&mut b_range_select_w2.dest, &mut b_range_select_w2.base, &mut b_range_select_w2.idx, &mut b_range_select_w2.width, &mut b_range_select_w2.up);
                sub(b);
                sub(i);
            }
            Insn::Select(b_select3) => {let (_, c, t, e) = (&mut b_select3.dest, &mut b_select3.cond, &mut b_select3.r#then, &mut b_select3.r#else);
                sub(c);
                sub(t);
                sub(e);
            }
            Insn::Concat(_, parts) => parts.iter_mut().for_each(sub),
            Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn1) => { let (_, h, l, v) = (&mut b_nba_assign_range_dyn1.signal_id, &mut b_nba_assign_range_dyn1.hi_reg, &mut b_nba_assign_range_dyn1.lo_reg, &mut b_nba_assign_range_dyn1.value_reg); {
                sub(h);
                sub(l);
                sub(v);
            } }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn1) => { let (_, h, l, v) = (&mut b_blocking_assign_range_dyn1.signal_id, &mut b_blocking_assign_range_dyn1.hi_reg, &mut b_blocking_assign_range_dyn1.lo_reg, &mut b_blocking_assign_range_dyn1.value_reg); {
                sub(h);
                sub(l);
                sub(v);
            } }
            Insn::NbaAssignBitDyn(_, i, v) => {
                sub(i);
                sub(v);
            }, Insn::BlockingAssignBitDyn(_, i, v) => {
                sub(i);
                sub(v);
            }
            Insn::NbaAssignArray(d) => {
                sub(&mut d.index_reg);
                sub(&mut d.value_reg);
            }
            Insn::BlockingAssignArray(d) => {
                sub(&mut d.index_reg);
                sub(&mut d.value_reg);
            }
            Insn::NbaAssignArrayRange(d) => {
                sub(&mut d.index_reg);
                sub(&mut d.hi_reg);
                sub(&mut d.lo_reg);
                sub(&mut d.value_reg);
            }
            Insn::BlockingAssignArrayRange(d) => {
                sub(&mut d.index_reg);
                sub(&mut d.hi_reg);
                sub(&mut d.lo_reg);
                sub(&mut d.value_reg);
            }
            _ => return !Self::insn_reads_reg(insn, from),
        }
        true
    }

    /// The consumer side of a register copy: after `Move(t, v)`, reads of
    /// `t` become reads of `v`, and the Move goes once nothing reads `t`.
    ///
    /// `propagate_copies` folds `producer ; Move` by retargeting the
    /// producer and `forward_move_into_assign` folds `Move ; store`; a loop
    /// variable is neither. Every read of a `for (int b ...)` counter
    /// compiles to a Move of its register into a fresh temporary, so
    /// `sbox_i[(b+m)&63][m]` spent 28% of a DRAM model's executed bytecode
    /// on `Move`. Forwarding covers the straight-line run after the Move:
    /// a read of `t` there, before `t` or `v` is written again, observes
    /// the Move's value whatever the block's branches do elsewhere. A
    /// branch TARGET ends the run, since control arriving there may carry
    /// a different `t`; a branch AWAY does not, its fall-through is still
    /// the same run. The Move itself is deleted only when no read of `t`
    /// survives anywhere in the block — with a backward branch, a read
    /// placed before the Move can still see it.
    pub(super) fn forward_copies(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| {
            !matches!(std::env::var("XEZIM_FUSE").as_deref(), Ok("0"))
                && !matches!(std::env::var("XEZIM_FUSE_COPYFWD").as_deref(), Ok("0"))
        }) || insns.len() < 2
        {
            return;
        }
        let is_target = Self::branch_target_map(insns);
        for i in 0..insns.len() - 1 {
            let Insn::Move(md, ms) = insns[i] else {
                continue;
            };
            if md == ms {
                continue;
            }
            let mut j = i + 1;
            // Set when the run redefined `t` outright before any branch
            // could leave it: every path from the Move then reaches that
            // redefinition first, so the Move's value is unobservable and
            // reads of `t` elsewhere in the block do not keep it alive.
            let mut buried = false;
            let mut escaped = false;
            while j < insns.len() && !is_target[j] {
                let ins = &insns[j];
                if Self::is_opaque_insn(ins) {
                    break;
                }
                let ip = Self::in_place_reg(ins);
                if ip == Some(md) || ip == Some(ms) {
                    break;
                }
                // A self-move `Move(r, r)` is an observable-export marker
                // (method result, output formal, static local: the runtime
                // reads `r` after the block). Rewriting its read would turn
                // it into a real copy that this pass then drops as dead, and
                // the export would be lost; it keeps `md` live instead.
                if matches!(ins, Insn::Move(a, b) if a == b && *a == md) {
                    break;
                }
                if Self::insn_reads_reg(ins, md) && !Self::replace_read_reg(&mut insns[j], md, ms) {
                    break;
                }
                let ins = &insns[j];
                let dest = Self::dest_reg(ins);
                if dest == Some(md) {
                    buried = !escaped;
                    break;
                }
                if dest == Some(ms) || matches!(ins, Insn::Jump(_)) {
                    break;
                }
                if matches!(
                    ins,
                    Insn::CmpBranch(..)
                        | Insn::CmpBranchConst(..)
                        | Insn::BranchIfFalse(..)
                        | Insn::BranchUnlessZero(..)
                        | Insn::BranchIfSignalFalse(..)
                        | Insn::CaseJump(..)
                        | Insn::CaseMaskJump(..)
                ) {
                    escaped = true;
                }
                j += 1;
            }
            let live = !buried
                && insns
                    .iter()
                    .enumerate()
                    .any(|(k, x)| k != i && Self::insn_reads_reg(x, md));
            if !live {
                insns[i] = Insn::Nop;
                FUSED_COPY_FWD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    pub(super) fn propagate_copies(insns: &mut [Insn]) {
        if insns.len() < 2 {
            return;
        }
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch5) if (b_cmp_branch5.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch5.kind, &b_cmp_branch5.l, &b_cmp_branch5.r, &b_cmp_branch5.r#tmp, &b_cmp_branch5.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        let fwd_only = !Self::has_backward_branch(insns);
        // The producer's destination register, for the pure single-dest
        // shapes this pass retargets. Anything with side effects, in-place
        // semantics (`Resize`, `SetSigned`, ...) or multiple outputs is not
        // listed and never rewritten.
        fn producer_dest(insn: &mut Insn) -> Option<&mut u16> {
            match insn {
                Insn::LoadConst(d, _) => Some(d), Insn::LoadSignal(d, _) => Some(d), Insn::LoadSignalSigned(d, _) => Some(d), Insn::LoadSignalBit(d, _, _) => Some(d), Insn::LoadSignalRange(b_load_signal_range1) => { let (d, _, _, _) = (&mut b_load_signal_range1.dest, &mut b_load_signal_range1.signal_id, &mut b_load_signal_range1.left, &mut b_load_signal_range1.right); Some(d) }, Insn::LoadArrayElem(b_load_array_elem3) => { let (d, _, _) = (&mut b_load_array_elem3.dest, &mut b_load_array_elem3.array, &mut b_load_array_elem3.index_reg); Some(d) }, Insn::LoadDynElem(b_load_dyn_elem3) => { let (d, _, _) = (&mut b_load_dyn_elem3.dest, &mut b_load_dyn_elem3.op, &mut b_load_dyn_elem3.index_reg); Some(d) }, Insn::Add(d, _, _) => Some(d), Insn::Sub(d, _, _) => Some(d), Insn::Mul(d, _, _) => Some(d), Insn::BitAnd(d, _, _) => Some(d), Insn::BitOr(d, _, _) => Some(d), Insn::BitXor(d, _, _) => Some(d), Insn::BitXnor(d, _, _) => Some(d), Insn::BitNot(d, _) => Some(d), Insn::Negate(d, _) => Some(d), Insn::LogAnd(d, _, _) => Some(d), Insn::LogOr(d, _, _) => Some(d), Insn::LogNot(d, _) => Some(d), Insn::Eq(d, _, _) => Some(d), Insn::Neq(d, _, _) => Some(d), Insn::CaseEq(d, _, _) => Some(d), Insn::CasezEq(d, _, _) => Some(d), Insn::CasexEq(d, _, _) => Some(d), Insn::Lt(d, _, _) => Some(d), Insn::Leq(d, _, _) => Some(d), Insn::Gt(d, _, _) => Some(d), Insn::Geq(d, _, _) => Some(d), Insn::Shl(d, _, _) => Some(d), Insn::Shr(d, _, _) => Some(d), Insn::AShr(d, _, _) => Some(d), Insn::ReduceAnd(d, _) => Some(d), Insn::ReduceOr(d, _) => Some(d), Insn::ReduceXor(d, _) => Some(d), Insn::Select(b_select4) => { let (d, _, _, _) = (&mut b_select4.dest, &mut b_select4.cond, &mut b_select4.r#then, &mut b_select4.r#else); Some(d) }, Insn::Concat(d, _) => Some(d), Insn::Replicate(d, _, _) => Some(d), Insn::BinOpConst(b_bin_op_const4) => { let (d, _, _, _) = (&mut b_bin_op_const4.dest, &mut b_bin_op_const4.src, &mut b_bin_op_const4.val, &mut b_bin_op_const4.kind); Some(d) }, Insn::BitSelect(d, _, _) => Some(d), Insn::BitSelectConst(d, _, _) => Some(d), Insn::RangeSelect(b_range_select3) => { let (d, _, _, _) = (&mut b_range_select3.dest, &mut b_range_select3.base, &mut b_range_select3.left, &mut b_range_select3.right); Some(d) }, Insn::RangeSelectW(b_range_select_w3) => { let (d, _, _, _, _) = (&mut b_range_select_w3.dest, &mut b_range_select_w3.base, &mut b_range_select_w3.idx, &mut b_range_select_w3.width, &mut b_range_select_w3.up); Some(d) }, Insn::RangeSelectConst(b_range_select_const4) => { let (d, _, _, _) = (&mut b_range_select_const4.dest, &mut b_range_select_const4.base, &mut b_range_select_const4.left, &mut b_range_select_const4.right); Some(d) }, Insn::CaseLut(b_case_lut3) => { let (d, _, _, _) = (&mut b_case_lut3.dest, &mut b_case_lut3.base, &mut b_case_lut3.table, &mut b_case_lut3.default); Some(d) },
                _ => None,
            }
        }
        for i in 0..insns.len() - 1 {
            let Insn::Move(md, ms) = insns[i + 1] else {
                continue;
            };
            if is_target[i + 1] || md == ms {
                continue;
            }
            // The Move must be `ms`'s ONLY reader anywhere in the block —
            // not just after it: a backward branch can re-enter code before
            // the producer, so a linear "dead after" scan is not a liveness
            // proof. The producer must also not read `md` (its dest write
            // would clobber an operand) nor its own dest `ms` (an in-place
            // accumulate shape would change meaning once retargeted).
            if Self::insn_reads_reg(&insns[i], md) || Self::insn_reads_reg(&insns[i], ms) {
                continue;
            }
            let dead = if fwd_only {
                insns[i + 2..].iter().all(|x| !Self::insn_reads_reg(x, ms))
            } else {
                insns
                    .iter()
                    .enumerate()
                    .all(|(k, x)| k == i + 1 || !Self::insn_reads_reg(x, ms))
            };
            if !dead {
                continue;
            }
            let Some(dref) = producer_dest(&mut insns[i]) else {
                continue;
            };
            if *dref != ms {
                continue;
            }
            *dref = md;
            insns[i + 1] = Insn::Nop;
        }
    }

    pub(super) fn fold_fill_const_resize(insns: &mut [Insn]) {
        if insns.len() < 2 {
            return;
        }
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch6) if (b_cmp_branch6.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch6.kind, &b_cmp_branch6.l, &b_cmp_branch6.r, &b_cmp_branch6.r#tmp, &b_cmp_branch6.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        for i in 0..insns.len() - 1 {
            let Insn::LoadConst(d, v) = &insns[i] else {
                continue;
            };
            if !v.is_fill || v.width > 64 {
                continue;
            }
            let d = *d;
            // The consumer must be the direct successor and not a jump
            // target (a branch landing on it would see the unfolded
            // constant), and — for the width-adapting folds — the register
            // must have no OTHER reader, since folding fixes its width.
            if is_target[i + 1] {
                continue;
            }
            let single_use = insns[i + 2..].iter().all(|x| !Self::insn_reads_reg(x, d));
            match &insns[i + 1] {
                Insn::Resize(rd, w) if *rd == d && *w <= 64 => {
                    let folded = v.resize(*w);
                    insns[i] = Insn::LoadConst(d, Box::new(folded));
                    insns[i + 1] = Insn::Nop;
                }
                // Fill flowing straight into a store: the store's width IS
                // the §5.7.1 consuming context.
                Insn::BlockingAssign(_, r, w) if *r == d && *w <= 64 && single_use => {
                    let folded = v.resize(*w);
                    insns[i] = Insn::LoadConst(d, Box::new(folded));
                }, Insn::NbaAssign(_, r, w) if *r == d && *w <= 64 && single_use => {
                    let folded = v.resize(*w);
                    insns[i] = Insn::LoadConst(d, Box::new(folded));
                }
                // Reductions read the fill at its own (1-bit) width; the
                // fold just clears is_fill.
                Insn::ReduceXor(_, r) if *r == d && single_use => {
                    let folded = v.resize(v.width.max(1));
                    insns[i] = Insn::LoadConst(d, Box::new(folded));
                }, Insn::ReduceOr(_, r) if *r == d && single_use => {
                    let folded = v.resize(v.width.max(1));
                    insns[i] = Insn::LoadConst(d, Box::new(folded));
                }, Insn::ReduceAnd(_, r) if *r == d && single_use => {
                    let folded = v.resize(v.width.max(1));
                    insns[i] = Insn::LoadConst(d, Box::new(folded));
                }
                _ => {}
            }
        }
    }

    /// Late pair fusions (census-driven; run last, after every fact-based
    /// pass, so no other pass has to understand the fused forms):
    ///   cmp(d,l,r) ; BranchIfFalse(d,T)   -> CmpBranch(kind,l,r,d,T)
    ///   EqC|CaseEqC(d,s,K) ; BranchIfFalse(d,T) -> CmpBranchConst(kind,s,K,d,T)
    ///   Move(d,s)  ; Resize(d,w)          -> MoveResize(d,s,w)
    ///   Resize(a,w); Move(d,a) [a dead]   -> MoveResize(d,a,w)
    /// `Lt -> BranchIfFalse` alone was 2.7% and `Resize -> Move` 3.1% of all
    /// executed insns on the ibex CoreMark census.
    pub(super) fn fuse_cmp_branch_move_resize(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| !matches!(std::env::var("XEZIM_FUSE").as_deref(), Ok("0")))
            || insns.len() < 2
        {
            return;
        }
        static CONST_ON: OnceLock<bool> = OnceLock::new();
        let const_on =
            *CONST_ON.get_or_init(|| std::env::var_os("XEZIM_CMP_BRANCH_CONST_OFF").is_none());
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch7) if (b_cmp_branch7.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch7.kind, &b_cmp_branch7.l, &b_cmp_branch7.r, &b_cmp_branch7.r#tmp, &b_cmp_branch7.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        let mut liveness = RegLiveness::new(insns.len());
        for i in 0..insns.len() - 1 {
            if matches!(insns[i], Insn::Nop) {
                continue;
            }
            // Find next non-Nop instruction:
            let mut j = i + 1;
            while j < insns.len() && matches!(insns[j], Insn::Nop) && !is_target[j] {
                j += 1;
            }
            if j >= insns.len() || is_target[j] {
                continue;
            }
            // cmp ; BranchIfFalse — the compare's dest must have no reader
            // other than the branch before its next definition, on either
            // successor path. A branch can bypass a textual redefinition.
            if let Insn::BranchIfFalse(c, t) = insns[j] {
                if const_on
                    && matches!(
                        insns[i],
                        Insn::BinOpConst(ref bx)
                            if bx.dest == c
                                && matches!(bx.kind, BinOpConstKind::Eq | BinOpConstKind::CaseEq)
                    )
                    && !liveness.read_before_write(insns, &[j + 1, t as usize], c)
                {
                    let Insn::BinOpConst(bx) =
                        std::mem::replace(&mut insns[i], Insn::Nop)
                    else {
                        unreachable!("matched constant comparison")
                    };
                    let (_, src, k, kind) = (bx.dest, bx.src, bx.val, bx.kind);
                    insns[i] = Insn::CmpBranchConst(CmpBranchConstData::boxed(kind, src, k, c, t));
                    insns[j] = Insn::Nop;
                    continue;
                }
                let kind = match &insns[i] {
                    Insn::Eq(d, ..) if *d == c => Some(CmpKind::Eq),
                    Insn::Neq(d, ..) if *d == c => Some(CmpKind::Neq),
                    Insn::CaseEq(d, ..) if *d == c => Some(CmpKind::CaseEq),
                    Insn::Lt(d, ..) if *d == c => Some(CmpKind::Lt),
                    Insn::Leq(d, ..) if *d == c => Some(CmpKind::Leq),
                    Insn::Gt(d, ..) if *d == c => Some(CmpKind::Gt),
                    Insn::Geq(d, ..) if *d == c => Some(CmpKind::Geq),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let only_reader = !liveness.read_before_write(insns, &[j + 1, t as usize], c);
                    if only_reader {
                        let (l, r) = match &insns[i] {
                            Insn::Eq(_, l, r) => (*l, *r), Insn::Neq(_, l, r) => (*l, *r), Insn::CaseEq(_, l, r) => (*l, *r), Insn::Lt(_, l, r) => (*l, *r), Insn::Leq(_, l, r) => (*l, *r), Insn::Gt(_, l, r) => (*l, *r), Insn::Geq(_, l, r) => (*l, *r),
                            _ => unreachable!(),
                        };
                        insns[i] = Insn::CmpBranch(CmpBranchData::boxed(kind, l, r, c, t));
                        insns[j] = Insn::Nop;
                        continue;
                    }
                }
            }
            // Move ; Resize of the same dest.
            if let (&Insn::Move(d, sr), &Insn::Resize(rd, w)) = (&insns[i], &insns[j]) {
                if rd == d && d != sr {
                    insns[i] = Insn::MoveResize(d, sr, w);
                    insns[j] = Insn::Nop;
                    continue;
                }
            }
            // Resize ; Move where the resized register dies at the Move:
            // the fused form reads the PRE-resize value and resizes it into
            // the Move's dest — identical result, and `a` stays stale-but-dead.
            if let (&Insn::Resize(a, w), &Insn::Move(d, ms)) = (&insns[i], &insns[j]) {
                if ms == a && d != a {
                    // The Resize itself reads `a` in place (the pre-resize
                    // value the fused form also reads), so it is excluded
                    // like the Move; counting it kept every loop body's
                    // `i = i + 1` on three instructions.
                    let only_reader = !liveness.read_before_write(insns, &[j + 1], a);
                    if only_reader {
                        insns[i] = Insn::MoveResize(d, a, w);
                        insns[j] = Insn::Nop;
                        continue;
                    }
                }
            }
        }
    }

    pub(super) fn fuse_array_read_nba(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| !matches!(std::env::var("XEZIM_FUSE_ARRNBA").as_deref(), Ok("0")))
            || insns.len() < 3
        {
            return;
        }
        // Branch targets: fusing must not change what a jump lands on.
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch8) if (b_cmp_branch8.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch8.kind, &b_cmp_branch8.l, &b_cmp_branch8.r, &b_cmp_branch8.r#tmp, &b_cmp_branch8.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        // Index of the next instruction that survives `compact_nops`.
        fn next_real(insns: &[Insn], from: usize) -> Option<usize> {
            let mut j = from;
            while j < insns.len() && matches!(insns[j], Insn::Nop) {
                j += 1;
            }
            (j < insns.len()).then_some(j)
        }
        for i in 0..insns.len() - 2 {
            let &Insn::LoadSignal(r1, idx_sig) = &insns[i] else {
                continue;
            };
            let Some(k) = next_real(insns, i + 1) else {
                continue;
            };
            let Insn::LoadArrayElem(bx) = &insns[k] else {
                continue;
            };
            let (r2, elem_idx_reg) = (bx.dest, bx.index_reg);
            if elem_idx_reg != r1 {
                continue;
            }
            let Some(j) = next_real(insns, k + 1) else {
                continue;
            };
            let &Insn::NbaAssign(dst, val_reg, width) = &insns[j] else {
                continue;
            };
            if val_reg != r2 {
                continue;
            }
            // Control must fall through i → k → j: no branch may land on
            // anything from i+1 through j, or the fused form would swallow an
            // entry point.
            if (i + 1..=j).any(|x| is_target[x]) {
                continue;
            }
            let consumed = insns.iter().enumerate().any(|(x, ins)| {
                x != i
                    && x != k
                    && x != j
                    && (Self::insn_reads_reg(ins, r1) || Self::insn_reads_reg(ins, r2))
            });
            if consumed {
                continue;
            }
            // Take the boxed operand out of the `LoadArrayElem` rather than
            // cloning its name `String`.
            let Insn::LoadArrayElem(bx) = std::mem::replace(&mut insns[k], Insn::Nop)
            else {
                unreachable!("just matched LoadArrayElem")
            };
            let (_, array, _) = (bx.dest, bx.array, bx.index_reg);
            insns[i] = Insn::NbaAssignArrayRead(NbaAssignArrayReadData::boxed(
                dst, array, idx_sig, width,
            ));
            insns[j] = Insn::Nop;
            FUSED_ARRAY_READ_NBA.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Peephole: absorb a constant load into the ALU op that consumes it.
    ///
    ///   LoadConst(c, K)          ; c = K
    ///   Add|Eq|CaseEq(d, l, c)   ; d = l <op> c
    ///       → BinOpConst(d, l, K, kind)
    ///
    /// `LoadConst` is the #2 opcode on the C906 memcpy census (49.7 M, 12.0%
    /// of executed bytecode) and 32.5 M of those — 7.9% of the whole stream —
    /// feed exactly these three operators. Each fusion removes one dispatch
    /// and one 32-byte VM register write. It also dissolves the `Add;LoadConst`
    /// pairs of an address-increment chain, whose `LoadConst` half is the same
    /// instruction seen from the other side.
    ///
    /// Only the RIGHT operand is fused, and that costs nothing: the compiler
    /// emits the left operand's code, then the right's, then the operator, so
    /// an IMMEDIATELY PRECEDING `LoadConst` is by construction the right
    /// operand. (A left-hand constant has the right operand's code in between
    /// and so is not an adjacent pair at all.) `l == c` — both operands the
    /// same constant register — is rejected, since the fused form no longer
    /// loads `c` for the left side to read.
    ///
    /// The census only proves ADJACENCY; the operand chain is verified HERE:
    /// the operator's right register must be exactly the `LoadConst`'s
    /// destination, and — since the fused form does not write `c` — `c` must
    /// not be read anywhere else in the block. Registers are allocated fresh
    /// per value (`alloc_reg` never reuses an id within a block), so any read
    /// of `c` outside the pair consumes THIS constant; the scan covers the
    /// whole block, not just the suffix, so a backward jump cannot smuggle one
    /// past it.
    ///
    /// Runs after `elide_redundant_resizes` — a `Resize` that pass is about to
    /// delete would otherwise hide the pair, and a `Resize` it KEEPS must
    /// still block the fusion (only `Nop`s are skipped) because the constant
    /// would then need resizing before use. Before `compact_nops`, which
    /// removes the `Nop`s left behind. `XEZIM_FUSE_CONST=0` disables the pass
    /// (A/B escape hatch).
    /// Register constant propagation. A `BinOpConst` whose source register
    /// holds a compile-time constant (a `LoadConst`, or an earlier fold)
    /// becomes a `LoadConst` of the result, computed with the SAME `Value`
    /// operators the interpreter applies, so nothing observable changes. A
    /// dynamic bit select or bit store whose index register is then constant
    /// takes its static form, and constant registers nothing reads afterwards
    /// are dropped. Knowledge is reset at every control-flow boundary.
    ///
    /// Why: an unrolled `i = 0; …; bus[i] = v; i = i + 1; …` decode block on
    /// the C906 compiled to 230 chained `+1`/`+5`/`+64` constant adds feeding
    /// 20 dynamic bit writes — 250 M interpreter instructions per CoreMark
    /// run doing arithmetic on numbers known at compile time.
    // Tests exercise the persisted default directly; production selects an
    // explicit mask for persisted bytecode or the lowering's private copy.
    #[cfg(test)]
    pub(super) fn fold_const_regs(insns: &mut Vec<Insn>, signal_widths: &[u32]) {
        Self::fold_const_regs_masked(insns, signal_widths, FOLD_STORES_PERSISTED);
    }

    /// `fold_const_regs` with an explicit store-fold mask (see
    /// `XEZIM_FOLD_STORES`). The array element folds (2, 4) are applied only
    /// on the two-state lowering's private copy of a stream: as ARRAY writes
    /// the edge-skip census arms the block on the element, so a sibling
    /// writing an overlapping slice re-fires it and it may still skip idle
    /// edges; as plain range stores on the element signal the census has to
    /// reject the overlap (147 C910 flops lost their skip).
    pub(crate) fn fold_const_regs_masked(insns: &mut Vec<Insn>, signal_widths: &[u32], mask: u32) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON
            .get_or_init(|| !matches!(std::env::var("XEZIM_FOLD_CONST_REGS").as_deref(), Ok("0")))
            || insns.is_empty()
        {
            return;
        }
        let n = insns.len();
        let mut is_target = vec![false; n + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch9) if (b_cmp_branch9.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch9.kind, &b_cmp_branch9.l, &b_cmp_branch9.r, &b_cmp_branch9.r#tmp, &b_cmp_branch9.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        let fold_stores = mask;
        // Static index from a constant register, mirroring `dyn_bit_index`:
        // an X/Z index drops the write at run time, so it stays dynamic.
        let const_index = |v: &Value| -> Option<u32> {
            if v.has_xz() {
                return None;
            }
            let u = v.to_u64()?;
            if u > u32::MAX as u64 {
                return None;
            }
            Some(u as u32)
        };
        let mut known: HashMap<RegId, Value> = HashMap::default();
        // Width / signedness of each register's value (exact, when determinable
        // from the defining instruction). The strength-reduction folds below
        // (`x+0`, `x*1`, `x*2^k -> Shl`, unsigned `x/2^k -> Shr`) must know the
        // magnitude operand's width so a wider constant cannot narrow the
        // result, and its signedness so the rewrite is sign-preserving. Kept
        // conservative: any width/sign we cannot prove exactly is `None`.
        let mut known_width: HashMap<RegId, u32> = HashMap::default();
        let mut known_signed: HashMap<RegId, bool> = HashMap::default();
        // Registers provably holding a 2-state (x/z-free) value. The
        // algebraic reductions below (`x+0->x`, `x*1->x`, `x*0->0`, unsigned
        // `x/2^k->>>k`, ...) are only sound while the operand carries no x/z
        // bit; a live signal is not provably 2-state, so a LoadSignal and any
        // op on an unknown source clears it. Kept conservative: an
        // under-approximation only disables folds, never changes results.
        let mut known_2state: HashSet<RegId> = HashSet::default();
        let mut folded = 0usize;
        for i in 0..n {
            if is_target[i] {
                known.clear();
                known_width.clear();
                known_signed.clear();
                known_2state.clear();
            }
            // Register the instruction defines (None: defines no register).
            // Anything not listed clears all knowledge.
            let dest: Option<Option<RegId>> = match &insns[i] {
                // A fallback carrying locals writes them back: every register
                // it names is redefined.
                Insn::StmtFallback(p) if !p.2.is_empty() => None,
                Insn::EvalExprFallback(b_eval_expr_fallback1) if !b_eval_expr_fallback1.fallback.2.is_empty() => { let (_p, _, _) = (&b_eval_expr_fallback1.fallback, &b_eval_expr_fallback1.dest, &b_eval_expr_fallback1.width); None},
                Insn::LoadProcessLocal(d)
                | Insn::MethodStaticUnset(d)
                | Insn::LoadMethodStatic(d) => Some(Some(d.dest)),
                Insn::LoadConst(d, _) => Some(Some(*d)), Insn::LoadSignal(d, _) => Some(Some(*d)), Insn::LoadSignalSigned(d, _) => Some(Some(*d)), Insn::LoadStaticLocal(d, _) => Some(Some(*d)), Insn::LoadProcessStatus(d, _) => Some(Some(*d)), Insn::Resize(d, _) => Some(Some(*d)), Insn::Add(d, _, _) => Some(Some(*d)), Insn::Sub(d, _, _) => Some(Some(*d)), Insn::Mul(d, _, _) => Some(Some(*d)), Insn::Div(d, _, _) => Some(Some(*d)), Insn::Mod(d, _, _) => Some(Some(*d)), Insn::Pow(d, _, _) => Some(Some(*d)), Insn::BitAnd(d, _, _) => Some(Some(*d)), Insn::BitOr(d, _, _) => Some(Some(*d)), Insn::BitXor(d, _, _) => Some(Some(*d)), Insn::BitXnor(d, _, _) => Some(Some(*d)), Insn::LogAnd(d, _, _) => Some(Some(*d)), Insn::LogOr(d, _, _) => Some(Some(*d)), Insn::Eq(d, _, _) => Some(Some(*d)), Insn::Neq(d, _, _) => Some(Some(*d)), Insn::CaseEq(d, _, _) => Some(Some(*d)), Insn::CasezEq(d, _, _) => Some(Some(*d)), Insn::CasexEq(d, _, _) => Some(Some(*d)), Insn::Lt(d, _, _) => Some(Some(*d)), Insn::Leq(d, _, _) => Some(Some(*d)), Insn::Gt(d, _, _) => Some(Some(*d)), Insn::Geq(d, _, _) => Some(Some(*d)), Insn::Shl(d, _, _) => Some(Some(*d)), Insn::Shr(d, _, _) => Some(Some(*d)), Insn::AShr(d, _, _) => Some(Some(*d)), Insn::CaseLut(b_case_lut4) => { let (d, _, _, _) = (&b_case_lut4.dest, &b_case_lut4.base, &b_case_lut4.table, &b_case_lut4.default); Some(Some(*d)) }, Insn::MoveResize(d, _, _) => Some(Some(*d)), Insn::Format(d, _) => Some(Some(*d)), Insn::StrOp(b_str_op1) => { let (d, _, _) = (&b_str_op1.dest, &b_str_op1.kind, &b_str_op1.args); Some(Some(*d)) }, Insn::BitNot(d, _) => Some(Some(*d)), Insn::LogNot(d, _) => Some(Some(*d)), Insn::Negate(d, _) => Some(Some(*d)), Insn::ReduceAnd(d, _) => Some(Some(*d)), Insn::ReduceOr(d, _) => Some(Some(*d)), Insn::ReduceXor(d, _) => Some(Some(*d)), Insn::BitSelect(d, _, _) => Some(Some(*d)), Insn::BitSelectConst(d, _, _) => Some(Some(*d)), Insn::RangeSelect(b_range_select4) => { let (d, _, _, _) = (&b_range_select4.dest, &b_range_select4.base, &b_range_select4.left, &b_range_select4.right); Some(Some(*d)) }, Insn::RangeSelectW(b_range_select_w4) => { let (d, _, _, _, _) = (&b_range_select_w4.dest, &b_range_select_w4.base, &b_range_select_w4.idx, &b_range_select_w4.width, &b_range_select_w4.up); Some(Some(*d)) }, Insn::RangeSelectConst(b_range_select_const5) => { let (d, _, _, _) = (&b_range_select_const5.dest, &b_range_select_const5.base, &b_range_select_const5.left, &b_range_select_const5.right); Some(Some(*d)) }, Insn::Concat(d, _) => Some(Some(*d)), Insn::Replicate(d, _, _) => Some(Some(*d)), Insn::Select(b_select5) => { let (d, _, _, _) = (&b_select5.dest, &b_select5.cond, &b_select5.r#then, &b_select5.r#else); Some(Some(*d)) }, Insn::LoadArrayElem(b_load_array_elem4) => { let (d, _, _) = (&b_load_array_elem4.dest, &b_load_array_elem4.array, &b_load_array_elem4.index_reg); Some(Some(*d)) }, Insn::LoadDynElem(b_load_dyn_elem4) => { let (d, _, _) = (&b_load_dyn_elem4.dest, &b_load_dyn_elem4.op, &b_load_dyn_elem4.index_reg); Some(Some(*d)) }, Insn::Move(d, _) => Some(Some(*d)), Insn::EvalExprFallback(b_eval_expr_fallback2) => { let (_, d, _) = (&b_eval_expr_fallback2.fallback, &b_eval_expr_fallback2.dest, &b_eval_expr_fallback2.width); Some(Some(*d)) }, Insn::SetSigned(d) => Some(Some(*d)), Insn::ClearSigned(d) => Some(Some(*d)), Insn::DropXz(d) => Some(Some(*d)), Insn::RealToInt(d) => Some(Some(*d)), Insn::LoadSignalRange(b_load_signal_range2) => { let (d, _, _, _) = (&b_load_signal_range2.dest, &b_load_signal_range2.signal_id, &b_load_signal_range2.left, &b_load_signal_range2.right); Some(Some(*d)) }, Insn::LoadSignalBit(d, _, _) => Some(Some(*d)), Insn::BinOpConst(b_bin_op_const5) => { let (d, _, _, _) = (&b_bin_op_const5.dest, &b_bin_op_const5.src, &b_bin_op_const5.val, &b_bin_op_const5.kind); Some(Some(*d)) },
                Insn::NbaAssign(..)
                | Insn::NbaAssignRange(..)
                | Insn::NbaAssignRangeDyn(..)
                | Insn::NbaAssignBitDyn(..)
                | Insn::NbaAssignConst(..)
                | Insn::NbaAssignArray(..)
                | Insn::NbaAssignArrayRange(..)
                | Insn::NbaAssignArrayRead(..)
                | Insn::BlockingAssign(..)
                | Insn::BlockingAssignDelayed(..)
                | Insn::BlockingAssignDelayedReg(..)
                | Insn::BlockingAssignDelayedSliceReg(..)
                | Insn::NbaAssignDelayedReg(..)
                | Insn::BlockingAssignRange(..)
                | Insn::BlockingAssignRangeDyn(..)
                | Insn::BlockingAssignBitDyn(..)
                | Insn::BlockingAssignArray(..)
                | Insn::BlockingAssignArrayRange(..)
                | Insn::BlockingAssignString(..)
                | Insn::StmtFallback(..)
                | Insn::StoreDynElem(..)
                | Insn::StoreStaticLocal(..)
                | Insn::StoreMethodStatic(..)
                | Insn::InitLocalColl(..)
                | Insn::WaitDelayReg(..)
                | Insn::WaitEdge(..)
                | Insn::FormatWrite(..)
                | Insn::Nop => Some(None),
                _ => None,
            };
            // Fold / rewrite before the definition is applied.
            match &insns[i] {
                Insn::BinOpConst(b_bin_op_const6) => {let (d, src, k, kind) = (&b_bin_op_const6.dest, &b_bin_op_const6.src, &b_bin_op_const6.val, &b_bin_op_const6.kind);
                    if let Some(v) = known.get(src) {
                        let r = match kind {
                            BinOpConstKind::Add => v.add(k),
                            BinOpConstKind::Eq => v.is_equal(k),
                            BinOpConstKind::CaseEq => v.case_eq(k),
                            BinOpConstKind::Xor => v.bitwise_xor(k),
                            BinOpConstKind::And => v.bitwise_and(k),
                            BinOpConstKind::Or => v.bitwise_or(k),
                            BinOpConstKind::Mul => v.mul(k),
                            BinOpConstKind::Sub => v.sub(k),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                    // Source not known — the operand is a variable. Apply the
                    // same width-/sign-gated identity and zero reductions the
                    // two-register arm uses below, exactly when the constant
                    // is an unsigned, non-real, x/z-free integer narrow enough
                    // that the result stays bit-, width- and sign-identical:
                    //   x + 0 / x - 0 -> Move(d, x)      x * 1 -> Move(d, x)
                    //   x * 0 -> LoadConst(d, 0)
                    let k_clean = !k.is_real && !k.is_signed && !k.has_xz();
                    if k_clean {
                        let vw = known_width.get(src).copied();
                        let is_mul = matches!(kind, BinOpConstKind::Mul);
                        let addsub = matches!(kind, BinOpConstKind::Add | BinOpConstKind::Sub);
                        // §11.8.1: `signed_x + unsigned_0` has an UNSIGNED result,
                        // so folding it to `Move(d, signed_x)` would wrongly retain
                        // the source's signedness (`(-8'sd5 + 8'd0) < 0` must be 0,
                        // not 1). Only fold the identity to `Move` when the source
                        // is provably unsigned. (`x * 0 -> LoadConst(0)` below
                        // re-derives the result sign independently.)
                        let src_unsigned = known_signed.get(src) == Some(&false);
                        // §11.4.3: `x + 0 -> x`, `x * 1 -> x`, `x - 0 -> x`
                        // are only identity-preserving while `x` is provably
                        // 2-state; a live x/z bit must produce an all-x result.
                        let src_2state = known_2state.contains(src);
                        if let Some(vw) = vw {
                            let k_zero = k.is_nonzero() == Some(false);
                            let k_one = k.to_u64() == Some(1);
                            if src_2state
                                && src_unsigned
                                && k.width <= vw
                                && ((addsub && k_zero) || (is_mul && k_one))
                            {
                                let (d, src) = (*d, *src);
                                if let Some(v) = known.get(&src) {
                                    let r = v.clone();
                                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                    known.insert(d, r);
                                } else {
                                    insns[i] = Insn::Move(d, src);
                                    // `d` no longer holds a known constant; drop
                                    // any stale entry so a later instruction
                                    // cannot fold against it.
                                    known.remove(&d);
                                    known_width.remove(&d);
                                    known_signed.remove(&d);
                                }
                                folded += 1;
                                continue;
                            }
                            if is_mul && k_zero && src_2state {
                                let sign = known_signed
                                    .get(&src)
                                    .is_some_and(|&s| s && k.is_signed);
                                let mut r = Value::zero(vw.max(k.width));
                                r.is_signed = sign;
                                let d = *d;
                                insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                known.insert(d, r);
                                folded += 1;
                                continue;
                            }
                        }
                    }
                }
                // §11.4.x two-register ALU / unary folding (item-3 expansion):
                // when both operands (or the unary source) are already known
                // x/z-free constants in this linear block, evaluate the op
                // exactly as the four-state VM does and fold to a LoadConst.
                // Width and signedness are those of the folded `Value`, which
                // equals what the register would hold at run time.
                Insn::Add(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Sub(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Mul(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Div(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Mod(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Pow(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::BitAnd(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::BitOr(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::BitXor(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::BitXnor(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::LogAnd(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::LogOr(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Eq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Neq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::CaseEq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::CasezEq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::CasexEq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Lt(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Leq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Gt(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Geq(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Shl(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::Shr(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }, Insn::AShr(d, a, b) if known.contains_key(a) && known.contains_key(b) => {
                    let (av, bv) = (known[a].clone(), known[b].clone());
                    let r = {
                        let r = match insns[i] {
                            Insn::Add(..) => av.add(&bv),
                            Insn::Sub(..) => av.sub(&bv),
                            Insn::Mul(..) => av.mul(&bv),
                            Insn::Div(..) => av.div(&bv),
                            Insn::Mod(..) => av.modulo(&bv),
                            Insn::Pow(..) => av.power(&bv),
                            Insn::BitAnd(..) => av.bitwise_and(&bv),
                            Insn::BitOr(..) => av.bitwise_or(&bv),
                            Insn::BitXor(..) => av.bitwise_xor(&bv),
                            Insn::BitXnor(..) => av.bitwise_xor(&bv).bitwise_not(),
                            Insn::LogAnd(..) => av.logic_and(&bv),
                            Insn::LogOr(..) => av.logic_or(&bv),
                            Insn::Eq(..) => av.is_equal(&bv),
                            Insn::Neq(..) => av.is_not_equal(&bv),
                            Insn::CaseEq(..) => av.case_eq(&bv),
                            Insn::CasezEq(..) => av.casez_eq(&bv),
                            Insn::CasexEq(..) => av.casex_eq(&bv),
                            Insn::Lt(..) => av.less_than(&bv),
                            Insn::Leq(..) => av.less_equal(&bv),
                            Insn::Gt(..) => av.greater_than(&bv),
                            Insn::Geq(..) => av.greater_equal(&bv),
                            Insn::Shl(..) => av.shift_left(&bv),
                            Insn::Shr(..) => av.shift_right(&bv),
                            Insn::AShr(..) => av.arith_shift_right(&bv),
                            _ => unreachable!(),
                        };
                        r
                    };
                    let d = *d;
                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                    known.insert(d, r);
                    folded += 1;
                    continue;
                }
                // Unary folding.
                Insn::BitNot(d, s) => {
                    let sv = known.get(s).map(|v| v.clone());
                    if let Some(sv) = sv {
                        let r = match insns[i] {
                            Insn::BitNot(..) => sv.bitwise_not(),
                            Insn::LogNot(..) => sv.logic_not(),
                            Insn::Negate(..) => {
                                let mut rv = if sv.is_real {
                                    sv.negate()
                                } else {
                                    Value::zero(sv.width).sub(&sv).resize(sv.width)
                                };
                                rv.is_signed = sv.is_signed;
                                rv
                            }
                            Insn::ReduceAnd(..) => sv.reduce_and(),
                            Insn::ReduceOr(..) => sv.reduce_or(),
                            Insn::ReduceXor(..) => sv.reduce_xor(),
                            _ => unreachable!(),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }, Insn::LogNot(d, s) => {
                    let sv = known.get(s).map(|v| v.clone());
                    if let Some(sv) = sv {
                        let r = match insns[i] {
                            Insn::BitNot(..) => sv.bitwise_not(),
                            Insn::LogNot(..) => sv.logic_not(),
                            Insn::Negate(..) => {
                                let mut rv = if sv.is_real {
                                    sv.negate()
                                } else {
                                    Value::zero(sv.width).sub(&sv).resize(sv.width)
                                };
                                rv.is_signed = sv.is_signed;
                                rv
                            }
                            Insn::ReduceAnd(..) => sv.reduce_and(),
                            Insn::ReduceOr(..) => sv.reduce_or(),
                            Insn::ReduceXor(..) => sv.reduce_xor(),
                            _ => unreachable!(),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }, Insn::Negate(d, s) => {
                    let sv = known.get(s).map(|v| v.clone());
                    if let Some(sv) = sv {
                        let r = match insns[i] {
                            Insn::BitNot(..) => sv.bitwise_not(),
                            Insn::LogNot(..) => sv.logic_not(),
                            Insn::Negate(..) => {
                                let mut rv = if sv.is_real {
                                    sv.negate()
                                } else {
                                    Value::zero(sv.width).sub(&sv).resize(sv.width)
                                };
                                rv.is_signed = sv.is_signed;
                                rv
                            }
                            Insn::ReduceAnd(..) => sv.reduce_and(),
                            Insn::ReduceOr(..) => sv.reduce_or(),
                            Insn::ReduceXor(..) => sv.reduce_xor(),
                            _ => unreachable!(),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }, Insn::ReduceAnd(d, s) => {
                    let sv = known.get(s).map(|v| v.clone());
                    if let Some(sv) = sv {
                        let r = match insns[i] {
                            Insn::BitNot(..) => sv.bitwise_not(),
                            Insn::LogNot(..) => sv.logic_not(),
                            Insn::Negate(..) => {
                                let mut rv = if sv.is_real {
                                    sv.negate()
                                } else {
                                    Value::zero(sv.width).sub(&sv).resize(sv.width)
                                };
                                rv.is_signed = sv.is_signed;
                                rv
                            }
                            Insn::ReduceAnd(..) => sv.reduce_and(),
                            Insn::ReduceOr(..) => sv.reduce_or(),
                            Insn::ReduceXor(..) => sv.reduce_xor(),
                            _ => unreachable!(),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }, Insn::ReduceOr(d, s) => {
                    let sv = known.get(s).map(|v| v.clone());
                    if let Some(sv) = sv {
                        let r = match insns[i] {
                            Insn::BitNot(..) => sv.bitwise_not(),
                            Insn::LogNot(..) => sv.logic_not(),
                            Insn::Negate(..) => {
                                let mut rv = if sv.is_real {
                                    sv.negate()
                                } else {
                                    Value::zero(sv.width).sub(&sv).resize(sv.width)
                                };
                                rv.is_signed = sv.is_signed;
                                rv
                            }
                            Insn::ReduceAnd(..) => sv.reduce_and(),
                            Insn::ReduceOr(..) => sv.reduce_or(),
                            Insn::ReduceXor(..) => sv.reduce_xor(),
                            _ => unreachable!(),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }, Insn::ReduceXor(d, s) => {
                    let sv = known.get(s).map(|v| v.clone());
                    if let Some(sv) = sv {
                        let r = match insns[i] {
                            Insn::BitNot(..) => sv.bitwise_not(),
                            Insn::LogNot(..) => sv.logic_not(),
                            Insn::Negate(..) => {
                                let mut rv = if sv.is_real {
                                    sv.negate()
                                } else {
                                    Value::zero(sv.width).sub(&sv).resize(sv.width)
                                };
                                rv.is_signed = sv.is_signed;
                                rv
                            }
                            Insn::ReduceAnd(..) => sv.reduce_and(),
                            Insn::ReduceOr(..) => sv.reduce_or(),
                            Insn::ReduceXor(..) => sv.reduce_xor(),
                            _ => unreachable!(),
                        };
                        let d = *d;
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }
                // Identity / zero strength reductions (item-2 expansion,
                // gated on the magnitude operand's tracked WIDTH so a wider
                // constant cannot narrow the result, and on the constant being
                // an unsigned, non-real, x/z-free integer so the rewrite is
                // bit-, width- AND sign-identical to the original op):
                //   x + 0 == x    x - 0 == x    x * 1 == x   (result = x)
                //   x * 0 == 0                               (width = max)
                // A `Move`-based rewrite additionally requires the constant's
                // declared width <= x's width so max(x.w, k.w) == x.w. The
                // shift-strength reductions (`x*2^k -> Shl`, unsigned `x/2^k
                // -> Shr`, `x%2^k -> BitAnd`) need a register holding the
                // EXPONENT/mask, which never exists in the stream (only the
                // shifted value 2^k is materialized), so they are not folded
                // here.
                Insn::Add(d, a, b) => {
                    // One operand known-constant, the other a variable (not
                    // known): the both-known case is handled by the ALU arm
                    // above and folded to a LoadConst.
                    let a_known = known.contains_key(a);
                    let b_known = known.contains_key(b);
                    if a_known ^ b_known {
                        let (kr, vr) = if a_known { (*a, *b) } else { (*b, *a) };
                        let k = &known[&kr];
                        let vw = known_width.get(&vr).copied();
                        let addsub = matches!(insns[i], Insn::Add(..) | Insn::Sub(..));
                        let k_int = !k.is_real && !k.is_signed && !k.has_xz();
                        let k_zero = k_int && k.is_nonzero() == Some(false);
                        let k_one = k_int && k.to_u64() == Some(1);
                        // §11.8.1 sign-preservation: folding `signed_x + 0` to
                        // `Move` retains the source's signedness, but the result
                        // of a signed+unsigned op is unsigned, so prove the
                        // variable operand (not just `k`) is unsigned too.
                        let src_unsigned = known_signed.get(&vr) == Some(&false);
                        let src_2state = known_2state.contains(&vr);
                        if let Some(vw) = vw {
                            // Result (width = x.w, value = x, sign = x.s).
                            if src_2state && src_unsigned
                                && k.width <= vw
                                && ((addsub && k_zero) || (k_one && !addsub))
                            {
                                let (d, vr) = (*d, vr);
                                if let Some(v) = known.get(&vr) {
                                    let r = v.clone();
                                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                    known.insert(d, r);
                                } else {
                                    insns[i] = Insn::Move(d, vr);
                                    // `d` no longer holds a known constant; drop
                                    // any stale entry so a later instruction
                                    // cannot fold against it.
                                    known.remove(&d);
                                    known_width.remove(&d);
                                    known_signed.remove(&d);
                                }
                                folded += 1;
                                continue;
                            }
                            // x * 0 == 0 at width = max(x.w, k.w); sign is the
                            // product of source signs (known when x tracked).
                            if !addsub && k_zero && src_2state {
                                let sign = known_signed
                                    .get(&vr)
                                    .is_some_and(|&s| s && k.is_signed);
                                let mut r = Value::zero(vw.max(k.width));
                                r.is_signed = sign;
                                let d = *d;
                                insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                known.insert(d, r);
                                folded += 1;
                                continue;
                            }
                        }
                    }
                }, Insn::Sub(d, a, b) => {
                    // One operand known-constant, the other a variable (not
                    // known): the both-known case is handled by the ALU arm
                    // above and folded to a LoadConst.
                    let a_known = known.contains_key(a);
                    let b_known = known.contains_key(b);
                    if a_known ^ b_known {
                        let (kr, vr) = if a_known { (*a, *b) } else { (*b, *a) };
                        let k = &known[&kr];
                        let vw = known_width.get(&vr).copied();
                        let addsub = matches!(insns[i], Insn::Add(..) | Insn::Sub(..));
                        let k_int = !k.is_real && !k.is_signed && !k.has_xz();
                        let k_zero = k_int && k.is_nonzero() == Some(false);
                        let k_one = k_int && k.to_u64() == Some(1);
                        // §11.8.1 sign-preservation: `signed_x - unsigned_0` has
                        // an unsigned result, so prove the variable operand (not
                        // just `k`) is unsigned before folding to `Move`.
                        let src_unsigned = known_signed.get(&vr) == Some(&false);
                        let src_2state = known_2state.contains(&vr);
                        if let Some(vw) = vw {
                            // Result (width = x.w, value = x, sign = x.s).
                            // `x - 0 == x` only when the constant zero is the
                            // RIGHT operand; `Sub(0, x)` is `-x`, not `x`, so
                            // the zero-identity fold must require `!a_known`.
                            if src_2state && src_unsigned
                                && k.width <= vw
                                && !a_known
                                && ((addsub && k_zero) || (k_one && !addsub))
                            {
                                let (d, vr) = (*d, vr);
                                if let Some(v) = known.get(&vr) {
                                    let r = v.clone();
                                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                    known.insert(d, r);
                                } else {
                                    insns[i] = Insn::Move(d, vr);
                                    // `d` no longer holds a known constant; drop
                                    // any stale entry so a later instruction
                                    // cannot fold against it.
                                    known.remove(&d);
                                    known_width.remove(&d);
                                    known_signed.remove(&d);
                                }
                                folded += 1;
                                continue;
                            }
                            // x * 0 == 0 at width = max(x.w, k.w); sign is the
                            // product of source signs (known when x tracked).
                            if !addsub && k_zero && src_2state {
                                let sign = known_signed
                                    .get(&vr)
                                    .is_some_and(|&s| s && k.is_signed);
                                let mut r = Value::zero(vw.max(k.width));
                                r.is_signed = sign;
                                let d = *d;
                                insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                known.insert(d, r);
                                folded += 1;
                                continue;
                            }
                        }
                    }
                }, Insn::Mul(d, a, b) => {
                    // One operand known-constant, the other a variable (not
                    // known): the both-known case is handled by the ALU arm
                    // above and folded to a LoadConst.
                    let a_known = known.contains_key(a);
                    let b_known = known.contains_key(b);
                    if a_known ^ b_known {
                        let (kr, vr) = if a_known { (*a, *b) } else { (*b, *a) };
                        let k = &known[&kr];
                        let vw = known_width.get(&vr).copied();
                        let addsub = matches!(insns[i], Insn::Add(..) | Insn::Sub(..));
                        let k_int = !k.is_real && !k.is_signed && !k.has_xz();
                        let k_zero = k_int && k.is_nonzero() == Some(false);
                        let k_one = k_int && k.to_u64() == Some(1);
                        // §11.8.1 sign-preservation: `signed_x * unsigned_1` has
                        // an unsigned result, so prove the variable operand is
                        // unsigned before folding `x * 1` to `Move`.
                        let src_unsigned = known_signed.get(&vr) == Some(&false);
                        let src_2state = known_2state.contains(&vr);
                        if let Some(vw) = vw {
                            // Result (width = x.w, value = x, sign = x.s).
                            if src_2state && src_unsigned
                                && k.width <= vw
                                && ((addsub && k_zero) || (k_one && !addsub))
                            {
                                let (d, vr) = (*d, vr);
                                if let Some(v) = known.get(&vr) {
                                    let r = v.clone();
                                    insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                    known.insert(d, r);
                                } else {
                                    insns[i] = Insn::Move(d, vr);
                                    // `d` no longer holds a known constant; drop
                                    // any stale entry so a later instruction
                                    // cannot fold against it.
                                    known.remove(&d);
                                    known_width.remove(&d);
                                    known_signed.remove(&d);
                                }
                                folded += 1;
                                continue;
                            }
                            // x * 0 == 0 at width = max(x.w, k.w); sign is the
                            // product of source signs (known when x tracked).
                            if !addsub && k_zero && src_2state {
                                let sign = known_signed
                                    .get(&vr)
                                    .is_some_and(|&s| s && k.is_signed);
                                let mut r = Value::zero(vw.max(k.width));
                                r.is_signed = sign;
                                let d = *d;
                                insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                known.insert(d, r);
                                folded += 1;
                                continue;
                            }
                        }
                    }
                }
                // Dead constant branches: a conditional branch whose condition
                // (or fused comparison operands) are already known in this
                // block jumps deterministically. Folding to `Jump`/`Nop` keeps
                // every index in place (both are single-slot), so targets stay
                // valid; `Jump` removes the never-fall-through path, `Nop` the
                // never-taken one. Mirrors the exact exec-time predicates:
                //   BranchIfFalse jumps unless the value is_true
                //   BranchUnlessZero jumps unless DEFINITE zero
                //   CmpBranch/_Const jumps unless the compare result is_true
                Insn::BranchIfFalse(cond, target) => {
                    if let Some(cv) = known.get(cond) {
                        insns[i] = if cv.is_true() {
                            Insn::Nop
                        } else {
                            Insn::Jump(*target)
                        };
                        folded += 1;
                        continue;
                    }
                }
                Insn::BranchUnlessZero(cond, target) => {
                    if let Some(cv) = known.get(cond) {
                        insns[i] = if cv.is_nonzero() == Some(false) {
                            Insn::Nop
                        } else {
                            Insn::Jump(*target)
                        };
                        folded += 1;
                        continue;
                    }
                }
                Insn::CmpBranchConst(d) => {
                    let CmpBranchConstData {
                        kind,
                        src,
                        val: k,
                        tmp: _tmp,
                        target,
                    } = &**d;
                    if let Some(sv) = known.get(src) {
                        use BinOpConstKind as K;
                        let res = match kind {
                            K::Eq => sv.is_equal(k),
                            K::CaseEq => sv.case_eq(k),
                            _ => unreachable!("constant branch requires equality"),
                        };
                        insns[i] = if res.is_true() {
                            Insn::Nop
                        } else {
                            Insn::Jump(*target)
                        };
                        folded += 1;
                        continue;
                    }
                }
                Insn::CmpBranch(b_cmp_branch10) => {let (kind, l, r, _tmp, target) = (&b_cmp_branch10.kind, &b_cmp_branch10.l, &b_cmp_branch10.r, &b_cmp_branch10.r#tmp, &b_cmp_branch10.target);
                    if known.contains_key(l) && known.contains_key(r) {
                        use CmpKind as CK;
                        let lv = &known[l];
                        let rv = &known[r];
                        let res = match kind {
                            CK::Eq => lv.is_equal(rv),
                            CK::Neq => lv.is_not_equal(rv),
                            CK::CaseEq => lv.case_eq(rv),
                            CK::Lt => lv.less_than(rv),
                            CK::Leq => lv.less_equal(rv),
                            CK::Gt => lv.greater_than(rv),
                            CK::Geq => lv.greater_equal(rv),
                        };
                        insns[i] = if res.is_true() {
                            Insn::Nop
                        } else {
                            Insn::Jump(*target)
                        };
                        folded += 1;
                        continue;
                    }
                }
                // Constant selector: `c ? a : b` with a known non-zero/zero
                // selector folds to the chosen arm (the x-selector bit-merge
                // cannot arise on a known constant).
                Insn::Select(b_select6) => {let (d, c, a, b) = (&b_select6.dest, &b_select6.cond, &b_select6.r#then, &b_select6.r#else);
                    if let Some(cv) = known.get(c) {
                        // §11.4.7 / §5.7.1: a real `-0.0` condition is false and a
                        // >64-bit zero (e.g. `128'h1_0000_0000_0000_0000_0..._0`)
                        // is zero; `is_nonzero()` handles both (and x/z — already
                        // excluded above) without ever truncating through to_u64.
                        if !cv.has_xz() && let Some(take_a) = cv.is_nonzero() {
                            let src = if take_a { a } else { b };
                            if let Some(sv) = known.get(src) {
                                let r = sv.clone();
                                let rr = *d;
                                insns[i] = Insn::LoadConst(rr, Box::new(r.clone()));
                                known.insert(rr, r);
                                folded += 1;
                                continue;
                            }
                            // Sel src not known: leave a `Move` from the arm.
                            let rr = *d;
                            insns[i] = Insn::Move(rr, *src);
                            // `d` no longer holds a known constant; drop any stale
                            // entry so a later instruction cannot fold against it.
                            known.remove(&rr);
                            known_width.remove(&rr);
                            known_signed.remove(&rr);
                            folded += 1;
                            continue;
                        }
                    }
                }
                // Constant Move / MoveResize: the source is already known, so
                // the copy is a load (bit-exact, same width/sign).
                Insn::Move(d, s) => {
                    if d != s {
                        if let Some(sv) = known.get(s) {
                            let r = sv.clone();
                            let d = *d;
                            insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                            known.insert(d, r);
                            folded += 1;
                            continue;
                        }
                    }
                }
                Insn::MoveResize(d, s, w) => {
                    // Move+Resize: the source is known, so this is a resize of
                    // a known constant. Must apply the resize width `w` (the
                    // plain Move fold is width-idempotent, but a resize is
                    // not — ignoring it would widen/narrow the constant and
                    // diverge on e.g. a signed post-index rescaling).
                    if d != s {
                        if let Some(sv) = known.get(s) {
                            let r = sv.resize_for_assign(*w);
                            let d = *d;
                            insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                            known.insert(d, r);
                            folded += 1;
                            continue;
                        }
                    }
                }
                // Strength reductions / algebraic identities (item-2
                // expansion). Shift-amount and Power-exponent result widths
                // are SELF-DETERMINED (they do not widen the result), so
                // these rewrites cannot lose width and are bit-exact for any
                // register width of the magnitude operand:
                //   x << 0 == x << 0 == x >> 0 == x        (width = x's width)
                //   x ** 1 == x                             (Pow width = base)
                //   x ** 2 == x * x                         (Mul of base at base width)
                Insn::Shl(d, a, amt) if known
                        .get(amt)
                        .is_some_and(|v| !v.is_real && v.is_nonzero() == Some(false)) => {
                    let (d, a) = (*d, *a);
                    if let Some(av) = known.get(&a) {
                        let r = av.clone();
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                    } else {
                        insns[i] = Insn::Move(d, a);
                        // `d` no longer holds a known constant; drop any stale
                        // entry so a later instruction cannot fold against it.
                        known.remove(&d);
                        known_width.remove(&d);
                        known_signed.remove(&d);
                    }
                    folded += 1;
                    continue;
                }, Insn::Shr(d, a, amt) if known
                        .get(amt)
                        .is_some_and(|v| !v.is_real && v.is_nonzero() == Some(false)) => {
                    let (d, a) = (*d, *a);
                    if let Some(av) = known.get(&a) {
                        let r = av.clone();
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                    } else {
                        insns[i] = Insn::Move(d, a);
                        // `d` no longer holds a known constant; drop any stale
                        // entry so a later instruction cannot fold against it.
                        known.remove(&d);
                        known_width.remove(&d);
                        known_signed.remove(&d);
                    }
                    folded += 1;
                    continue;
                }, Insn::AShr(d, a, amt) if known
                        .get(amt)
                        .is_some_and(|v| !v.is_real && v.is_nonzero() == Some(false)) => {
                    let (d, a) = (*d, *a);
                    if let Some(av) = known.get(&a) {
                        let r = av.clone();
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                    } else {
                        insns[i] = Insn::Move(d, a);
                        // `d` no longer holds a known constant; drop any stale
                        // entry so a later instruction cannot fold against it.
                        known.remove(&d);
                        known_width.remove(&d);
                        known_signed.remove(&d);
                    }
                    folded += 1;
                    continue;
                }
                Insn::Pow(d, a, b) => {
                    let (d, a, b) = (*d, *a, *b);
                    // `x ** e` may only fold to `x` / `x * x` when the exponent is
                    // exactly 1 / 2 as a signed number: an x/z exponent (e.g.
                    // `4'b0x01`), a number whose lower 64 bits merely look like
                    // 1/2 (>64-bit truncation, e.g. `128'h1_0000_0000_0000_0001`),
                    // or a signed negative (−1 via `1'sb1`, −2 via `2'sb10`) all
                    // yield an all-`x` result and must NOT be folded.
                    if let Some(bv) = known.get(&b) {
                        if !bv.is_real && !bv.has_xz() && bv.width <= 64 {
                            let exp = bv.to_i64();
                            if exp == Some(1) {
                                // x ** 1 == x, width = base width. Per §11.4.3,
                                // power with an x/z base yields an all-x result,
                                // so the `Move` fold is only sound while the
                                // base is provably 2-state.
                                if known_2state.contains(&a) {
                                    if let Some(av) = known.get(&a) {
                                        let r = av.clone();
                                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                                        known.insert(d, r);
                                    } else {
                                        insns[i] = Insn::Move(d, a);
                                        // `d` no longer holds a known constant; drop
                                        // any stale entry so a later instruction
                                        // cannot fold against it.
                                        known.remove(&d);
                                        known_width.remove(&d);
                                        known_signed.remove(&d);
                                    }
                                    folded += 1;
                                }
                                continue;
                            }
                            if exp == Some(2) {
                                // x ** 2 == x * x (base self-multiplied at base width).
                                insns[i] = Insn::Mul(d, a, a);
                                // `d`'s old entry (e.g. a LoadConst) is stale now:
                                // `a*a` is a runtime multiply, not that constant.
                                known.remove(&d);
                                known_width.remove(&d);
                                known_signed.remove(&d);
                                folded += 1;
                                continue;
                            }
                        }
                    }
                }
                // Constant Concat: every element known, concatenate once exactly
                // as the VM's `Value::concat` does (same width = sum of parts).
                // An x/z or fill part is skipped: concatenating it folds to a
                // wide LoadConst whose x-fill shape the two-state admission
                // gates (it must keep the RangeFillXW path for things like
                // `q = {W{1'bx}}`). Leave those to the type-lowering (always
                // correct, just not pre-folded).
                Insn::Concat(d, parts) => {
                    if parts.iter().all(|&p| known.contains_key(&p))
                        && parts.iter().all(|&p| {
                            let v = &known[&p];
                            !v.is_fill && !v.has_xz()
                        })
                    {
                        let vals: Vec<Value> = parts.iter().map(|&p| known[&p].clone()).collect();
                        let d = *d;
                        let r = Value::concat(&vals);
                        insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                        known.insert(d, r);
                        folded += 1;
                        continue;
                    }
                }
                // Constant Replicate: src known, replicate n times exactly as
                // the VM's `Value::replicate` (width = n * src.width). Skipped
                // for an x/z or fill source: the wide x-fill (e.g. `{W{1'bx}}`)
                // folds to a LoadConst the two-state admission gates, whereas
                // leaving the Replicate lets it lower to RangeFillXW (see the
                // Concat arm above).
                Insn::Replicate(d, s, n) => {
                    if let Some(sv) = known.get(s) {
                        if !sv.is_fill && !sv.has_xz() {
                            let d = *d;
                            let r = sv.replicate(*n as usize);
                            insns[i] = Insn::LoadConst(d, Box::new(r.clone()));
                            known.insert(d, r);
                            folded += 1;
                            continue;
                        }
                    }
                }
                Insn::BlockingAssignBitDyn(sig, idx, val) => {
                    if let Some(u) = known.get(idx).and_then(|v| const_index(v)) {
                        let w = signal_widths.get(*sig as usize).copied().unwrap_or(0);
                        if u < w {
                            insns[i] = Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(*sig, u, u, *val));
                            folded += 1;
                        }
                    }
                }
                Insn::NbaAssignBitDyn(sig, idx, val) => {
                    if let Some(u) = known.get(idx).and_then(|v| const_index(v)) {
                        let w = signal_widths.get(*sig as usize).copied().unwrap_or(0);
                        if u < w {
                            insns[i] = Insn::NbaAssignRange(NbaAssignRangeData::boxed(*sig, u, u, *val));
                            folded += 1;
                        }
                    }
                }
                Insn::BitSelect(d, base, idx) => {
                    if let Some(u) = known.get(idx).and_then(|v| const_index(v)) {
                        insns[i] = Insn::BitSelectConst(*d, *base, u);
                        folded += 1;
                    }
                }
                // A range store whose bounds were computed from parameters
                // and only became constants here: the constant form lowers
                // to two-state, the dynamic one bailed every such flop on
                // two SoCs (16 on c906, 25 on c910).
                Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn2) if fold_stores & 1 != 0 => { let (sig, h, l, val) = (&b_blocking_assign_range_dyn2.signal_id, &b_blocking_assign_range_dyn2.hi_reg, &b_blocking_assign_range_dyn2.lo_reg, &b_blocking_assign_range_dyn2.value_reg); {
                    let kh = known.get(h).and_then(|v| const_index(v));
                    let kl = known.get(l).and_then(|v| const_index(v));
                    if let (Some(uh), Some(ul)) = (kh, kl) {
                        let w = signal_widths.get(*sig as usize).copied().unwrap_or(0);
                        let (hi, lo) = (uh.max(ul), uh.min(ul));
                        if hi < w {
                            insns[i] = if matches!(insns[i], Insn::NbaAssignRangeDyn(..)) {
                                Insn::NbaAssignRange(NbaAssignRangeData::boxed(*sig, hi, lo, *val))
                            } else {
                                Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(*sig, hi, lo, *val))
                            };
                            folded += 1;
                        }
                    }
                } }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn2) if fold_stores & 1 != 0 => { let (sig, h, l, val) = (&b_nba_assign_range_dyn2.signal_id, &b_nba_assign_range_dyn2.hi_reg, &b_nba_assign_range_dyn2.lo_reg, &b_nba_assign_range_dyn2.value_reg); {
                    let kh = known.get(h).and_then(|v| const_index(v));
                    let kl = known.get(l).and_then(|v| const_index(v));
                    if let (Some(uh), Some(ul)) = (kh, kl) {
                        let w = signal_widths.get(*sig as usize).copied().unwrap_or(0);
                        let (hi, lo) = (uh.max(ul), uh.min(ul));
                        if hi < w {
                            insns[i] = if matches!(insns[i], Insn::NbaAssignRangeDyn(..)) {
                                Insn::NbaAssignRange(NbaAssignRangeData::boxed(*sig, hi, lo, *val))
                            } else {
                                Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(*sig, hi, lo, *val))
                            };
                            folded += 1;
                        }
                    }
                } }
                // A constant element of a dense array is a signal of its own:
                // `mem[K][hi:lo] <= v` is a range store on that signal (376
                // c910 flops bailed on the array form), and `mem[K] <= v` a
                // whole store when the widths agree.
                Insn::BlockingAssignArrayRange(b_blocking_assign_array_range) if fold_stores & 2 != 0 => { let (_, _, _, _, _) = (&b_blocking_assign_array_range.array, &b_blocking_assign_array_range.index_reg, &b_blocking_assign_array_range.hi_reg, &b_blocking_assign_array_range.lo_reg, &b_blocking_assign_array_range.value_reg); {
                    let (arr, idx, h, l, val, nba) = match &insns[i] {
                        Insn::BlockingAssignArrayRange(d) => (
                            d.array.as_ref(),
                            d.index_reg,
                            d.hi_reg,
                            d.lo_reg,
                            d.value_reg,
                            false,
                        ),
                        Insn::NbaAssignArrayRange(d) => (
                            d.array.as_ref(),
                            d.index_reg,
                            d.hi_reg,
                            d.lo_reg,
                            d.value_reg,
                            true,
                        ),
                        _ => unreachable!(),
                    };
                    let &ArrayOperand::Dense {
                        first_id,
                        lo: alo,
                        hi: ahi,
                        ..
                    } = arr
                    else {
                        continue;
                    };
                    let ki = known.get(&idx).and_then(|v| const_index(v));
                    let kh = known.get(&h).and_then(|v| const_index(v));
                    let kl = known.get(&l).and_then(|v| const_index(v));
                    if let (Some(ui), Some(uh), Some(ul)) = (ki, kh, kl) {
                        let ui = ui as i64;
                        if ui >= alo && ui <= ahi {
                            let elem = first_id + (ui - alo) as usize;
                            let w = signal_widths.get(elem).copied().unwrap_or(0);
                            let (hi, lo) = (uh.max(ul), uh.min(ul));
                            if hi < w {
                                insns[i] = if nba {
                                    Insn::NbaAssignRange(NbaAssignRangeData::boxed(elem as SigId, hi, lo, val))
                                } else {
                                    Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(elem as SigId, hi, lo, val))
                                };
                                folded += 1;
                            }
                        }
                    }
                } }, Insn::NbaAssignArrayRange(b_nba_assign_array_range) if fold_stores & 2 != 0 => { let (_, _, _, _, _) = (&b_nba_assign_array_range.array, &b_nba_assign_array_range.index_reg, &b_nba_assign_array_range.hi_reg, &b_nba_assign_array_range.lo_reg, &b_nba_assign_array_range.value_reg); {
                    let (arr, idx, h, l, val, nba) = match &insns[i] {
                        Insn::BlockingAssignArrayRange(d) => (
                            d.array.as_ref(),
                            d.index_reg,
                            d.hi_reg,
                            d.lo_reg,
                            d.value_reg,
                            false,
                        ),
                        Insn::NbaAssignArrayRange(d) => (
                            d.array.as_ref(),
                            d.index_reg,
                            d.hi_reg,
                            d.lo_reg,
                            d.value_reg,
                            true,
                        ),
                        _ => unreachable!(),
                    };
                    let &ArrayOperand::Dense {
                        first_id,
                        lo: alo,
                        hi: ahi,
                        ..
                    } = arr
                    else {
                        continue;
                    };
                    let ki = known.get(&idx).and_then(|v| const_index(v));
                    let kh = known.get(&h).and_then(|v| const_index(v));
                    let kl = known.get(&l).and_then(|v| const_index(v));
                    if let (Some(ui), Some(uh), Some(ul)) = (ki, kh, kl) {
                        let ui = ui as i64;
                        if ui >= alo && ui <= ahi {
                            let elem = first_id + (ui - alo) as usize;
                            let w = signal_widths.get(elem).copied().unwrap_or(0);
                            let (hi, lo) = (uh.max(ul), uh.min(ul));
                            if hi < w {
                                insns[i] = if nba {
                                    Insn::NbaAssignRange(NbaAssignRangeData::boxed(elem as SigId, hi, lo, val))
                                } else {
                                    Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(elem as SigId, hi, lo, val))
                                };
                                folded += 1;
                            }
                        }
                    }
                } }
                Insn::BlockingAssignArray(b_blocking_assign_array) if fold_stores & 4 != 0 => { let (_, _, _, _) = (&b_blocking_assign_array.array, &b_blocking_assign_array.index_reg, &b_blocking_assign_array.value_reg, &b_blocking_assign_array.width); {
                    let (arr, idx, val, w, nba) = match &insns[i] {
                        Insn::BlockingAssignArray(d) => {
                            (d.array.as_ref(), d.index_reg, d.value_reg, d.width, false)
                        }
                        Insn::NbaAssignArray(d) => {
                            (d.array.as_ref(), d.index_reg, d.value_reg, d.width, true)
                        }
                        _ => unreachable!(),
                    };
                    let &ArrayOperand::Dense {
                        first_id,
                        lo: alo,
                        hi: ahi,
                        ..
                    } = arr
                    else {
                        continue;
                    };
                    if let Some(ui) = known.get(&idx).and_then(|v| const_index(v)) {
                        let ui = ui as i64;
                        if ui >= alo && ui <= ahi {
                            let elem = first_id + (ui - alo) as usize;
                            if signal_widths.get(elem).copied() == Some(w) {
                                insns[i] = if nba {
                                    Insn::NbaAssign(elem as SigId, val, w)
                                } else {
                                    Insn::BlockingAssign(elem as SigId, val, w)
                                };
                                folded += 1;
                            }
                        }
                    }
                } }, Insn::NbaAssignArray(b_nba_assign_array) if fold_stores & 4 != 0 => { let (_, _, _, _) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width); {
                    let (arr, idx, val, w, nba) = match &insns[i] {
                        Insn::BlockingAssignArray(d) => {
                            (d.array.as_ref(), d.index_reg, d.value_reg, d.width, false)
                        }
                        Insn::NbaAssignArray(d) => {
                            (d.array.as_ref(), d.index_reg, d.value_reg, d.width, true)
                        }
                        _ => unreachable!(),
                    };
                    let &ArrayOperand::Dense {
                        first_id,
                        lo: alo,
                        hi: ahi,
                        ..
                    } = arr
                    else {
                        continue;
                    };
                    if let Some(ui) = known.get(&idx).and_then(|v| const_index(v)) {
                        let ui = ui as i64;
                        if ui >= alo && ui <= ahi {
                            let elem = first_id + (ui - alo) as usize;
                            if signal_widths.get(elem).copied() == Some(w) {
                                insns[i] = if nba {
                                    Insn::NbaAssign(elem as SigId, val, w)
                                } else {
                                    Insn::BlockingAssign(elem as SigId, val, w)
                                };
                                folded += 1;
                            }
                        }
                    }
                } }
                // `[l:r]` with both bounds folded to non-negative 32-bit
                // constants is exactly `RangeSelectConst` (the dynamic form
                // only differs for a negative low bound, which takes the
                // signed x-fill path). The const form lowers to two-state;
                // the dynamic one bails the whole block.
                Insn::RangeSelect(b_range_select5) => {let (d, base, l, r) = (&b_range_select5.dest, &b_range_select5.base, &b_range_select5.left, &b_range_select5.right);
                    let kl = known.get(l).and_then(|v| const_index(v));
                    let kr = known.get(r).and_then(|v| const_index(v));
                    if let (Some(ul), Some(ur)) = (kl, kr) {
                        if ul <= i32::MAX as u32 && ur <= i32::MAX as u32 {
                            insns[i] = Insn::RangeSelectConst(RangeSelectConstData::boxed(*d, *base, ul.max(ur), ul.min(ur)));
                            folded += 1;
                        }
                    }
                }
                // §11.6.1, §11.8.1: an index such as `N*2 + 1` changes the sign
                // and the width of its constants before it calculates.
                insn @ (Insn::SetSigned(r) | Insn::ClearSigned(r) | Insn::Resize(r, _))
                    if fold_stores & 8 != 0 =>
                {
                    if let Some(constant) = known.get(r) {
                        let mut constant = constant.clone();
                        match insn {
                            Insn::Resize(_, w) if constant.width == *w => {}
                            Insn::Resize(_, w) => constant = constant.resize_for_assign(*w),
                            _ => constant.is_signed = matches!(insn, Insn::SetSigned(_)),
                        }
                        insns[i] = Insn::LoadConst(*r, Box::new(constant));
                        folded += 1;
                    }
                }
                _ => {}
            }
            match dest {
                Some(Some(d)) => {
                    if let Insn::LoadConst(_, k) = &insns[i] {
                        known.insert(d, (**k).clone());
                    } else {
                        known.remove(&d);
                    }
                    // Exact width/signedness of the value this definition
                    // produces, when determinable. Mirrors the value semantics
                    // of each instruction so the strength folds are precise.
                    match measure_ws(&insns[i], &known_width, &known_signed, signal_widths) {
                        Some((w, s)) => {
                            known_width.insert(d, w);
                            known_signed.insert(d, s);
                        }
                        None => {
                            known_width.remove(&d);
                            known_signed.remove(&d);
                        }
                    }
                    // Provable 2-state-ness (§11.4.3): a live signal, call,
                    // array/process load, etc. can hold x/z, so only {
                    // known-clean constants, DropXz, and pure ops over
                    // already-proven-2-state sources stay 2-state.
                    match define_is_2state(&insns[i], &known_2state) {
                        true => {
                            known_2state.insert(d);
                        }
                        false => {
                            known_2state.remove(&d);
                        }
                    }
                }
                Some(None) => {}
                None => {
                    known.clear();
                    known_width.clear();
                    known_signed.clear();
                    known_2state.clear();
                }
            }
            if matches!(
                insns[i],
                Insn::Jump(..)
                    | Insn::BranchIfFalse(..)
                    | Insn::BranchUnlessZero(..)
                    | Insn::BranchIfSignalFalse(..)
                    | Insn::CmpBranch(..)
                    | Insn::CmpBranchConst(..)
                    | Insn::CaseJump(..)
                    | Insn::CaseMaskJump(..)
            ) {
                known.clear();
                known_width.clear();
                known_signed.clear();
            }
        }
        if folded == 0 {
            return;
        }
        // Drop constant loads nothing reads (the folded chain's temporaries).
        // A `LoadConst` and the `Nop` replacing it read no register, so the
        // counts stay exact through the loop.
        let mut dead = 0usize;
        let rr = RegReaders::new(insns);
        for i in 0..n {
            let Insn::LoadConst(d, _) = &insns[i] else {
                continue;
            };
            let d = *d;
            let read = rr.read_outside(insns, d, &[i]);
            if !read {
                insns[i] = Insn::Nop;
                dead += 1;
            }
        }
        static STATS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *STATS.get_or_init(|| std::env::var_os("XEZIM_FOLD_CONST_STATS").is_some()) {
            eprintln!("[FOLD-CONST] folded={folded} dead_consts={dead} insns={n}");
        }
    }

    /// Strength-reduce a variable multiplied/divided/modulo'd by a constant
    /// power-of-two into a cheaper shift / AND (issue-2025 item-2 deferred
    /// register-width work). Runs BEFORE `fuse_binop_const` so the two-
    /// register `Mul(t, x, Kreg); LoadConst(Kreg, K)` shape is still intact
    /// (fusion absorbs it afterwards); `Div`/`Mod` are never fused, so their
    /// two-register shape lives here regardless.
    ///
    /// A shift cannot be expressed as a constant — `Shl`/`Shr`/`AShr` all take
    /// a shift-amount REGISTER — and the in-place fold pass may not insert
    /// instructions, so this reuses the constant's OWN LoadConst slot: its
    /// value is rewritten from the multiplier/divisor/modulus `2^k` to the
    /// exponent `k` (or mask `2^k - 1`), and the consuming op is rewritten
    /// in its own slot. That is safe only when `c` is read by no other
    /// instruction (repurposing would corrupt a shared constant), which is
    /// proven exactly as `fuse_binop_const` proves it. Signedness is the
    /// reason every reduction here is restricted to an UNSIGNED magnitude:
    /// `Value::shift_left/right` inherits the left operand's sign, while the
    /// matching op results are `signed == left&&right`; only with an unsigned
    /// left do both agree (and a signed `x/2^k` != `x>>k` anyway).
    ///
    ///   x * 2^k  ->  x << k        (x unsigned, K.width <= x.width)
    ///   x / 2^k  ->  x >> k        (x unsigned, K.width <= x.width)
    ///   x % 2^k  ->  x & (2^k - 1) (x unsigned, K.width <= x.width)
    pub(super) fn strength_reduce_shift(insns: &mut Vec<Insn>, signal_widths: &[u32]) {
        if insns.len() < 2 {
            return;
        }
        let n = insns.len();
        let mut is_target = vec![false; n + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch11) if (b_cmp_branch11.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch11.kind, &b_cmp_branch11.l, &b_cmp_branch11.r, &b_cmp_branch11.r#tmp, &b_cmp_branch11.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        let mut rr = RegReaders::new(insns);
        let mut liveness = RegLiveness::new(insns.len());
        // Forward width/signedness of every taking register, so the magnitude
        // operand's width (must be >= the constant's so the result does not
        // narrow) and unsignedness are proven exactly before rewriting.
        let mut ws: HashMap<RegId, u32> = HashMap::default();
        let mut sg: HashMap<RegId, bool> = HashMap::default();
        // Registers provably 2-state (x/z-free); see `define_is_2state`. The
        // shift/mask rewrites below (`x << k`, `x >> k`, `x & (2^k-1)`) only
        // match the IEEE results of the original op while the magnitude holds
        // no x/z bit, so a variable not proven 2-state cannot be reduced.
        let mut two_state: HashSet<RegId> = HashSet::default();
        // Constant may be `Mul`/`Div`/`Mod`'s register RHS, sitting directly
        // after its LoadConst (stepping over `Nop`/`ClearSigned` scrubs).
        for i in 0..n {
            if is_target[i] {
                ws.clear();
                sg.clear();
                two_state.clear();
            }
            // Track this definition's width/sign (mirrors `measure_ws`).
            if let Some(d) = BytecodeCompiler::dest_reg(&insns[i]) {
                // A `Move`/`MoveResize` copies a value but the DESTINATION's
                // declared type — not the source's value-sign — governs later
                // arithmetic signedness, and that declaration is invisible
                // here (`sint_t x; x = unsigned_signal; x / 4` is a SIGNED
                // division, not `x >> 2`). So across any copy the sign is
                // versioned UNKNOWN: we cannot reduce once a copy sits between
                // a definitively-unsigned producer and the op. Width stays
                // exact (safe for the `K.width <= xw` gate) because a copy
                // never changes a value's width.
                let moves = matches!(insns[i], Insn::Move(..) | Insn::MoveResize(..));
                if let Some((w, s)) = measure_ws(&insns[i], &ws, &sg, signal_widths) {
                    ws.insert(d, w);
                    if !moves {
                        sg.insert(d, s);
                    } else {
                        // Sign is UNKNOWN (not unsigned) across a copy.
                        sg.remove(&d);
                    }
                } else {
                    ws.remove(&d);
                    sg.remove(&d);
                }
            }
            // Provable 2-state-ness for the magnitude gate below, tracked for
            // BOTH dest-defined registers and in-place ops (DropXz/Resize/
            // SetSigned/ClearSigned/RealToInt), which `dest_reg` does not
            // report (`in_place_reg` does). A copy of a 2-state value stays
            // 2-state; DropXz/RealToInt discard x/z by construction.
            if let Some(d) = BytecodeCompiler::dest_reg(&insns[i])
                .or_else(|| BytecodeCompiler::in_place_reg(&insns[i]))
            {
                match define_is_2state(&insns[i], &two_state) {
                    true => {
                        two_state.insert(d);
                    }
                    false => {
                        two_state.remove(&d);
                    }
                }
            }
            // Only a LoadConst of a clean unsigned power-of-two is eligible.
            let Insn::LoadConst(c, _) = &insns[i] else {
                continue;
            };
            let c = *c;
            let k = match &insns[i] {
                // K may be emitted signed (`32'd8`); with an unsigned magnitude
                // `x` the op result signs to unsigned either way, so K's own
                // sign flag is irrelevant to the reduction's correctness. The
                // magnitude's width/sign checks below are what keep it safe.
                Insn::LoadConst(_, kv) if !kv.has_xz() && !kv.is_real => {
                    let v = kv.to_u64();
                    if v.map_or(true, |x| x < 1 || !x.is_power_of_two()) {
                        continue;
                    }
                    v.unwrap().trailing_zeros()
                }
                _ => continue,
            };
            // Locate the consuming op right after the load (stepping scrubs).
            let mut j = i + 1;
            loop {
                if j >= n {
                    break;
                }
                match insns[j] {
                    Insn::Nop => j += 1,
                    Insn::ClearSigned(r) if r == c => j += 1,
                    _ => break,
                }
            }
            if j >= n {
                continue;
            }
            let (repl, d, x) = match insns[j] {
                Insn::Mul(d, l, r) if r == c => (2u8, d, l),
                Insn::Div(d, l, r) if r == c => (1u8, d, l),
                Insn::Mod(d, l, r) if r == c => (0u8, d, l),
                _ => {
                    continue;
                }
            };
            if d == c || x == c {
                continue;
            }
            // Control must fall through i -> j (no entry between), and `j`
            // must not be a direct target that would bypass the load.
            if (i + 1..=j).any(|q| is_target[q]) || is_target[j] {
                continue;
            }
            // Magnitude must be proven unsigned, 2-state and wide enough.
            let Some(xw) = ws.get(&x).copied() else { continue };
            if sg.get(&x) != Some(&false) {
                continue;
            }
            // §11.4.3: an x/z magnitude must yield an all-x result; `x << k` /
            // `x >> k` / `x & (2^k-1)` only match that while `x` is provably
            // 2-state, so an unproven (live signal, call, ...) operand cannot
            // be reduced.
            if !two_state.contains(&x) {
                continue;
            }
            let kw = match &insns[i] {
                Insn::LoadConst(_, kv) => kv.width,
                _ => unreachable!(),
            };
            if kw > xw {
                continue;
            }
            // The constant register must be used only by this op.
            let consumed = rr.read_outside(insns, c, &[i, j]);
            if consumed && liveness.read_before_write(insns, &[j + 1], c) {
                continue;
            }
            rr.remove(&insns[j]);
            // Rewrite the constant slot's value to the exponent / mask, and
            // the op to the shift / AND. `c`'s width is unchanged, so every
            // width-typed consumer (and the two-state lowering) sees the same
            // register width.
            let newval = if repl == 0 {
                // x % 2^k -> x & (2^k - 1)
                (1u64 << k).wrapping_sub(1)
            } else {
                k as u64
            };
            if let Insn::LoadConst(_, slot) = &mut insns[i] {
                let w = slot.width;
                **slot = Value::from_u64(newval, w);
            }
            insns[j] = match repl {
                2 => Insn::Shl(d, x, c),
                1 => Insn::Shr(d, x, c),
                _ => Insn::BitAnd(d, x, c),
            };
            rr.add(&insns[j]);
        }
    }

    pub(super) fn fuse_binop_const(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| !matches!(std::env::var("XEZIM_FUSE_CONST").as_deref(), Ok("0")))
            || insns.len() < 2
        {
            return;
        }
        // Branch targets: fusing must not change what a jump lands on.
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch12) if (b_cmp_branch12.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch12.kind, &b_cmp_branch12.l, &b_cmp_branch12.r, &b_cmp_branch12.r#tmp, &b_cmp_branch12.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        let mut rr = RegReaders::new(insns);
        let mut liveness = RegLiveness::new(insns.len());
        for i in 0..insns.len() - 1 {
            let Insn::LoadConst(c, _) = &insns[i] else {
                continue;
            };
            let c = *c;
            // Index of the next instruction that survives `compact_nops`,
            // additionally stepping over `ClearSigned` sign scrubs: a scrub of
            // the CONSTANT's register is absorbed into the boxed constant at
            // fuse time; a scrub of any other register stays in place and
            // still executes before the fused op (which lands at `j`, not `i`).
            let mut j = i + 1;
            let mut const_scrub: Option<usize> = None;
            loop {
                if j >= insns.len() {
                    break;
                }
                match insns[j] {
                    Insn::Nop => j += 1,
                    Insn::ClearSigned(r) => {
                        if r == c {
                            const_scrub = Some(j);
                        }
                        j += 1;
                    }
                    _ => break,
                }
            }
            if j >= insns.len() {
                continue;
            }
            // NOTE (measured 2026-08-25): commutative `l == c` arms were
            // tried here and are UNREACHABLE — operands compile left-first,
            // so a LEFT constant's LoadConst is separated from the op by the
            // right operand's load and never sits in this pass's window. The
            // 76 M adjacent `LoadConst -> CaseEq` census pairs are therefore
            // const-RIGHT shapes rejected by the width conditions below.
            let (d, l, kind) = match insns[j] {
                Insn::Add(d, l, r) if r == c => (d, l, BinOpConstKind::Add),
                Insn::Eq(d, l, r) if r == c => (d, l, BinOpConstKind::Eq),
                Insn::CaseEq(d, l, r) if r == c => (d, l, BinOpConstKind::CaseEq),
                Insn::BitXor(d, l, r) if r == c => (d, l, BinOpConstKind::Xor),
                // Loop address arithmetic: `(b+m) & 63`, `i * 8`, `n - 1`.
                Insn::BitAnd(d, l, r) if r == c => (d, l, BinOpConstKind::And),
                Insn::BitOr(d, l, r) if r == c => (d, l, BinOpConstKind::Or),
                Insn::Mul(d, l, r) if r == c => (d, l, BinOpConstKind::Mul),
                Insn::Sub(d, l, r) if r == c => (d, l, BinOpConstKind::Sub),
                _ => continue,
            };
            // `op(d, c, c)`: the left operand is the constant register too,
            // and the fused form no longer materialises it.
            if l == c {
                continue;
            }
            // Control must fall through i → j: nothing from i+1 through j may
            // be a branch target, or the fused form would swallow an entry
            // point.
            if (i + 1..=j).any(|x| is_target[x]) {
                continue;
            }
            let consumed = match const_scrub {
                Some(sj) => rr.read_outside(insns, c, &[i, j, sj]),
                None => rr.read_outside(insns, c, &[i, j]),
            };
            if consumed && d != c && liveness.read_before_write(insns, &[j + 1], c) {
                continue;
            }
            rr.remove(&insns[j]);
            if let Some(sj) = const_scrub {
                rr.remove(&insns[sj]);
            }
            // Take the boxed constant out of the `LoadConst` rather than
            // cloning a possibly-`Wide` `Value`.
            let Insn::LoadConst(_, mut k) = std::mem::replace(&mut insns[i], Insn::Nop) else {
                unreachable!("just matched LoadConst")
            };
            if let Some(sj) = const_scrub {
                k.is_signed = false;
                insns[sj] = Insn::Nop;
            }
            // The fused op replaces the BINOP's slot so any surviving
            // `ClearSigned` of the left operand still runs first.
            insns[j] = Insn::BinOpConst(BinOpConstData::boxed(d, l, k, kind));
            rr.add(&insns[j]);
            FUSED_BINOP_CONST[kind as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Static width inference over the emitted stream: delete every
    /// `Resize(r, w)` whose register is already provably `w` bits wide.
    ///
    /// The 27 `emit(Insn::Resize(..))` sites are unconditional — the compiler
    /// knows the target width but never asks whether the register already has
    /// it. On the C906 memcpy census 99.7% of the 243 M executed `Resize`es
    /// (10.8% of all bytecode, the second most frequent opcode) found
    /// `vr.width == w` and fell straight through: pure dispatch.
    ///
    /// The exec arms are `if vm_regs[r].width != w { .. }`, so an instruction
    /// this pass removes is one that would have done LITERALLY nothing —
    /// provided the width really does match. That makes the whole pass rest on
    /// a single invariant, and nothing else: whenever `rw[r]` holds
    /// `Some((w, _))`, at run time `vm_regs[r].width` is exactly `w`.
    ///
    /// Every rule below is justified from the `Value` method the matching exec
    /// arm calls, on EVERY path through it (X-propagation, `Wide` storage, the
    /// §5.7.1 fill widening and the `is_real` special cases each return their
    /// own freshly-built `Value`, and they do not all agree). Where a method
    /// can return a width other than the obvious one — `add` on a real operand
    /// is 64 bits, not `max`; `range_select` past `MAX_WIDTH` is clamped — the
    /// rule is dropped or guarded rather than approximated. **Unknown means
    /// keep the `Resize`**: a wrongly deleted one leaves a value at the wrong
    /// width, which in a 4-state simulator corrupts results silently.
    ///
    /// `plain` on a tracked width means additionally `!is_real && !is_fill`,
    /// which is what the arithmetic and `Select` rules need (see below).
    ///
    /// Control flow: any index a branch or jump can land on is a merge point
    /// where a register's width depends on which path arrived, so the table is
    /// cleared there. That covers backward jumps too (a loop head is a target),
    /// at the cost of giving up the first iteration's worth of knowledge inside
    /// loops. `XEZIM_RESIZE_ELIDE=0` disables the pass (A/B escape hatch).
    pub(super) fn elide_redundant_resizes(
        insns: &mut [Insn],
        signal_widths: &[u32],
        signal_real: Option<&[bool]>,
        num_regs: usize,
    ) {
        use std::sync::OnceLock;
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED
            .get_or_init(|| !matches!(std::env::var("XEZIM_RESIZE_ELIDE").as_deref(), Ok("0")))
        {
            return;
        }
        if insns.is_empty() {
            return;
        }

        /// A width is recorded only inside `1..=MAX_WIDTH`. Below that,
        /// `fill_at` rounds a zero width up to one; above it, `cap_width`
        /// clamps — in both cases the constructed `Value` would not have the
        /// width the rule claims.
        fn ok(width: u32) -> Option<u32> {
            (1..=Value::MAX_WIDTH).contains(&width).then_some(width)
        }
        fn fact(rw: &[Option<(u32, bool)>], r: RegId) -> Option<(u32, bool)> {
            rw.get(r as usize).copied().flatten()
        }
        fn store(rw: &mut [Option<(u32, bool)>], r: RegId, f: Option<(u32, bool)>) {
            if let Some(slot) = rw.get_mut(r as usize) {
                *slot = f;
            }
        }

        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch13) if (b_cmp_branch13.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch13.kind, &b_cmp_branch13.l, &b_cmp_branch13.r, &b_cmp_branch13.r#tmp, &b_cmp_branch13.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }

        let mut rw: Vec<Option<(u32, bool)>> = vec![None; num_regs];
        for i in 0..insns.len() {
            if is_target[i] {
                rw.iter_mut().for_each(|f| *f = None);
            }

            // Elide ordinary resizes whose source already has the target width.
            if let &Insn::Resize(r, width) = &insns[i] {
                let target = ok(width);
                let prev = fact(&rw, r);
                if target.is_some() && prev.map(|(pw, _)| pw) == target {
                    // The exec arm's `vr.width != w` test is already false:
                    // dead. The register keeps exactly the fact it had.
                    insns[i] = Insn::Nop;
                } else {
                    // `Value::resize` clears `is_fill` on every path, and
                    // clears `is_real` on every path but one: a real source
                    // resized to exactly 64 is returned by `self.clone()`.
                    let plain = width != 64 || prev.is_some_and(|(_, p)| p);
                    store(&mut rw, r, target.map(|t| (t, plain)));
                }
                continue;
            }

            match &insns[i] {
                // Handled above.
                Insn::Resize(..) => {}

                // Result width varies per entry; drop tracking for the dest.
                Insn::CaseLut(b_case_lut5) => { let (d, _, _, _) = (&b_case_lut5.dest, &b_case_lut5.base, &b_case_lut5.table, &b_case_lut5.default); store(&mut rw, *d, None)},
                // Class-member load: the width isn't statically known (the
                // member's Value width follows its runtime type) — bare
                // dest store, no width/plain bogus elision.
                Insn::LoadClassMember(b_load_class_member1) => { let (d, _, _) = (&b_load_class_member1.reg0, &b_load_class_member1.reg1, &b_load_class_member1.r#ref); store(&mut rw, *d, None)},
                // Class-member store defines nothing (only the heap object).
                Insn::StoreClassMember(..) => {}
                // Method call: dest width isn't statically known (callee
                // return width follows its runtime type) — bare dest store,
                // and any writeback argument registers `a..a+n` may be
                // overwritten in place by `vm_drain_arg_temps`.
                Insn::CallMethod(d) => {
                    store(&mut rw, d.dest, None);
                    for x in d.arg_start..d.arg_start + (d.n_args as RegId) {
                        store(&mut rw, x, None);
                    }
                }
                Insn::CallScopedMethod(d) => {
                    store(&mut rw, d.dest, None);
                    for x in d.arg_start..d.arg_start + (d.n_args as RegId) {
                        store(&mut rw, x, None);
                    }
                }
                Insn::CallFreeFunction(d) => {
                    store(&mut rw, d.dest, None);
                    for x in d.arg_start..d.arg_start + (d.n_args as RegId) {
                        store(&mut rw, x, None);
                    }
                }
                Insn::CallStaticScoped(d) => {
                    store(&mut rw, d.dest, None);
                    for x in d.arg_start..d.arg_start + (d.n_args as RegId) {
                        store(&mut rw, x, None);
                    }
                }
                Insn::ConstructObject(d) => {
                    store(&mut rw, d.dest, None);
                    for x in d.arg_start..d.arg_start + (d.n_args as RegId) {
                        store(&mut rw, x, None);
                    }
                }
                Insn::ShallowCopy(d, ..) => store(&mut rw, *d, None),
                Insn::LoadClassStatic(d, ..) => store(&mut rw, *d, None),
                Insn::LoadStaticLocal(d, ..) => store(&mut rw, *d, None),
                Insn::MethodStaticUnset(d) | Insn::LoadMethodStatic(d) => {
                    store(&mut rw, d.dest, None)
                }
                Insn::StoreStaticLocal(..) | Insn::StoreMethodStatic(..) => {}
                // Step 9g: static store defines no SSA value; a fresh
                // object handle has runtime-determined width (bare store).
                Insn::StoreClassStatic(..) => {}
                // Collection builtin: dest width follows the runtime member
                // (count / exists flag / popped element) — bare dest store.
                Insn::CallCollMethod(d) => {
                    store(&mut rw, d.dest, None);
                    for x in d.arg_start..d.arg_start + (d.n_args as RegId) {
                        store(&mut rw, x, None);
                    }
                }
                // Collection element read: width follows the runtime store —
                // bare dest store (like LoadClassMember).
                Insn::QueuePop(d, ..) => store(&mut rw, *d, None),
                // §20.3: a time read is 64 or 32 bits, or a real; untracked.
                Insn::TimeRead(d, _) | Insn::ScopedTime(d, ..) => store(&mut rw, *d, None),
                // §20.8.2: a real (64 bits); untracked like a time read.
                Insn::RealMath(d, ..) => store(&mut rw, *d, None),
                Insn::LoadCollElem(d) => store(&mut rw, d.dest, None),
                // Collection element store defines nothing (the storage key
                // is a flat string in `signals`).
                Insn::NbaMember(..) | Insn::StoreCollElem(..) => {}
                // A dynamic element store writes a collection element, not
                // a register.
                Insn::StoreDynElem(..) => {}
                // A frame-array load or size defines its destination with a
                // width this pass does not track; the other operations write
                // the array, not a register.
                Insn::FrameArray(op) => {
                    if let Some(d) = op.dest() {
                        store(&mut rw, d, None);
                    }
                }
                // Collection-return hand-off defines no SSA value (the
                // result leaves via the side-channel snapshot store).
                Insn::RetCollection(..) => {}
                // The collection-return store writes a collection, not a
                // register (no SSA value defined).
                Insn::AssignPendingColl(..) => {}
                // `$cast`: the 1/0 result's width is statically 32, but the
                // register route also re-defines the dest slot at a runtime
                // width (the frame arm's fit) — drop both from tracking.
                Insn::Cast(b_cast1) => {let (c, d, _) = (&b_cast1.insn, &b_cast1.dest, &b_cast1.src);
                    store(&mut rw, *d, None);
                    if let CastDest::Reg(r) = &c.dest {
                        store(&mut rw, *r, None);
                    }
                }
                // Compiled foreach: ForeachKeys defines only the arena slot
                // (no register); ForeachNext writes the 1/0 ok flag and the
                // loop var at the runtime key width — drop both.
                Insn::ForeachKeys(..) => {}
                Insn::ForeachNext(o, _, v) => {
                    store(&mut rw, *o, None);
                    store(&mut rw, *v, None);
                }
                // Two dests; widths follow operand widths — drop tracking.
                Insn::BinOpConstAdd2(a) => {
                    store(&mut rw, a.d1, None);
                    store(&mut rw, a.d2, None);
                }
                // Control only; defines nothing.
                Insn::CaseJump(..) => {}, Insn::CaseMaskJump(..) => {}
                // Fused compare+branch: the embedded scratch gets the 1-bit
                // compare result; the branch defines nothing else. (This
                // pass runs BEFORE the late fusion pass, so these arms only
                // matter for re-runs over already-fused streams.)
                Insn::CmpBranch(b_cmp_branch14) => { let (_, _, _, tmp, _) = (&b_cmp_branch14.kind, &b_cmp_branch14.l, &b_cmp_branch14.r, &b_cmp_branch14.r#tmp, &b_cmp_branch14.target); store(&mut rw, *tmp, Some((1, true)))},
                // The constant branch does not write its four-state scratch.
                Insn::CmpBranchConst(..) => {}
                // `dst = resize(src, w)`: width is known, but a same-width
                // source passes through `clone()` (fill/real preserved), so
                // never claim plain-ness — conservative fact, no bad elision.
                Insn::MoveResize(d, _, w) => {
                    store(&mut rw, *d, ok(*w).map(|t| (t, false)));
                }
                // String result: width is the text length, not static.
                Insn::Format(d, ..) => store(&mut rw, *d, None),
                Insn::StrOp(b_str_op2) => { let (d, _, _) = (&b_str_op2.dest, &b_str_op2.kind, &b_str_op2.args); store(&mut rw, *d, None)},
                Insn::BlockingAssignString(..) => {}

                // The exec arms clone the boxed `Value` verbatim.
                Insn::LoadConst(d, v) => {
                    let f = ok(v.width).map(|w| (w, !v.is_real && !v.is_fill));
                    store(&mut rw, *d, f);
                }
                // `signal_table[id].clone()`. `is_real` is a property of the
                // signal's DECLARED type, so it is plain exactly when
                // `signal_real[id]` is false. Without that table (no
                // `set_signal_real`) assume possibly-real, which only forgoes
                // elisions. `is_fill` never reaches a stored signal value:
                // `resize`/`resize_for_assign` clear it on the way in.
                Insn::LoadSignal(d, s) => {
                    let plain = signal_real
                        .and_then(|sr| sr.get(*s as usize).copied())
                        .map(|is_real| !is_real)
                        .unwrap_or(false);
                    let f = signal_widths
                        .get(*s as usize)
                        .copied()
                        .and_then(ok)
                        .map(|w| (w, plain));
                    store(&mut rw, *d, f);
                }, Insn::LoadSignalSigned(d, s) => {
                    let plain = signal_real
                        .and_then(|sr| sr.get(*s as usize).copied())
                        .map(|is_real| !is_real)
                        .unwrap_or(false);
                    let f = signal_widths
                        .get(*s as usize)
                        .copied()
                        .and_then(ok)
                        .map(|w| (w, plain));
                    store(&mut rw, *d, f);
                }
                Insn::LoadProcessLocal(d) => store(&mut rw, d.dest, None),
                Insn::AppendStruct(_, d, _) => store(&mut rw, *d, Some((64, false))),
                Insn::NewSequence(..) => {}
                Insn::InsideEq(d, ..) => store(&mut rw, *d, Some((1, false))),
                Insn::ClassParameter(d, _) => store(&mut rw, *d, None),
                Insn::FlushChannels(..) => {}
                Insn::Urandom(d) => store(&mut rw, *d, Some((32, false))),
                Insn::DynamicBits(d, _) => store(&mut rw, *d, Some((32, true))),
                Insn::BitQuery(d, _, unknown) => store(
                    &mut rw,
                    *d,
                    Some(if *unknown { (1, false) } else { (32, true) }),
                ),
                Insn::LoadProcessStatus(d, _) => store(&mut rw, *d, Some((32, true))),
                // `Value::bit_select` is 1 bit on every path, including the
                // §11.5.1 out-of-range read.
                Insn::LoadSignalBit(d, _, _) => store(&mut rw, *d, Some((1, true))), Insn::BitSelect(d, _, _) => store(&mut rw, *d, Some((1, true))), Insn::BitSelectConst(d, _, _) => store(&mut rw, *d, Some((1, true))),
                // `Value::range_select` is `|l-r|+1` on every path — except
                // `range_select_zext`'s guard against an underflowed index,
                // which returns a bounded all-X value instead; `ok` excludes
                // exactly the widths that can reach it.
                Insn::LoadSignalRangeDyn(b_load_signal_range_dyn3) => {let (d, _, _, w) = (&b_load_signal_range_dyn3.dest, &b_load_signal_range_dyn3.signal_id, &b_load_signal_range_dyn3.lo_reg, &b_load_signal_range_dyn3.width);
                    let f = ok(*w).map(|w| (w, true));
                    store(&mut rw, *d, f);
                }
                Insn::LoadSignalRange(b_load_signal_range3) => { let (d, _, l, r) = (&b_load_signal_range3.dest, &b_load_signal_range3.signal_id, &b_load_signal_range3.left, &b_load_signal_range3.right); {
                    let f = l
                        .abs_diff(*r)
                        .checked_add(1)
                        .and_then(ok)
                        .map(|w| (w, true));
                    store(&mut rw, *d, f);
                } }, Insn::RangeSelectConst(b_range_select_const6) => { let (d, _, l, r) = (&b_range_select_const6.dest, &b_range_select_const6.base, &b_range_select_const6.left, &b_range_select_const6.right); {
                    let f = l
                        .abs_diff(*r)
                        .checked_add(1)
                        .and_then(ok)
                        .map(|w| (w, true));
                    store(&mut rw, *d, f);
                } }

                // Every comparison and logical/reduction operator returns
                // `from_u64(_, 1)` or `new(1)` — 1 bit on every path.
                Insn::Eq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::Neq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::CaseEq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::CasezEq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::CasexEq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::Lt(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::Leq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::Gt(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::Geq(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::LogAnd(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::LogOr(d, ..) => store(&mut rw, *d, Some((1, true))), Insn::LogNot(d, _) => store(&mut rw, *d, Some((1, true))), Insn::ReduceAnd(d, _) => store(&mut rw, *d, Some((1, true))), Insn::ReduceOr(d, _) => store(&mut rw, *d, Some((1, true))), Insn::ReduceXor(d, _) => store(&mut rw, *d, Some((1, true))),

                // `vm_regs[d] = vm_regs[s].clone()` / `copy_from`, both of
                // which copy `width` verbatim.
                Insn::Move(d, s) => {
                    let f = fact(&rw, *s);
                    store(&mut rw, *d, f);
                }
                // `bitwise_not` keeps `self.width` for both storage variants.
                Insn::BitNot(d, s) => {
                    let f = fact(&rw, *s).map(|(w, _)| (w, true));
                    store(&mut rw, *d, f);
                }
                // `negate` on a REAL returns a 64-bit `from_f64`, not
                // `self.width`, so the source must be known non-real.
                Insn::Negate(d, s) => {
                    let f = fact(&rw, *s).filter(|(_, p)| *p);
                    store(&mut rw, *d, f);
                }
                // All three shift helpers return `self.width` on every path,
                // real and fill operands included.
                Insn::Shl(d, l, _) => {
                    let f = fact(&rw, *l).map(|(w, _)| (w, true));
                    store(&mut rw, *d, f);
                }, Insn::Shr(d, l, _) => {
                    let f = fact(&rw, *l).map(|(w, _)| (w, true));
                    store(&mut rw, *d, f);
                }, Insn::AShr(d, l, _) => {
                    let f = fact(&rw, *l).map(|(w, _)| (w, true));
                    store(&mut rw, *d, f);
                }

                // `bitwise_*` take `max(width)` on every path: the fast arm,
                // the `Wide` arm (entered only for two equal declared widths),
                // `bitwise_op_slow`, and the §5.7.1 fill widening, which
                // normalises both operands to `max(w).max(1)` before
                // recursing. A real operand is not special-cased at all.
                Insn::BitAnd(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, _)), Some((b, _))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::BitOr(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, _)), Some((b, _))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::BitXor(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, _)), Some((b, _))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::BitXnor(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, _)), Some((b, _))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }
                // The arithmetic operators DO special-case a real operand
                // (`from_f64`, always 64 bits regardless of the operands'
                // widths), so both operands must be known non-real.
                Insn::Add(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, true)), Some((b, true))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::Sub(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, true)), Some((b, true))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::Mul(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, true)), Some((b, true))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::Div(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, true)), Some((b, true))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }, Insn::Mod(d, l, r) => {
                    let f = match (fact(&rw, *l), fact(&rw, *r)) {
                        (Some((a, true)), Some((b, true))) => ok(a.max(b)).map(|w| (w, true)),
                        _ => None,
                    };
                    store(&mut rw, *d, f);
                }

                // Same rules as the unfused pair, with the constant's fact
                // read straight off the boxed `Value` instead of looked up —
                // which is strictly MORE inferable than the register form,
                // since `K` can never be unknown. The `Add` kind reuses the
                // arithmetic rule above verbatim (`max` of the operand widths,
                // both operands required non-real because `Value::add`
                // special-cases a real operand into a 64-bit `from_f64`, and
                // non-fill because §5.7.1 widening renormalises them);
                // `Eq`/`CaseEq` land in the 1-bit comparison rule, since
                // `is_equal`/`case_eq` return `from_u64(_, 1)` on every path.
                Insn::BinOpConst(b_bin_op_const7) => {let (d, s, k, kind) = (&b_bin_op_const7.dest, &b_bin_op_const7.src, &b_bin_op_const7.val, &b_bin_op_const7.kind);
                    let f = match kind {
                        BinOpConstKind::Eq | BinOpConstKind::CaseEq => Some((1, true)),
                        // `bitwise_xor` has no single-width guarantee worth
                        // proving here — leave the register width unknown.
                        BinOpConstKind::Xor
                        | BinOpConstKind::And
                        | BinOpConstKind::Or
                        | BinOpConstKind::Mul
                        | BinOpConstKind::Sub => None,
                        BinOpConstKind::Add => {
                            // Identical to the `Insn::LoadConst` arm's fact.
                            let kf = ok(k.width).map(|w| (w, !k.is_real && !k.is_fill));
                            match (fact(&rw, *s), kf) {
                                (Some((a, true)), Some((b, true))) => {
                                    ok(a.max(b)).map(|w| (w, true))
                                }
                                _ => None,
                            }
                        }
                    };
                    store(&mut rw, *d, f);
                }

                // `Select` is the one arm that writes registers it does not
                // name as its destination: it widens a §5.7.1 fill branch to
                // the other branch's width IN PLACE before choosing. Only when
                // both branches are known non-fill do they keep their widths —
                // and then all three outcomes (`merge_unknown`, or a clone of
                // either branch) are `max(tw, ew)` wide, which is a single
                // known width when the two agree. Store `dest` last: it may
                // alias a branch register.
                Insn::Select(b_select7) => {let (d, _, t, e) = (&b_select7.dest, &b_select7.cond, &b_select7.r#then, &b_select7.r#else);
                    let (ft, fe) = (fact(&rw, *t), fact(&rw, *e));
                    let f = match (ft, fe) {
                        (Some((a, true)), Some((b, true)))
                            if a == b && b_select7.kind == SelectKind::Bits => Some((a, true)),
                        _ => {
                            store(&mut rw, *t, ft.filter(|(_, p)| *p));
                            store(&mut rw, *e, fe.filter(|(_, p)| *p));
                            None
                        }
                    };
                    store(&mut rw, *d, f);
                }

                // `concat_refs` (and the exec arms' inline equivalents)
                // return the SUM of the operand widths. An overflowing sum
                // wraps in the exec arm, and one past `MAX_WIDTH` is clamped;
                // `checked_add` and `ok` between them exclude both.
                Insn::Concat(d, parts) => {
                    let mut sum = Some(0u32);
                    for p in parts.iter() {
                        sum = match (sum, fact(&rw, *p)) {
                            (Some(a), Some((b, _))) => a.checked_add(b),
                            _ => None,
                        };
                    }
                    store(&mut rw, *d, sum.and_then(ok).map(|w| (w, true)));
                }
                // `{1{x}}` hands the source `Value` through untouched (the
                // main exec arm does not even copy it when `d == s`), so it
                // inherits the source's fact exactly, `is_fill` included.
                // `{n{x}}` for n >= 2 concatenates n copies; n == 0 is a
                // zero-width value, which `ok` rejects.
                Insn::Replicate(d, s, n) => {
                    let f = if *n == 1 {
                        fact(&rw, *s)
                    } else {
                        fact(&rw, *s)
                            .and_then(|(w, _)| w.checked_mul(*n))
                            .and_then(ok)
                            .map(|w| (w, true))
                    };
                    store(&mut rw, *d, f);
                }

                // Destination width not established here: the bounds of a
                // dynamic range select are register values, and an array
                // element read that fails to resolve returns a 1-bit X
                // instead of the element.
                Insn::RangeSelect(b_range_select6) => { let (d, _, _, _) = (&b_range_select6.dest, &b_range_select6.base, &b_range_select6.left, &b_range_select6.right); store(&mut rw, *d, None) }, Insn::RangeSelectW(b_range_select_w5) => { let (d, _, _, _, _) = (&b_range_select_w5.dest, &b_range_select_w5.base, &b_range_select_w5.idx, &b_range_select_w5.width, &b_range_select_w5.up); store(&mut rw, *d, None) }, Insn::LoadArrayElem(b_load_array_elem5) => { let (d, _, _) = (&b_load_array_elem5.dest, &b_load_array_elem5.array, &b_load_array_elem5.index_reg); store(&mut rw, *d, None) }, Insn::LoadDynElem(b_load_dyn_elem5) => { let (d, _, _) = (&b_load_dyn_elem5.dest, &b_load_dyn_elem5.op, &b_load_dyn_elem5.index_reg); store(&mut rw, *d, None) },

                // Stamp/clear `is_signed`; storage and width are untouched.
                Insn::SetSigned(_) => {}, Insn::ClearSigned(_) => {}, Insn::DropXz(_) => {}
                // A real becomes a 64-bit integer (its width already); any
                // other value is untouched, so the fact still holds.
                Insn::RealToInt(_) => {}

                // Result width is the (runtime) left operand's width — not
                // statically tracked here.
                Insn::Pow(d, _, _) => store(&mut rw, *d, None),

                // No register destination.
                Insn::WaitDelayReg(..)
                | Insn::WaitEdge(..)
                | Insn::CovHit(..)
                | Insn::AssertImm(..)
                | Insn::QualViolation(..)
                | Insn::QualCheck(..)
                | Insn::BranchIfFalse(..)
                | Insn::BranchUnlessZero(..)
                | Insn::BranchIfSignalFalse(..)
                | Insn::Jump(..)
                | Insn::Nop
                | Insn::NbaAssign(..)
                | Insn::NbaAssignConst(..)
                | Insn::NbaAssignRange(..)
                | Insn::NbaAssignRangeDyn(..)
                | Insn::NbaAssignBitDyn(..)
                | Insn::NbaAssignArray(..)
                | Insn::NbaAssignArrayRange(..)
                | Insn::NbaAssignArrayRead(..)
                | Insn::BlockingAssign(..)
                | Insn::BlockingAssignDelayed(..)
                | Insn::BlockingAssignDelayedReg(..)
                | Insn::BlockingAssignDelayedSliceReg(..)
                | Insn::NbaAssignDelayedReg(..)
                | Insn::BlockingAssignRange(..)
                | Insn::BlockingAssignRangeDyn(..)
                | Insn::BlockingAssignBitDyn(..)
                | Insn::BlockingAssignArray(..)
                | Insn::BlockingAssignArrayRange(..)
                | Insn::FormatWrite(..) => {}

                // The AST interpreter runs with the whole machine in reach.
                Insn::StmtFallback(..) => rw.iter_mut().for_each(|f| *f = None),
                Insn::InitLocalColl(..)
                | Insn::CopyLocalQueue(..)
                | Insn::TriggerMember(..)
                | Insn::ConcatMemberQueues(..) => rw.iter_mut().for_each(|f| *f = None),
                Insn::LoadVifSignal(..) | Insn::EvalExprFallback(..) => rw.iter_mut().for_each(|f| *f = None),
            }
        }
    }

    /// Drop `Nop`s left behind by pair fusion above, rewriting branch targets.
    ///
    /// Every fusion in this pass replaces a two-instruction pair with one real
    /// instruction plus a `Nop` placeholder, because collapsing the vector
    /// mid-pass would invalidate the indices the loops and `is_target` use.
    /// Those placeholders were never removed afterwards, so each one cost a
    /// dispatch on EVERY execution for the life of the run. On the C906 SoC
    /// running CoreMark they are 15-20% of the instructions in a compiled
    /// continuous assignment (e.g. the second most-executed RHS shape is
    /// `LoadRng,Nop,Resize,Move,Resize,AssignRng` — one of six).
    ///
    /// A branch target is an index into this vector, so removal must remap it.
    /// A target that pointed AT a removed `Nop` moves to the next surviving
    /// instruction, which is exactly where control would have arrived anyway;
    /// `len` (one past the end, used by loop exits) maps to the new length.
    /// Is any instruction after `j` reading `r`? Conservative liveness for
    /// the census-pair peepholes below: any later read — even one past a
    /// redefinition — counts as live, which can only forgo an optimization,
    /// never miscompile one.
    fn reg_read_after(insns: &[Insn], j: usize, r: RegId) -> bool {
        insns[j + 1..].iter().any(|x| Self::insn_reads_reg(x, r))
    }

    /// Branch-target map shared by the census-pair peepholes: rewriting or
    /// deleting an instruction is only sound when control cannot enter the
    /// pattern's interior from elsewhere.
    pub(super) fn branch_target_map(insns: &[Insn]) -> Vec<bool> {
        let mut is_target = vec![false; insns.len() + 1];
        for insn in insns.iter() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for &t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for &t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                        if (t as usize) < is_target.len() {
                            is_target[t as usize] = true;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchUnlessZero(_, t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::BranchIfSignalFalse(_, t, _) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }, Insn::CmpBranch(b_cmp_branch15) if (b_cmp_branch15.target as usize) < is_target.len() => { let (_, _, _, _, t) = (&b_cmp_branch15.kind, &b_cmp_branch15.l, &b_cmp_branch15.r, &b_cmp_branch15.r#tmp, &b_cmp_branch15.target); {
                    is_target[*t as usize] = true;
                } }, Insn::Jump(t) if (*t as usize) < is_target.len() => {
                    is_target[*t as usize] = true;
                }
                Insn::CmpBranchConst(d) if (d.target as usize) < is_target.len() => {
                    is_target[d.target as usize] = true;
                }
                _ => {}
            }
        }
        is_target
    }

    /// `Move(d, s) ; <assign whose VALUE reg is d>` → assign reads `s`
    /// directly, Move deleted.
    ///
    /// `propagate_copies` above folds the PRODUCER side (`producer ; Move`
    /// retargets the producer), but the c906 opcode census showed the
    /// CONSUMER side alive at scale: `Move -> BlockingAssignRange` was 5.3%
    /// of all executed instructions (337 M dynamic pairs on cmark it1) —
    /// the Move's source is produced far earlier, so the producer-side pass
    /// never sees it. Sound when nothing can jump into the pair's interior
    /// and `d` has no later reader.
    pub(super) fn forward_move_into_assign(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| {
            !matches!(std::env::var("XEZIM_FUSE").as_deref(), Ok("0"))
                && !matches!(std::env::var("XEZIM_FUSE_MOVEFWD").as_deref(), Ok("0"))
        }) || insns.len() < 2
            || Self::has_backward_branch(insns)
        {
            return;
        }
        let is_target = Self::branch_target_map(insns);
        for i in 0..insns.len() - 1 {
            let Insn::Move(d, s) = insns[i] else {
                continue;
            };
            if d == s {
                continue;
            }
            // Next surviving instruction; only Nops may sit between, and no
            // branch may land inside (i, j].
            let mut j = i + 1;
            let mut blocked = false;
            while j < insns.len() {
                if is_target[j] {
                    blocked = true;
                    break;
                }
                if !matches!(insns[j], Insn::Nop) {
                    break;
                }
                j += 1;
            }
            if blocked || j >= insns.len() {
                continue;
            }
            let vref = match &mut insns[j] {
                Insn::BlockingAssign(_, v, _) => v, Insn::NbaAssign(_, v, _) => v, Insn::BlockingAssignDelayed(b_blocking_assign_delayed1) => { let (_, v, _) = (&b_blocking_assign_delayed1.signal_id, &b_blocking_assign_delayed1.value_reg, &b_blocking_assign_delayed1.delay); v }, Insn::BlockingAssignRange(b_blocking_assign_range2) => { let (_, _, _, v) = (&b_blocking_assign_range2.signal_id, &b_blocking_assign_range2.hi, &b_blocking_assign_range2.lo, &b_blocking_assign_range2.value_reg); v }, Insn::NbaAssignRange(b_nba_assign_range2) => { let (_, _, _, v) = (&b_nba_assign_range2.signal_id, &b_nba_assign_range2.hi, &b_nba_assign_range2.lo, &b_nba_assign_range2.value_reg); v },
                _ => continue,
            };
            if *vref != d {
                continue;
            }
            if Self::reg_read_after(insns, j, d) {
                continue;
            }
            match &mut insns[j] {
                Insn::BlockingAssign(_, v, _) => *v = s, Insn::NbaAssign(_, v, _) => *v = s, Insn::BlockingAssignDelayed(b_blocking_assign_delayed2) => { let (_, v, _) = (&b_blocking_assign_delayed2.signal_id, &mut b_blocking_assign_delayed2.value_reg, &b_blocking_assign_delayed2.delay); *v = s }, Insn::BlockingAssignRange(b_blocking_assign_range3) => { let (_, _, _, v) = (&b_blocking_assign_range3.signal_id, &b_blocking_assign_range3.hi, &b_blocking_assign_range3.lo, &mut b_blocking_assign_range3.value_reg); *v = s }, Insn::NbaAssignRange(b_nba_assign_range3) => { let (_, _, _, v) = (&b_nba_assign_range3.signal_id, &b_nba_assign_range3.hi, &b_nba_assign_range3.lo, &mut b_nba_assign_range3.value_reg); *v = s },
                _ => unreachable!(),
            }
            insns[i] = Insn::Nop;
            FUSED_MOVE_FWD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Delete `ClearSigned(r)` when `r` provably already holds an UNSIGNED
    /// value — the scrub is then a no-op and removing it cannot change
    /// anything.
    ///
    /// The c906 opcode census measured ClearSigned at 8.0% of the executed
    /// stream (506 M / run): sign scrubs are emitted defensively at §11.8.1
    /// mixed-signedness sites, but most registers already carry unsigned
    /// values. This is a single forward pass tracking a per-register
    /// "provably unsigned" set, built only from rules VERIFIED against the
    /// `Value` method each executor calls:
    ///
    /// * compares / case-compares / logical ops -> 1-bit unsigned
    /// * `bitwise_and/or/xor`, `range_select`, `bit_select`, `concat_refs`
    ///   -> `is_signed: false` unconditionally
    /// * `add/sub/mul` -> signed only when BOTH operands signed
    /// * `shift_left/right`, `bitwise_not`, replicate, `Move`/`MoveResize`
    ///   -> preserve/propagate the source flag
    /// * `Resize` extends by the value's own flag and keeps it — no change
    ///
    /// Every join point (branch target) wipes the set; any instruction not
    /// understood wipes the set; `SetSigned` un-cleans its register. All
    /// three fallbacks only FORGO deletions, never enable a wrong one.
    pub(super) fn elide_provably_unsigned_scrubs(insns: &mut [Insn], signal_signed: &[bool]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| {
            !matches!(std::env::var("XEZIM_FUSE").as_deref(), Ok("0"))
                && !matches!(std::env::var("XEZIM_FUSE_SCRUBS").as_deref(), Ok("0"))
        }) || insns.is_empty()
        {
            return;
        }
        let is_target = Self::branch_target_map(insns);
        let mut clean: std::collections::HashSet<RegId> = std::collections::HashSet::new();
        let sig_unsigned =
            |sig: u32| -> bool { signal_signed.get(sig as usize).is_some_and(|s| !*s) };
        for i in 0..insns.len() {
            if is_target[i] {
                clean.clear();
            }
            // set_to(d, c): record the DEST's new cleanliness. Computed before
            // mutation so a dest that is also a source reads its OLD state.
            let mut set_to: Option<(RegId, bool)> = None;
            let mut elide = false;
            match &insns[i] {
                Insn::Nop => {}
                // -- 1-bit unsigned results --
                Insn::Eq(d, _, _) => set_to = Some((*d, true)), Insn::Neq(d, _, _) => set_to = Some((*d, true)), Insn::CaseEq(d, _, _) => set_to = Some((*d, true)), Insn::CasezEq(d, _, _) => set_to = Some((*d, true)), Insn::CasexEq(d, _, _) => set_to = Some((*d, true)), Insn::Lt(d, _, _) => set_to = Some((*d, true)), Insn::Leq(d, _, _) => set_to = Some((*d, true)), Insn::Gt(d, _, _) => set_to = Some((*d, true)), Insn::Geq(d, _, _) => set_to = Some((*d, true)), Insn::LogAnd(d, _, _) => set_to = Some((*d, true)), Insn::LogOr(d, _, _) => set_to = Some((*d, true)), Insn::LogNot(d, _) => set_to = Some((*d, true)),
                // -- unconditionally unsigned constructors --
                Insn::LoadSignalBit(d, _, _) => set_to = Some((*d, true)), Insn::LoadSignalRange(b_load_signal_range4) => { let (d, _, _, _) = (&b_load_signal_range4.dest, &b_load_signal_range4.signal_id, &b_load_signal_range4.left, &b_load_signal_range4.right); set_to = Some((*d, true)) }, Insn::Concat(d, _) => set_to = Some((*d, true)),
                // -- signed only when BOTH operands are --
                Insn::Add(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }, Insn::Sub(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }, Insn::Mul(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }, Insn::BitAnd(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }, Insn::BitOr(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }, Insn::BitXor(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }, Insn::BitXnor(d, l, r) => {
                    set_to = Some((*d, clean.contains(l) || clean.contains(r)))
                }
                // -- flag preserved / propagated from the source --
                Insn::BitNot(d, sr) => set_to = Some((*d, clean.contains(sr))), Insn::Shl(d, sr, _) => set_to = Some((*d, clean.contains(sr))), Insn::Shr(d, sr, _) => set_to = Some((*d, clean.contains(sr))), Insn::Replicate(d, sr, _) => set_to = Some((*d, clean.contains(sr))), Insn::Move(d, sr) => set_to = Some((*d, clean.contains(sr))), Insn::MoveResize(d, sr, _) => set_to = Some((*d, clean.contains(sr))),
                Insn::Resize(_, _) => {}
                Insn::LoadConst(d, v) => set_to = Some((*d, !v.is_signed && !v.is_real)),
                Insn::LoadSignal(d, sig) => set_to = Some((*d, sig_unsigned(*sig))),
                Insn::LoadSignalSigned(d, _) => set_to = Some((*d, false)),
                Insn::BinOpConst(b_bin_op_const8) => {let (d, sr, k, kind) = (&b_bin_op_const8.dest, &b_bin_op_const8.src, &b_bin_op_const8.val, &b_bin_op_const8.kind);
                    let c = match kind {
                        BinOpConstKind::Eq
                        | BinOpConstKind::CaseEq => true,
                        BinOpConstKind::Add
                        | BinOpConstKind::Mul
                        | BinOpConstKind::Sub
                        | BinOpConstKind::Xor
                        | BinOpConstKind::And
                        | BinOpConstKind::Or => clean.contains(sr) || !k.is_signed,
                    };
                    set_to = Some((*d, c));
                }
                Insn::ClearSigned(r) => {
                    if clean.contains(r) {
                        elide = true;
                    } else {
                        set_to = Some((*r, true));
                    }
                }
                Insn::SetSigned(r) => set_to = Some((*r, false)),
                // X/Z to 0 keeps the flag; a real rounds to an unsigned
                // integer, anything else is untouched.
                Insn::DropXz(_) => {}, Insn::RealToInt(_) => {}
                // -- no register writes: state flows through --
                Insn::BlockingAssignDelayedReg(..)
                | Insn::BlockingAssignDelayedSliceReg(..)
                | Insn::NbaAssignDelayedReg(..) => {}
                Insn::Jump(_) => {}, Insn::BranchIfFalse(_, _) => {}, Insn::BranchUnlessZero(_, _) => {}, Insn::BranchIfSignalFalse(_, _, _) => {}, Insn::CmpBranch(b_cmp_branch16) => { let (_, _, _, _, _) = (&b_cmp_branch16.kind, &b_cmp_branch16.l, &b_cmp_branch16.r, &b_cmp_branch16.r#tmp, &b_cmp_branch16.target); {} }, Insn::CmpBranchConst(b_cmp_branch_const) => { let (_, _, _, _, _) = (&b_cmp_branch_const.kind, &b_cmp_branch_const.src, &b_cmp_branch_const.val, &b_cmp_branch_const.tmp, &b_cmp_branch_const.target); {} }, Insn::BlockingAssign(_, _, _) => {}, Insn::BlockingAssignDelayed(b_blocking_assign_delayed3) => { let (_, _, _) = (&b_blocking_assign_delayed3.signal_id, &b_blocking_assign_delayed3.value_reg, &b_blocking_assign_delayed3.delay); {} }, Insn::NbaAssign(_, _, _) => {}, Insn::BlockingAssignRange(b_blocking_assign_range4) => { let (_, _, _, _) = (&b_blocking_assign_range4.signal_id, &b_blocking_assign_range4.hi, &b_blocking_assign_range4.lo, &b_blocking_assign_range4.value_reg); {} }, Insn::NbaAssignRange(b_nba_assign_range4) => { let (_, _, _, _) = (&b_nba_assign_range4.signal_id, &b_nba_assign_range4.hi, &b_nba_assign_range4.lo, &b_nba_assign_range4.value_reg); {} }, Insn::BlockingAssignBitDyn(_, _, _) => {}, Insn::NbaAssignBitDyn(_, _, _) => {}, Insn::BlockingAssignArray(b_blocking_assign_array1) => { let (_, _, _, _) = (&b_blocking_assign_array1.array, &b_blocking_assign_array1.index_reg, &b_blocking_assign_array1.value_reg, &b_blocking_assign_array1.width); {} }, Insn::NbaAssignArray(b_nba_assign_array1) => { let (_, _, _, _) = (&b_nba_assign_array1.array, &b_nba_assign_array1.index_reg, &b_nba_assign_array1.value_reg, &b_nba_assign_array1.width); {} }, Insn::BlockingAssignArrayRange(b_blocking_assign_array_range1) => { let (_, _, _, _, _) = (&b_blocking_assign_array_range1.array, &b_blocking_assign_array_range1.index_reg, &b_blocking_assign_array_range1.hi_reg, &b_blocking_assign_array_range1.lo_reg, &b_blocking_assign_array_range1.value_reg); {} }, Insn::NbaAssignArrayRange(b_nba_assign_array_range1) => { let (_, _, _, _, _) = (&b_nba_assign_array_range1.array, &b_nba_assign_array_range1.index_reg, &b_nba_assign_array_range1.hi_reg, &b_nba_assign_array_range1.lo_reg, &b_nba_assign_array_range1.value_reg); {} }, Insn::NbaAssignArrayRead(b_nba_assign_array_read) => { let (_, _, _, _) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width); {} }
                // -- anything else: unknown effects, forget everything --
                _ => clean.clear(),
            }
            if elide {
                insns[i] = Insn::Nop;
                ELIDED_SCRUBS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                continue;
            }
            if let Some((d, c)) = set_to {
                if c {
                    clean.insert(d);
                } else {
                    clean.remove(&d);
                }
            }
        }
    }

    /// Merge two adjacent constant adds into one `BinOpConstAdd2` dispatch.
    /// Pure dispatch amortization — both adds still execute, in order, so
    /// chained (`s2 == d1`) and independent pairs are equally sound; the only
    /// constraint is that control cannot enter between them. OPT-IN
    /// (`XEZIM_FUSE_ADDC2=1`): the new variant must stay off until every
    /// backend either handles it (interpreter, two-state lowering) or bails
    /// per-block (JIT/AOT return None on unsupported insns) — forming it by
    /// default would silently change which blocks those backends accept.
    pub(super) fn fuse_addc2(insns: &mut [Insn]) {
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| matches!(std::env::var("XEZIM_FUSE_ADDC2").as_deref(), Ok("1")))
            || insns.len() < 2
        {
            return;
        }
        let is_target = Self::branch_target_map(insns);
        let mut i = 0;
        while i + 1 < insns.len() {
            let Insn::BinOpConst(bx) = &insns[i] else {
                i += 1;
                continue;
            };
            if bx.kind != BinOpConstKind::Add { i += 1; continue; }
            let mut j = i + 1;
            let mut blocked = false;
            while j < insns.len() {
                if is_target[j] {
                    blocked = true;
                    break;
                }
                if !matches!(insns[j], Insn::Nop) {
                    break;
                }
                j += 1;
            }
            if blocked || j >= insns.len() {
                i += 1;
                continue;
            }
            let Insn::BinOpConst(bxj) = &insns[j] else {
                i = j;
                continue;
            };
            if bxj.kind != BinOpConstKind::Add { i = j; continue; }
            let Insn::BinOpConst(bx1) = std::mem::replace(&mut insns[i], Insn::Nop)
            else {
                unreachable!()
            };
            let (d1, s1, k1, _) = (bx1.dest, bx1.src, bx1.val, bx1.kind);
            let Insn::BinOpConst(bx2) = std::mem::replace(&mut insns[j], Insn::Nop)
            else {
                unreachable!()
            };
            let (d2, s2, k2, _) = (bx2.dest, bx2.src, bx2.val, bx2.kind);
            insns[i] = Insn::BinOpConstAdd2(Box::new(AddC2 {
                d1,
                s1,
                k1: *k1,
                d2,
                s2,
                k2: *k2,
            }));
            FUSED_ADDC2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            i = j + 1;
        }
    }

    pub(super) fn compact_nops(insns: &mut Vec<Insn>) {
        if !insns.iter().any(|i| matches!(i, Insn::Nop)) {
            return;
        }
        // old index -> new index; `map[len]` is the new one-past-the-end.
        let mut map = vec![0u32; insns.len() + 1];
        let mut new_idx = 0u32;
        for (old, insn) in insns.iter().enumerate() {
            map[old] = new_idx;
            if !matches!(insn, Insn::Nop) {
                new_idx += 1;
            }
        }
        map[insns.len()] = new_idx;
        insns.retain(|i| !matches!(i, Insn::Nop));
        for insn in insns.iter_mut() {
            match insn {
                Insn::CaseJump(_, cj) => {
                    for t in cj.table.iter_mut().chain(std::iter::once(&mut cj.default)) {
                        if let Some(&m) = map.get(*t as usize) {
                            *t = m;
                        }
                    }
                }
                Insn::CaseMaskJump(_, mj) => {
                    for t in mj.table.iter_mut().chain(std::iter::once(&mut mj.xz_path)) {
                        if let Some(&m) = map.get(*t as usize) {
                            *t = m;
                        }
                    }
                }
                Insn::BranchIfFalse(_, t) => {
                    if let Some(&m) = map.get(*t as usize) {
                        *t = m;
                    }
                }, Insn::BranchUnlessZero(_, t) => {
                    if let Some(&m) = map.get(*t as usize) {
                        *t = m;
                    }
                }, Insn::BranchIfSignalFalse(_, t, _) => {
                    if let Some(&m) = map.get(*t as usize) {
                        *t = m;
                    }
                }, Insn::CmpBranch(b_cmp_branch17) => { let (_, _, _, _, t) = (&b_cmp_branch17.kind, &b_cmp_branch17.l, &b_cmp_branch17.r, &b_cmp_branch17.r#tmp, &mut b_cmp_branch17.target); {
                    if let Some(&m) = map.get(*t as usize) {
                        *t = m;
                    }
                } }, Insn::Jump(t) => {
                    if let Some(&m) = map.get(*t as usize) {
                        *t = m;
                    }
                }
                Insn::CmpBranchConst(d) => {
                    if let Some(&m) = map.get(d.target as usize) {
                        d.target = m;
                    }
                }
                _ => {}
            }
        }
    }
}
