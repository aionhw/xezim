//! Simulator bytecode runtime.

use super::compiled_methods::VmArgTemps;
use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// What `ts_fallback_enter` replaced: the resolve hint, the timescale scope,
/// the running process and the activation scope.
pub(super) type TsFallbackScope = (Option<String>, Option<String>, Option<usize>, Option<String>);

/// A full-width mask `Value` with 1-bits in `low..=high` (inclusive), used to
/// mark the affected bits of a partial (bit/range) NBA so the NBA-region
/// commit writes only them (#1872 P1 item 5).
pub(super) fn nba_range_mask(sig_w: u32, low: i64, high: i64) -> Value {
    let mut m = Value::zero(sig_w);
    mark_nba_range(&mut m, low, high);
    m
}

/// Mark only the intersection with the destination (§11.5.1). The
/// end-exclusive bound keeps a wholly negative select away from bit 0.
#[inline]
fn mark_nba_range(mask: &mut Value, low: i64, high: i64) {
    let end = (high.saturating_add(1)).clamp(0, i64::from(mask.width)) as usize;
    let mut pos = low.max(0) as usize;
    while pos < end {
        let n = (end - pos).min(64);
        mask.splice_bits64(pos, u64::MAX, 0, n);
        pos += n;
    }
}

/// Union a partial write into the pending mask. A previous whole-vector
/// write already determines every bit and keeps its absent mask.
pub(super) fn nba_mask_union_range(entry: &mut NbaFast, sig_w: u32, low: i64, high: i64) {
    if let Some(m) = &mut entry.mask {
        if m.width != sig_w {
            *m = m.resize(sig_w);
        }
        mark_nba_range(m, low, high);
    }
}

/// Union a single `idx` into `entry.mask` (see `nba_mask_union_range`).
pub(super) fn nba_mask_union_bit(entry: &mut NbaFast, sig_w: u32, idx: usize) {
    if let Some(m) = &mut entry.mask {
        if m.width != sig_w {
            *m = m.resize(sig_w);
        }
        m.set_bit_code(idx, 1);
    }
}

    /// Shared four-state pure-register + PC dispatch arms, byte-identical in both
    /// isolated evaluators. A width/signedness/§11.5.x fix here lands in both
    /// `exec_insns_isolated` and `exec_comb_block_isolated` at once.
    ///
    /// Rust forbids a macro in match-pattern position from expanding to
    /// `pat => body` arms, so this macro owns the `match` itself and splices the
    /// caller's mode-specific arms via the trailing `{ $($mode_arms)* }` fragment.
    macro_rules! vm_dispatch_isolated {
        ($insn:expr, $r:ident, $p:ident, { $($mode_arms:tt)* }) => {
            match $insn {
Insn::WaitDelayReg(..) | Insn::WaitEdge(..) => {
    debug_assert!(false, "wait insn in isolated comb exec");
    break;
}
Insn::LoadClassMember(..) | Insn::StoreClassMember(..) => {
    debug_assert!(false, "class-member insn in isolated comb exec");
    break;
}
Insn::NbaMember(..) | Insn::LoadCollElem(..) | Insn::StoreCollElem(..) => {
    debug_assert!(false, "collection-elem insn in isolated comb exec");
    break;
}
Insn::InitLocalColl(..) => {
    debug_assert!(false, "InitLocalColl in isolated comb exec");
    break;
}
Insn::Cast(..) => {
    debug_assert!(false, "cast insn in isolated comb exec");
    break;
}
Insn::ForeachKeys(..) | Insn::ForeachNext(..) => {
    debug_assert!(false, "foreach insn in isolated comb exec");
    break;
}
Insn::RetCollection(..)
| Insn::CopyLocalQueue(..)
| Insn::TriggerMember(..)
| Insn::ConcatMemberQueues(..)
| Insn::ScopedTime(..)
| Insn::AssignPendingColl(..) => {
    debug_assert!(false, "ret-collection insn in isolated comb exec");
    break;
}
Insn::LoadConst(dest, val) => {
    // Reuse vm_regs[dest]'s buffer via copy_from — no alloc for a
    // wide constant into a same-capacity register.
    $r[*dest as usize].copy_from(&**val);
}
Insn::Resize(reg, width) => {
    let r = *reg as usize;
    if $r[r].width != *width {
        let resized = $r[r].resize_for_assign(*width);
        $r[r] = resized;
    }
}
Insn::Add(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].add(&$r[*r as usize]);
}
Insn::Sub(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].sub(&$r[*r as usize]);
}
Insn::Mul(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].mul(&$r[*r as usize]);
}
Insn::Div(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].div(&$r[*r as usize]);
}
Insn::Mod(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].modulo(&$r[*r as usize]);
}
Insn::BitAnd(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].bitwise_and(&$r[*r as usize]);
}
Insn::BitOr(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].bitwise_or(&$r[*r as usize]);
}
Insn::BitXor(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].bitwise_xor(&$r[*r as usize]);
}
Insn::BitXnor(d, l, r) => {
    $r[*d as usize] = $r[*l as usize]
        .bitwise_xor(&$r[*r as usize])
        .bitwise_not();
}
Insn::LogAnd(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].logic_and(&$r[*r as usize]);
}
Insn::LogOr(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].logic_or(&$r[*r as usize]);
}
Insn::Eq(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].is_equal(&$r[*r as usize]);
}
Insn::Neq(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].is_not_equal(&$r[*r as usize]);
}
Insn::CaseEq(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].case_eq(&$r[*r as usize]);
}
Insn::CaseLut(b_case_lut) => {
    let (d, src, lut) = (&b_case_lut.dest, &b_case_lut.base, b_case_lut);
    let s = &$r[*src as usize];
    let hit = if s.has_xz() {
        None
    } else {
        s.to_u64().and_then(|i| lut.table.get(i as usize))
    };
    let src = hit.unwrap_or(&lut.default);
    $r[*d as usize].copy_from(src);
}
Insn::BinOpConstAdd2(a) => {
    $r[a.d1 as usize] = $r[a.s1 as usize].add(&a.k1);
    $r[a.d2 as usize] = $r[a.s2 as usize].add(&a.k2);
}
Insn::BinOpConst(b_bin_op_const) => {
    let (d, s, k, kind) = (&b_bin_op_const.dest, &b_bin_op_const.src, &b_bin_op_const.val, &b_bin_op_const.kind);
    use super::bytecode::BinOpConstKind as K;
    let (d, s) = (*d as usize, *s as usize);
    match kind {
        K::Add => $r[d] = $r[s].add(&**k),
        K::Eq => $r[d] = $r[s].is_equal(&**k),
        K::CaseEq => $r[d] = $r[s].case_eq(&**k),
        K::Xor => $r[d] = $r[s].bitwise_xor(&**k),
        K::And => $r[d] = $r[s].bitwise_and(&**k),
        K::Or => $r[d] = $r[s].bitwise_or(&**k),
        K::Mul => $r[d] = $r[s].mul(&**k),
        K::Sub => $r[d] = $r[s].sub(&**k),
    }
}
Insn::CasezEq(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].casez_eq(&$r[*r as usize]);
}
Insn::CasexEq(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].casex_eq(&$r[*r as usize]);
}
Insn::Lt(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].less_than(&$r[*r as usize]);
}
Insn::Leq(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].less_equal(&$r[*r as usize]);
}
Insn::Gt(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].greater_than(&$r[*r as usize]);
}
Insn::Geq(d, l, r) => {
    $r[*d as usize] =
        $r[*l as usize].greater_equal(&$r[*r as usize]);
}
Insn::Shl(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].shift_left(&$r[*r as usize]);
}
Insn::Shr(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].shift_right(&$r[*r as usize]);
}
Insn::AShr(d, l, r) => {
    $r[*d as usize] =
        $r[*l as usize].arith_shift_right(&$r[*r as usize]);
}
Insn::BitNot(d, s) => {
    $r[*d as usize] = $r[*s as usize].bitwise_not();
}
Insn::LogNot(d, s) => {
    $r[*d as usize] = $r[*s as usize].logic_not();
}
Insn::Negate(d, s) => {
    $r[*d as usize] = Self::negate_value(&$r[*s as usize]);
}
Insn::ReduceAnd(d, s) => {
    $r[*d as usize] = $r[*s as usize].reduce_and();
}
Insn::ReduceOr(d, s) => {
    $r[*d as usize] = $r[*s as usize].reduce_or();
}
Insn::ReduceXor(d, s) => {
    $r[*d as usize] = $r[*s as usize].reduce_xor();
}
Insn::BitSelect(d, base, idx) => {
    // §11.5.1: an x/z or negative index reads x.
    $r[*d as usize] = match $r[*idx as usize].to_index() {
        Some(i) if i >= 0 => $r[*base as usize].bit_select(i as usize),
        _ => Value::new(1),
    };
}
Insn::BitSelectConst(d, base, idx) => {
    $r[*d as usize] = $r[*base as usize].bit_select(*idx as usize);
}
Insn::RangeSelectW(b_range_select_w) => {
    let (d, base, idx, w, up) = (&b_range_select_w.dest, &b_range_select_w.base, &b_range_select_w.idx, &b_range_select_w.width, &b_range_select_w.up);
    // §11.5.1: an x/z index reads a whole-x select of the
    // declared width; otherwise the bounds are formed here.
    let dv = match $r[*idx as usize].to_index() {
        None => Value::new(*w),
        Some(i) => {
            let i = i as i32 as i64;
            let (lo, hi) = if *up {
                (i, i + *w as i64 - 1)
            } else {
                (i - *w as i64 + 1, i)
            };
            oob_range_select(&$r[*base as usize], hi, lo)
        }
    };
    $r[*d as usize] = dv;
}
Insn::RangeSelect(b_range_select) => {
    let (d, base, l, r) = (&b_range_select.dest, &b_range_select.base, &b_range_select.left, &b_range_select.right);
    // §11.5.1: bounds are 32-bit index arithmetic; a `[l -: W]`
    // whose low bound went negative wraps to a large u32. Recover
    // the signed value and, only when the low bound is <0, take
    // the x-filling signed path (the fast path handles the common
    // in-range + high-overrun cases).
    // §11.5.1: an x/z bound selects nothing: whole-x at the
    // select's width, recovered from the masked bound values
    // (an indexed form's bounds differ by the constant width
    // even when the base is unknown).
    let (av, bv) = (&$r[*l as usize], &$r[*r as usize]);
    let (Some(a), Some(b)) = (av.to_index(), bv.to_index()) else {
        let a = av.to_u64().unwrap_or(0) as u32 as i32 as i64;
        let b = bv.to_u64().unwrap_or(0) as u32 as i32 as i64;
        $r[*d as usize] = Value::new(((a - b).unsigned_abs() + 1) as u32);
        $p += 1;
        continue;
    };
    let (a, b) = (a as i32 as i64, b as i32 as i64);
    let (lo, hi) = (a.min(b), a.max(b));
    $r[*d as usize] = oob_range_select(&$r[*base as usize], hi, lo);
}
Insn::RangeSelectConst(b_range_select_const) => {
    let (d, base, l, r) = (&b_range_select_const.dest, &b_range_select_const.base, &b_range_select_const.left, &b_range_select_const.right);
    $r[*d as usize] = oob_range_select(
        &$r[*base as usize],
        (*l).max(*r) as i64,
        (*l).min(*r) as i64,
    );
}
Insn::Concat(d, part_regs) => {
    // `concat(&clones)` is literally `concat_refs(slice.iter())`
    // (see `Value::concat`), so the `Vec<Value>` — and the heap
    // allocation every `Wide` clone in it performs — was pure
    // overhead. Borrow the registers directly.
    let result =
        Value::concat_refs(part_regs.iter().map(|r| &$r[*r as usize]));
    $r[*d as usize] = result;
}
Insn::Replicate(d, s, n) => {
    let val = $r[*s as usize].clone();
    if *n == 0 {
        $r[*d as usize] = Value::zero(0);
    } else if *n == 1 {
        // §11.8.1: "Concatenation results are unsigned, regardless
        // of the operands." `{1{x}}` is still a concatenation, so it
        // must not hand the operand's sign flag through.
        let mut result = val;
        result.is_signed = false;
        $r[*d as usize] = result;
    } else {
        let result = Value::concat_refs(std::iter::repeat_n(&val, *n as usize));
        $r[*d as usize] = result;
    }
}
Insn::BranchIfFalse(reg, target) => {
    if !$r[*reg as usize].is_true() {
        $p = *target as usize;
        continue;
    }
}
Insn::BranchUnlessZero(reg, target) => {
    // Fused LogNot+BranchIfFalse: jump unless DEFINITE zero —
    // exact composition of logic_not with !is_true (X branches).
    if $r[*reg as usize].is_nonzero() != Some(false) {
        $p = *target as usize;
        continue;
    }
}
Insn::Select(b_select) => {
    let (dest, cond, then_r, else_r) = (&b_select.dest, &b_select.cond, &b_select.r#then, &b_select.r#else);
    // §11.4.11 + §5.7.1: a fill branch ('z/'1/...) takes the
    // width of the other branch (tristate lowering builds
    // `cond ? then : 'z`; a 1-bit z leaking through would
    // zero-extend at the assign instead of z-filling).
    {
        let (tw, tf) = (
            $r[*then_r as usize].width,
            $r[*then_r as usize].is_fill,
        );
        let (ew, ef) = (
            $r[*else_r as usize].width,
            $r[*else_r as usize].is_fill,
        );
        if tf && !ef {
            $r[*then_r as usize] = $r[*then_r as usize].resize(ew);
        } else if ef && !tf {
            $r[*else_r as usize] = $r[*else_r as usize].resize(tw);
        }
    }
    let v = match $r[*cond as usize].is_nonzero() {
        Some(true) => $r[*then_r as usize].clone(),
        Some(false) => $r[*else_r as usize].clone(),
        None => b_select.kind.merge_unknown(&$r[*then_r as usize], &$r[*else_r as usize]),
    };
    $r[*dest as usize] = v;
}
Insn::Jump(target) => {
    $p = *target as usize;
    continue;
}
Insn::CaseJump(src, cj) => {
    // Compile gate guarantees the selector is unsigned and
    // <=64 bits, so raw numeric dispatch matches the ===
    // chain it replaces; any x/z bit matches no constant
    // pattern -> default (table holes also hold default).
    let s = &$r[*src as usize];
    let t = if s.has_xz() {
        cj.default
    } else {
        match s.to_u64() {
            Some(i) => cj.table.get(i as usize).copied().unwrap_or(cj.default),
            None => cj.default,
        }
    };
    $p = t as usize;
    continue;
}
Insn::CaseMaskJump(src, mj) => {
    // Dispatch on the always-defined window; any x/z there
    // (or non-inline storage) walks the full chain instead.
    let s = &$r[*src as usize];
    let t = match s.inline_bits() {
        Some((v, xz)) if !s.is_fill => {
            let m = if s.width >= 64 {
                u64::MAX
            } else {
                (1u64 << s.width) - 1
            };
            let wmask = (1u64 << mj.width) - 1;
            let has_xz = if mj.check_all_xz {
                (xz & m) != 0
            } else {
                (((xz & m) >> mj.lo) & wmask) != 0
            };
            if !has_xz {
                mj.table[(((v & m) >> mj.lo) & wmask) as usize]
            } else {
                mj.xz_path
            }
        }
        _ => mj.xz_path,
    };
    $p = t as usize;
    continue;
}
Insn::Format(dst, f) => {
    $r[*dst as usize] = Self::exec_format(f, $r);
}
Insn::StrOp(b_str_op) => {
    let (dst, kind, args) = (&b_str_op.dest, &b_str_op.kind, &b_str_op.args);
    $r[*dst as usize] = Self::exec_str_op(*kind, args, $r);
}
Insn::Move(d, s) => {
    $r[*d as usize] = $r[*s as usize].clone();
}
Insn::MoveResize(d, s, w) => {
    // Exact composition of Move+Resize, including the Resize
    // arm's runtime same-width skip (which preserves a fill
    // value's `is_fill` verbatim).
    let sv = &$r[*s as usize];
    $r[*d as usize] = if sv.width != *w {
        sv.resize_for_assign(*w)
    } else {
        sv.clone()
    };
}
Insn::CmpBranchConst(b_cmp_branch_const) => {
    let (kind, src, k, _tmp, target) = (&b_cmp_branch_const.kind, &b_cmp_branch_const.src, &b_cmp_branch_const.val, &b_cmp_branch_const.tmp, &b_cmp_branch_const.target);
    use super::bytecode::BinOpConstKind as K;
    let a = &$r[*src as usize];
    let res = match kind {
        K::Eq => a.is_equal(k),
        K::CaseEq => a.case_eq(k),
        _ => unreachable!("constant branch requires an equality comparison"),
    };
    if !res.is_true() {
        $p = *target as usize;
        continue;
    }
}
Insn::CmpBranch(b_cmp_branch) => {
    let (kind, l, r, _tmp, target) = (&b_cmp_branch.kind, &b_cmp_branch.l, &b_cmp_branch.r, &b_cmp_branch.tmp, &b_cmp_branch.target);
    use super::bytecode::CmpKind as CK;
    let a = &$r[*l as usize];
    let b = &$r[*r as usize];
    let res = match kind {
        CK::Eq => a.is_equal(b),
        CK::Neq => a.is_not_equal(b),
        CK::CaseEq => a.case_eq(b),
        CK::Lt => a.less_than(b),
        CK::Leq => a.less_equal(b),
        CK::Gt => a.greater_than(b),
        CK::Geq => a.greater_equal(b),
    };
    if !res.is_true() {
        $p = *target as usize;
        continue;
    }
}
Insn::SetSigned(reg) => {
    $r[*reg as usize].is_signed = true;
}
Insn::ClearSigned(reg) => {
    $r[*reg as usize].is_signed = false;
}
Insn::DropXz(reg) => drop_xz(&mut $r[*reg as usize]),
Insn::Pow(d, l, r) => {
    $r[*d as usize] = $r[*l as usize].power(&$r[*r as usize]);
}
                $($mode_arms)*
            }
        };
    }

impl Simulator {
    /// Materialize auxiliary interpreter caller frames on demand when a light
    /// direct VM frame (`is_light_vm`) falls through to an AST method call.
    #[cold]
    #[inline(never)]
    pub(super) fn enter_light_ast_fallback(&mut self) -> Option<std::rc::Rc<String>> {
        let lc = self.vm_light_class.take()?;
        self.push_queue_frame();
        self.class_context_stack.push(Some((*lc).clone()));
        let locals = self.take_pooled_frame();
        self.push_local_frame(locals);
        self.method_local_base.push(self.local_stack.len() - 1);
        self.local_iface_aliases.push(None);
        Some(lc)
    }

    #[cold]
    #[inline(never)]
    pub(super) fn exit_light_ast_fallback(&mut self, saved: Option<std::rc::Rc<String>>) {
        if let Some(lc) = saved {
            self.method_local_base.pop();
            self.pop_local_frame();
            self.local_iface_aliases.pop();
            self.class_context_stack.pop();
            self.pop_and_restore_queue_frame();
            self.vm_light_class = Some(lc);
        }
    }

    /// Resolve the storage key a `ClassMemberRef` addressed at a possibly
    /// shadowed member of its lexical class reads/writes. No-op (returns
    /// `mref.field`) unless the field is shadowed and carries a lexical
    /// declaring class; then it applies the interpreter's
    /// `shadowed_prop_key_in` rule against the object's runtime leaf class
    /// (§8.14), so a compiled `base` method reads the copy `base` declares
    /// even when the receiver is a subclass that re-declares the name.
    fn member_resolved_key(&self, mref: &super::bytecode::ClassMemberRef, handle: usize) -> String {
        let field = mref.field.as_ref();
        if self.shadowed_prop_names.is_empty() || !self.shadowed_prop_names.contains(field) {
            return field.to_string();
        }
        if let Some(lex) = mref.lexical_class.as_deref() {
            return self
                .shadowed_prop_key_in(lex, handle, field)
                .unwrap_or_else(|| field.to_string());
        }
        field.to_string()
    }

    pub(in crate::compiler::simulator) fn negate_value(v: &Value) -> Value {
        let mut r = if v.is_real {
            // §6.12, §11.4.3: real unary minus flips the sign, including for zero.
            v.negate()
        } else {
            Value::zero(v.width).sub(v).resize(v.width)
        };
        r.is_signed = v.is_signed;
        r
    }

    /// Execute bytecode instructions in isolation (no &mut self).
    /// Returns NBA entries produced. Used for parallel edge block execution.
    pub(super) fn exec_insns_isolated(
        insns: &[super::bytecode::Insn],
        signal_table: &[Value],
        _signal_signed: &[bool],
        signal_name_to_id: &NameMap,
        array_first_id: &HashMap<Arc<str>, (usize, i64, i64)>,
        // Read-only view of the packed arena. With None a packed cell
        // reads x.
        packed: Option<&PackedMem>,
        vm_regs: &mut Vec<Value>,
        block_index: u32,
        // CompiledBlock::nba_dup_targets — false for the overwhelming majority
        // of blocks, which lets the whole-value NBA arms skip the linear
        // last-write-wins scan entirely.
        nba_dup: bool,
    ) -> Vec<NbaFast> {
        use super::bytecode::Insn;
        let mut nba_out: Vec<NbaFast> = Vec::new();
        let mut pc: usize = 0;
        let len = insns.len();
        while pc < len {
            vm_dispatch_isolated!(&insns[pc], vm_regs, pc, {
                // Process-FSM wait insns never appear in comb/edge blocks;
                // an isolated evaluator cannot suspend — stop the block.
                Insn::CallMethod(..)
                | Insn::CallScopedMethod(..)
                | Insn::CallStaticScoped(..)
                | Insn::CallFreeFunction(..)
                | Insn::LoadClassStatic(..)
                | Insn::StoreClassStatic(..)
                | Insn::ConstructObject(..)
                | Insn::ShallowCopy(..) => {
                    debug_assert!(false, "class-member insn in isolated comb exec");
                    break;
                }
                Insn::CallCollMethod(..) => {
                    debug_assert!(false, "class-member insn in isolated comb exec");
                    break;
                }
                Insn::LoadSignal(dest, sig_id) => {
                    let d = *dest as usize;
                    let s = *sig_id as usize;
                    // Reuse vm_regs[d]'s buffer when it already matches the
                    // signal's storage; otherwise falls back to the clone.
                    vm_regs[d].copy_from(&signal_table[s]);
                }
                Insn::LoadSignalSigned(dest, sig_id) => {
                    let d = *dest as usize;
                    let s = *sig_id as usize;
                    vm_regs[d].copy_from(&signal_table[s]);
                    vm_regs[d].is_signed = true;
                }
                Insn::LoadProcessLocal(b_load_process_local) => {
                    let (dest, _) = (&b_load_process_local.dest, &b_load_process_local.name);
                    vm_regs[*dest as usize] = Value::new(1);
                }
                Insn::LoadProcessStatus(dest, _) => {
                    vm_regs[*dest as usize] = Value::new(1);
                }
                Insn::LoadStaticLocal(..)
                | Insn::StoreStaticLocal(..)
                | Insn::MethodStaticUnset(..)
                | Insn::LoadMethodStatic(..)
                | Insn::StoreMethodStatic(..) => {
                    debug_assert!(false, "static-local insn in isolated exec");
                    break;
                }
                // Fused `LoadConst` + binop. Character-for-character the
                // `Add`/`Eq`/`CaseEq` arms above with `&vm_regs[r]` replaced by
                // the embedded constant, which the elided `LoadConst` would
                // have cloned into `vm_regs[r]` verbatim — so the 4-state,
                // signedness and §5.7.1 `is_fill` rules cannot drift.
                // Fused load+select (finish() peephole).
                Insn::LoadSignalRangeDyn(b_load_signal_range_dyn) => {
    let (d, sig_id, lo_reg, w) = (&b_load_signal_range_dyn.dest, &b_load_signal_range_dyn.signal_id, &b_load_signal_range_dyn.lo_reg, &b_load_signal_range_dyn.width);
                    // §11.5.1: an x/z offset selects nothing — whole-x at the
                    // slice's width. Otherwise read the slice in place; the
                    // signal is never copied.
                    let lo_v = &vm_regs[*lo_reg as usize];
                    vm_regs[*d as usize] = match lo_v.to_index() {
                        Some(lo) => {
                            let lo = lo as i32 as i64;
                            oob_range_select(
                                &signal_table[*sig_id as usize],
                                lo + *w as i64 - 1,
                                lo,
                            )
                        }
                        None => Value::new(*w),
                    };
                }
                Insn::LoadSignalRange(b_load_signal_range) => {
    let (d, sig_id, l, r) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right);
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: a select past the signal's MSB is partially
                    // out of range (see `oob_range_select`).
                    vm_regs[*d as usize] = oob_range_select(
                        &signal_table[*sig_id],
                        (*l).max(*r) as i64,
                        (*l).min(*r) as i64,
                    );
                }
                Insn::LoadSignalBit(d, sig_id, idx) => {
                    let sig_id = &(*sig_id as usize);
                    vm_regs[*d as usize] = signal_table[*sig_id].bit_select(*idx as usize);
                }
                Insn::NbaAssignConst(b_nba_assign_const) => {
    let (sig_id, k, _width) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width);
                    let sig_id = &(*sig_id as usize);
                    // Const pre-resized at fuse time: compare, clone only on change.
                    // §10.4.2 last-write-wins: an entry already queued for this
                    // signal supersedes signal_table, so compare against it
                    // rather than eliding against a stale current value.
                    if let Some(i) = if nba_dup {
                        nba_out.iter().rposition(|n| n.signal_id == *sig_id)
                    } else {
                        None
                    } {
                        nba_out[i].value = (**k).clone();
                        nba_out[i].mask = None;
                    } else if signal_table[*sig_id] != **k {
                        nba_out.push(NbaFast {
                            signal_id: *sig_id,
                            value: (**k).clone(),
                            block_index,
                         mask: None,
});
                    }
                }
                Insn::BranchIfSignalFalse(sig_id, target, bit) => {
                    let sig_id = &(*sig_id as usize);
                    // `bit == u32::MAX` tests the whole signal; otherwise the
                    // fused form also folds in a constant bit-select. Written
                    // as `bit_select(..).is_true()` rather than open-coded bit
                    // arithmetic so the 4-state X/Z rule stays exactly the one
                    // the unfused `LoadSignalBit ; BranchIfFalse` applied.
                    let cond_true = if *bit == u32::MAX {
                        signal_table[*sig_id].is_true()
                    } else {
                        signal_table[*sig_id].bit_select(*bit as usize).is_true()
                    };
                    if !cond_true {
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::NbaAssign(sig_id, val_reg, width) => {
                    let sig_id = &(*sig_id as usize);
                    // Unchanged-value elision BEFORE the resize: an equal-width,
                    // non-fill, non-real register resizes to an exact copy of
                    // itself, so comparing the register against the signal table
                    // decides the elision without cloning the value first (flop
                    // outputs reload the same value most cycles — the clone was
                    // made only to be dropped).
                    {
                        let reg = &vm_regs[*val_reg as usize];
                        if !nba_dup
                            && *width != 0
                            && reg.width == *width
                            && !reg.is_fill
                            && !reg.is_real
                            && signal_table[*sig_id] == *reg
                        {
                            pc += 1;
                            continue;
                        }
                    }
                    let val = vm_regs[*val_reg as usize].resize_for_assign(*width);
                    // Eval-time elision: skip the queue push when the
                    // value already matches signal_table.  apply_nba_entry
                    // would do the same check at apply time and drop the
                    // entry; doing it here saves the push + queue traversal
                    // + ~70% of apply_nba's per-entry work on c910 (flop Q
                    // outputs reload the same value most cycles).
                    // §10.4.2 last-write-wins: see the NbaAssignConst arm.
                    if let Some(i) = if nba_dup {
                        nba_out.iter().rposition(|n| n.signal_id == *sig_id)
                    } else {
                        None
                    } {
                        nba_out[i].value = val;
                        nba_out[i].mask = None;
                    } else if signal_table[*sig_id] != val {
                        nba_out.push(NbaFast {
                            signal_id: *sig_id,
                            value: val,
                            block_index,
                         mask: None,
});
                    }
                }
                Insn::NbaAssignRange(b_nba_assign_range) => {
    let (sig_id, hi, lo, val_reg) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg);
                    let sig_id = &(*sig_id as usize);
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if oob_write_discard(high as i64, low as i64, signal_table[*sig_id].width) {
                        pc += 1;
                        continue;
                    }
                    let w = high - low + 1;
                    let val = vm_regs[*val_reg as usize].resize_for_assign(w);
                    let existing = nba_out.iter().rposition(|n| n.signal_id == *sig_id);
                    if let Some(i) = existing {
                        // In-flight queue entry — merge into it.  Don't try
                        // to elide here: the original write was a real
                        // change (else it would have been elided already);
                        // this update may or may not return to no-op state
                        // but apply_nba's slot check will catch it.
                        // Patch the accumulated value IN PLACE with a single
                        // slice op (#1872 P2 item 5). The previous code cloned
                        // the whole wide value once per partial write; for a
                        // wide signal that made the merge O(width) in the bit
                        // count and the dominant allocator cost in the
                        // isolated-bytecode partial-NBA hot path.
                        let sig_w = signal_table[*sig_id].width;
                        nba_out[i]
                            .value
                            .copy_bits_from(low as usize, &val, 0, (high - low + 1) as usize);
                        // A previous whole-vector entry already determines
                        // every bit, so a later partial to the same block
                        // just patches those bits (mask stays None).  A
                        // previous PARTIAL entry unions this range into its
                        // mask so the commit writes both sets of bits.
                        if let Some(existing_mask) = &mut nba_out[i].mask {
                            if existing_mask.width != sig_w {
                                *existing_mask = existing_mask.resize(sig_w);
                            }
                            for bit_pos in low..=high {
                                existing_mask.set_bit_code(bit_pos as usize, 1);
                            }
                        }
                    } else {
                        // No queue entry: build the merged value from
                        // signal_table and elide if the range bits already
                        // match (the partial-range counterpart of the
                        // simple NbaAssign eval-time elision).
                        // Compare FIRST (no clone): flop reloads usually match, and
                        // the unconditional clone of a wide signal (1 byte/bit Vec)
                        // was a top allocator cost on c910. Clone + merge only from
                        // the first differing bit.
                        let mut first_diff = None;
                        {
                            let src = &signal_table[*sig_id];
                            for bit_pos in low..=high {
                                if src.get_bit(bit_pos as usize)
                                    != val.get_bit((bit_pos - low) as usize)
                                {
                                    first_diff = Some(bit_pos);
                                    break;
                                }
                            }
                        }
                        if let Some(start) = first_diff {
                            let mut new_val = signal_table[*sig_id].clone();
                            // Partial writes must be masked so the commit
                            // touches ONLY the affected bits (#1872 P1 item 5).
                            let mut nba_mask = Value::zero(signal_table[*sig_id].width);
                            for bit_pos in start..=high {
                                new_val.set_bit(
                                    bit_pos as usize,
                                    val.get_bit((bit_pos - low) as usize),
                                );
                                nba_mask.set_bit_code(bit_pos as usize, 1);
                            }
                            nba_out.push(NbaFast {
                                signal_id: *sig_id,
                                value: new_val,
                                mask: Some(nba_mask),
                                block_index,
                            });
                        }
                    }
                }
                Insn::NbaAssignBitDyn(sig_id, idx_reg, val_reg) => {
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z index modifies no bits.
                    if let Some(idx) = dyn_bit_index(&vm_regs[*idx_reg as usize]) {
                        let bit = vm_regs[*val_reg as usize].get_bit(0);
                        let existing = nba_out.iter().rposition(|n| n.signal_id == *sig_id);
                        if let Some(i) = existing {
                            // In-place single-bit patch (#1872 P2 item 5): no
                            // whole-wide clone on merge.
                            nba_out[i].value.set_bit(idx, bit);
                            if let Some(existing_mask) = &mut nba_out[i].mask {
                                if existing_mask.width != signal_table[*sig_id].width {
                                    *existing_mask =
                                        existing_mask.resize(signal_table[*sig_id].width);
                                }
                                existing_mask.set_bit_code(idx, 1);
                            }
                        } else {
                            let cur = &signal_table[*sig_id];
                            if cur.get_bit(idx) != bit {
                                let mut new_val = cur.clone();
                                new_val.set_bit(idx, bit);
                                let mut nba_mask = Value::zero(cur.width);
                                nba_mask.set_bit_code(idx, 1);
                                nba_out.push(NbaFast {
                                    signal_id: *sig_id,
                                    value: new_val,
                                    mask: Some(nba_mask),
                                    block_index,
                                });
                            }
                        }
                    }
                }
                Insn::LoadArrayElem(b_load_array_elem) => {
    let (dest, array_name, idx_reg) = (&b_load_array_elem.dest, &b_load_array_elem.array, &b_load_array_elem.index_reg);
                    // Direct compute via array_first_id — no format!() / no
                    // HashMap miss on cell access. Parallel-path equivalent
                    // of the sequential array_elem_ids cache.
                    // §7.4.6 / §11.5.1: an UNKNOWN index reads x, NOT element 0.
                    // `to_u64()` returns None for an x/z value, and the old
                    // `unwrap_or(0)` silently read arr[0] — an AES S-box
                    // indexed by an uninitialized input returned real table
                    // data, so downstream logic resolved to a definite WRONG
                    // value instead of propagating x. A sentinel below `lo`
                    // makes the element resolve MISS, taking the existing
                    // out-of-range arm that already yields x.
                    let idx = {
                        let ir = &vm_regs[*idx_reg as usize];
                        // x/z index: force a resolve MISS so the existing
                        // out-of-range arm yields x. `to_u64()` masks x bits to
                        // ZERO and never returns None, so it cannot be used to
                        // detect this -- the old code silently read arr[0].
                        if ir.has_xz() {
                            i64::MIN
                        } else {
                            ir.to_u64().unwrap_or(0) as i64
                        }
                    };
                    let id = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        array_first_id,
                        signal_name_to_id,
                    );
                    if let Some(eid) = id.filter(|&e| !is_packed_id(e)) {
                        vm_regs[*dest as usize].copy_from(&signal_table[eid]);
                    } else if let Some(eid) = id {
                        vm_regs[*dest as usize] = match packed {
                            Some(p) => p.read(eid),
                            None => Value::new(1),
                        };
                    } else {
                        let w = match (bytecode_array_first_id(array_name, array_first_id), packed)
                        {
                            (Some(f), Some(p)) if is_packed_id(f) => p.width(f),
                            _ => {
                                bytecode_array_elem_width(array_name, array_first_id, signal_table)
                            }
                        };
                        vm_regs[*dest as usize] = if array_name.elem_two_state() {
                            Value::zero(w)
                        } else {
                            Value::new(w)
                        };
                    }
                }
                Insn::NbaAssignArray(b_nba_assign_array) => {
    let (array_name, idx_reg, val_reg, width) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width);
                    // §11.5.1: an x/z index selects no element: the write
                    // is discarded (an out-of-range index is dropped by the
                    // element resolver below).
                    let Some(idx) = vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    let id = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        array_first_id,
                        signal_name_to_id,
                    );
                    if let Some(eid) = id {
                        // §10.7: a signed value whose sign bit is x or z extends by it.
                        let val = vm_regs[*val_reg as usize].resize_for_assign(*width);
                        // §10.4.2 last-write-wins: see the NbaAssign arm.
                        if let Some(i) = if nba_dup {
                            nba_out.iter().rposition(|n| n.signal_id == eid)
                        } else {
                            None
                        } {
                            nba_out[i].value = val;
                            nba_out[i].mask = None;
                        } else if is_packed_id(eid) || signal_table[eid] != val {
                            nba_out.push(NbaFast {
                                signal_id: eid,
                                value: val,
                                block_index,
                             mask: None,
});
                        }
                    }
                }
                // Fused LoadSignal + LoadArrayElem + NbaAssign. Composition of
                // the three arms above, with the two intermediate register
                // round-trips removed: the index comes straight from
                // signal_table (what `LoadSignal` would have copied into a
                // register) and the element value feeds `resize_for_assign`
                // directly. The unresolved-element fallback reproduces
                // `LoadArrayElem`'s 1-bit X exactly.
                Insn::NbaAssignArrayRead(b_nba_assign_array_read) => {
    let (sig_id, array_name, idx_sig, width) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width);
                    // §7.4.5 / §11.5.1: an x/z or OOB index reads 0 for 2-state
                    // elements and all-x for 4-state elements.
                    let miss_val = || {
                        if array_name.elem_two_state() {
                            Value::zero((*width).max(1))
                        } else {
                            Value::new((*width).max(1))
                        }
                    };
                    let val = match signal_table[*idx_sig as usize].to_index() {
                        None => miss_val(),
                        Some(idx) => match resolve_bytecode_array_elem(
                            array_name,
                            idx,
                            array_first_id,
                            signal_name_to_id,
                        ) {
                            Some(eid) if is_packed_id(eid) => match packed {
                                Some(p) => p.read(eid).resize_for_assign(*width),
                                None => miss_val(),
                            },
                            Some(eid) => signal_table[eid].resize_for_assign(*width),
                            None => miss_val(),
                        },
                    };
                    let sig_id = &(*sig_id as usize);
                    // §10.4.2 last-write-wins: see the NbaAssign arm.
                    if let Some(i) = if nba_dup {
                        nba_out.iter().rposition(|n| n.signal_id == *sig_id)
                    } else {
                        None
                    } {
                        nba_out[i].value = val;
                        nba_out[i].mask = None;
                    } else if signal_table[*sig_id] != val {
                        nba_out.push(NbaFast {
                            signal_id: *sig_id,
                            value: val,
                            block_index,
                         mask: None,
});
                    }
                }
                Insn::RealToInt(reg) => real_to_int_reg(&mut vm_regs[*reg as usize]),
                // These should never appear in parallel-eligible blocks
                Insn::StmtFallback(..)
                | Insn::AppendStruct(..)
                | Insn::NewSequence(..)
                | Insn::ClassParameter(..)
                | Insn::FlushChannels(..)
                | Insn::Urandom(..)
                | Insn::DynamicBits(..)
                | Insn::InsideEq(..)
                | Insn::BitQuery(..)
                | Insn::LoadVifSignal(..)
                | Insn::EvalExprFallback(..)
                | Insn::TimeRead(..)
                | Insn::RealMath(..)
                | Insn::NbaAssignDelayedReg(..)
                | Insn::FormatWrite(..)
                | Insn::LoadDynElem(..)
                | Insn::QueuePop(..)
                | Insn::StoreDynElem(..)
                | Insn::BlockingAssign(..)
                | Insn::BlockingAssignDelayed(..)
                | Insn::BlockingAssignDelayedReg(..)
                | Insn::BlockingAssignDelayedSliceReg(..)
                | Insn::BlockingAssignString(..)
                | Insn::BlockingAssignRange(..)
                | Insn::BlockingAssignRangeDyn(..)
                | Insn::BlockingAssignBitDyn(..)
                | Insn::NbaAssignRangeDyn(..)
                | Insn::BlockingAssignArray(..)
                | Insn::NbaAssignArrayRange(..)
                | Insn::BlockingAssignArrayRange(..)
                | Insn::AssertImm(..)
                | Insn::QualViolation(..)
                | Insn::QualCheck(..) => {
                    unreachable!(
                        "parallel block should not contain fallback/blocking/NbaRangeDyn instructions"
                    );
                }
                // Parallel eligibility keeps instrumented blocks sequential;
                // an isolated run has no counters to add to.
                Insn::Nop | Insn::CovHit(_) => {}
            });
            pc += 1;
        }
        nba_out
    }

    /// Comb-settle counterpart of `exec_insns_isolated`. Evaluates a
    /// compiled comb block (`CompiledContAssign` / `CompiledAlwaysBlock`)
    /// against a mutable signal `view`:
    ///   - `BlockingAssign*` writes land IMMEDIATELY in `view` and append
    ///     the dirtied signal id to `dirtied` (for worklist propagation),
    ///     matching the immediate-write semantics of comb settle.
    ///   - `NbaAssign*` writes are DEFERRED into the returned queue, just
    ///     like the sequential settle queues comb-block NBAs for end-of-
    ///     tick application.
    /// Expression arms are identical to `exec_insns_isolated` but read
    /// from `view`.
    ///
    /// Returns `(deferred_nbas, unsupported)`. `unsupported=true` means the
    /// block contains an insn this evaluator can't handle — the caller must
    /// run that entry on the main thread (the `ast_ca=6` / exotic cases).
    pub(super) fn exec_comb_block_isolated(
        insns: &[super::bytecode::Insn],
        view: &mut [Value],
        signal_widths: &[u32],
        signal_signed: &[bool],
        signal_two_state: &[bool],
        shortreal_signals: &HashSet<usize>,
        signal_name_to_id: &NameMap,
        array_first_id: &HashMap<Arc<str>, (usize, i64, i64)>,
        vm_regs: &mut Vec<Value>,
        dirtied: &mut Vec<u32>,
        block_index: u32,
        // See `exec_insns_isolated`: CompiledBlock::nba_dup_targets.
        nba_dup: bool,
    ) -> (Vec<NbaFast>, bool) {
        use super::bytecode::Insn;
        let mut nba_out: Vec<NbaFast> = Vec::new();
        let mut unsupported = false;
        // Immediate blocking write with change detection.
        macro_rules! comb_write_full {
            ($sig_id:expr_2021, $val:expr_2021) => {{
                let sid = $sig_id;
                if view[sid] != $val {
                    view[sid] = $val;
                    dirtied.push(sid as u32);
                }
            }};
        }
        let mut pc: usize = 0;
        let len = insns.len();
        while pc < len {
            vm_dispatch_isolated!(&insns[pc], vm_regs, pc, {
                // Process-FSM wait insns never appear in comb/edge blocks;
                // an isolated evaluator cannot suspend — stop the block.
                Insn::CallMethod(..)
                | Insn::CallScopedMethod(..)
                | Insn::CallStaticScoped(..)
                | Insn::CallFreeFunction(..)
                | Insn::LoadClassStatic(..)
                | Insn::StoreClassStatic(..)
                | Insn::ConstructObject(..)
                | Insn::ShallowCopy(..) => {
                    debug_assert!(false, "CallMethod insn in isolated comb exec");
                    break;
                }
                Insn::CallCollMethod(..) => {
                    debug_assert!(false, "CallCollMethod insn in isolated comb exec");
                    break;
                }
                Insn::LoadSignal(dest, sig_id) => {
                    let d = *dest as usize;
                    let s = *sig_id as usize;
                    vm_regs[d].copy_from(&view[s]);
                }
                Insn::LoadSignalSigned(dest, sig_id) => {
                    let d = *dest as usize;
                    let s = *sig_id as usize;
                    vm_regs[d].copy_from(&view[s]);
                    vm_regs[d].is_signed = true;
                }
                Insn::LoadProcessLocal(b_load_process_local1) => {
                    let (dest, _) = (&b_load_process_local1.dest, &b_load_process_local1.name);
                    vm_regs[*dest as usize] = Value::new(1);
                    unsupported = true;
                }
                Insn::LoadProcessStatus(dest, _) => {
                    vm_regs[*dest as usize] = Value::new(1);
                    unsupported = true;
                }
                Insn::LoadStaticLocal(..)
                | Insn::StoreStaticLocal(..)
                | Insn::MethodStaticUnset(..)
                | Insn::LoadMethodStatic(..)
                | Insn::StoreMethodStatic(..) => {
                    unsupported = true;
                    break;
                }
                // Fused `LoadConst` + binop. Character-for-character the
                // `Add`/`Eq`/`CaseEq` arms above with `&vm_regs[r]` replaced by
                // the embedded constant, which the elided `LoadConst` would
                // have cloned into `vm_regs[r]` verbatim — so the 4-state,
                // signedness and §5.7.1 `is_fill` rules cannot drift.
                // Fused load+select (finish() peephole).
                Insn::LoadSignalRangeDyn(b_load_signal_range_dyn1) => {
    let (d, sig_id, lo_reg, w) = (&b_load_signal_range_dyn1.dest, &b_load_signal_range_dyn1.signal_id, &b_load_signal_range_dyn1.lo_reg, &b_load_signal_range_dyn1.width);
                    // §11.5.1: an x/z offset selects nothing — whole-x at the
                    // slice's width. Otherwise read the slice in place; the
                    // signal is never copied.
                    let lo_v = &vm_regs[*lo_reg as usize];
                    vm_regs[*d as usize] = match lo_v.to_index() {
                        Some(lo) => {
                            let lo = lo as i32 as i64;
                            oob_range_select(&view[*sig_id as usize], lo + *w as i64 - 1, lo)
                        }
                        None => Value::new(*w),
                    };
                }
                Insn::LoadSignalRange(b_load_signal_range1) => {
    let (d, sig_id, l, r) = (&b_load_signal_range1.dest, &b_load_signal_range1.signal_id, &b_load_signal_range1.left, &b_load_signal_range1.right);
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: a select past the MSB is partially out of range.
                    vm_regs[*d as usize] =
                        oob_range_select(&view[*sig_id], (*l).max(*r) as i64, (*l).min(*r) as i64);
                }
                Insn::LoadSignalBit(d, sig_id, idx) => {
                    let sig_id = &(*sig_id as usize);
                    vm_regs[*d as usize] = view[*sig_id].bit_select(*idx as usize);
                }
                Insn::NbaAssignConst(b_nba_assign_const1) => {
    let (sig_id, k, _width) = (&b_nba_assign_const1.signal_id, &b_nba_assign_const1.val, &b_nba_assign_const1.width);
                    let sig_id = &(*sig_id as usize);
                    // Const pre-resized at fuse time: compare, clone only on change.
                    // §10.4.2 last-write-wins: an entry already queued for this
                    // signal supersedes the snapshot view.
                    if let Some(i) = if nba_dup {
                        nba_out.iter().rposition(|n| n.signal_id == *sig_id)
                    } else {
                        None
                    } {
                        nba_out[i].value = (**k).clone();
                        nba_out[i].mask = None;
                    } else if view[*sig_id] != **k {
                        nba_out.push(NbaFast {
                            signal_id: *sig_id,
                            value: (**k).clone(),
                            block_index,
                         mask: None,
});
                    }
                }
                Insn::BranchIfSignalFalse(sig_id, target, bit) => {
                    let sig_id = &(*sig_id as usize);
                    let cond_true = if *bit == u32::MAX {
                        view[*sig_id].is_true()
                    } else {
                        view[*sig_id].bit_select(*bit as usize).is_true()
                    };
                    if !cond_true {
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::RealToInt(reg) => real_to_int_reg(&mut vm_regs[*reg as usize]),
                Insn::LoadArrayElem(b_load_array_elem1) => {
    let (dest, array_name, idx_reg) = (&b_load_array_elem1.dest, &b_load_array_elem1.array, &b_load_array_elem1.index_reg);
                    // §7.4.6 / §11.5.1: an UNKNOWN index reads x, NOT element 0.
                    // `to_u64()` returns None for an x/z value, and the old
                    // `unwrap_or(0)` silently read arr[0] — an AES S-box
                    // indexed by an uninitialized input returned real table
                    // data, so downstream logic resolved to a definite WRONG
                    // value instead of propagating x. A sentinel below `lo`
                    // makes the element resolve MISS, taking the existing
                    // out-of-range arm that already yields x.
                    let idx = {
                        let ir = &vm_regs[*idx_reg as usize];
                        // x/z index: force a resolve MISS so the existing
                        // out-of-range arm yields x. `to_u64()` masks x bits to
                        // ZERO and never returns None, so it cannot be used to
                        // detect this -- the old code silently read arr[0].
                        if ir.has_xz() {
                            i64::MIN
                        } else {
                            ir.to_u64().unwrap_or(0) as i64
                        }
                    };
                    let id = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        array_first_id,
                        signal_name_to_id,
                    );
                    // A packed-arena memory has no slot in `view` (not even
                    // for the element width of an out-of-range read): hand
                    // the entry back to the main thread.
                    if bytecode_array_first_id(array_name, array_first_id).is_some_and(is_packed_id)
                    {
                        unsupported = true;
                        break;
                    }
                    if let Some(eid) = id {
                        vm_regs[*dest as usize].copy_from(&view[eid]);
                    } else {
                        let w = bytecode_array_elem_width(array_name, array_first_id, view);
                        vm_regs[*dest as usize] = if array_name.elem_two_state() {
                            Value::zero(w)
                        } else {
                            Value::new(w)
                        };
                    }
                }
                // ── Immediate (blocking) writes — comb semantics ──
                Insn::BlockingAssign(sig_id, val_reg, width) => {
                    let sig_id = &(*sig_id as usize);
                    // Mirror the canonical `exec_insns` BlockingAssign exactly
                    // so the isolated evaluator is bit-identical (incl X) to
                    // the monolithic settle. The fast path MASKS v/x to the
                    // assign width (clearing any stray high X bits that
                    // resize_for_assign can leave — the source of the PLIC
                    // `*_eq_vec_exp` wider-X mismatch) and stamps is_signed
                    // (the source of the 522 is_signed repr_diffs).
                    let id = *sig_id;
                    let w = *width;
                    if !shortreal_signals.is_empty()
                        && view[id].is_real
                        && shortreal_signals.contains(&id)
                    {
                        let mut val = Value::from_f64(vm_regs[*val_reg as usize].to_f64() as f32 as f64);
                        val.is_signed = signal_signed[id];
                        comb_write_full!(id, val);
                        pc += 1;
                        continue;
                    }
                    let mut handled = false;
                    if w > 0 && w <= 64 && signal_widths[id] == w {
                        let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                        let (sv, sx) = vm_regs[*val_reg as usize].raw_bits_fast();
                        let (sv, sx) = (sv & mask, sx & mask);
                        let (dv, dx) = view[id].raw_bits_fast();
                        if sv == (dv & mask) && sx == (dx & mask) {
                            handled = true;
                        } else if view[id].set_inline_bits(sv, sx) {
                            view[id].is_signed = signal_signed[id];
                            dirtied.push(id as u32);
                            handled = true;
                        }
                    }
                    if !handled {
                        let mut val = vm_regs[*val_reg as usize].resize(w);
                        val.is_signed = signal_signed[id];
                        comb_write_full!(id, val);
                    }
                }
                Insn::BlockingAssignString(sig_id, val_reg) => {
                    // §6.16: store as-is — the table width is a placeholder
                    // and a resize would drop the front of the text.
                    let id = *sig_id as usize;
                    let val = vm_regs[*val_reg as usize].clone();
                    comb_write_full!(id, val);
                }
                Insn::BlockingAssignRange(b_blocking_assign_range) => {
    let (sig_id, hi, lo, val_reg) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg);
                    let sig_id = &(*sig_id as usize);
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    let w = high - low + 1;
                    let val = vm_regs[*val_reg as usize].resize(w);
                    // Compare FIRST (no clone): flop reloads usually match, and
                    // the unconditional clone of a wide signal (1 byte/bit Vec)
                    // was a top allocator cost on c910. Clone + merge only from
                    // the first differing bit.
                    let mut first_diff = None;
                    {
                        let src = &view[*sig_id];
                        for bit_pos in low..=high {
                            if src.get_bit(bit_pos as usize)
                                != val.get_bit((bit_pos - low) as usize)
                            {
                                first_diff = Some(bit_pos);
                                break;
                            }
                        }
                    }
                    if let Some(start) = first_diff {
                        let mut new_val = view[*sig_id].clone();
                        for bit_pos in start..=high {
                            new_val
                                .set_bit(bit_pos as usize, val.get_bit((bit_pos - low) as usize));
                        }
                        view[*sig_id] = new_val;
                        dirtied.push(*sig_id as u32);
                    }
                }
                Insn::BlockingAssignBitDyn(sig_id, idx_reg, val_reg) => {
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z index modifies no bits.
                    if let Some(idx) = dyn_bit_index(&vm_regs[*idx_reg as usize]) {
                        let bit = Self::coerce_bit_two_state(
                            vm_regs[*val_reg as usize].get_bit(0),
                            signal_two_state.get(*sig_id).copied().unwrap_or(false),
                        );
                        if view[*sig_id].get_bit(idx) != bit {
                            let mut new_val = view[*sig_id].clone();
                            new_val.set_bit(idx, bit);
                            view[*sig_id] = new_val;
                            dirtied.push(*sig_id as u32);
                        }
                    }
                }
                Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => {
    let (sig_id, hi_reg, lo_reg, val_reg) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg);
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z bound discards the write.
                    let (Some(hi), Some(lo)) = (
                        vm_regs[*hi_reg as usize].to_index(),
                        vm_regs[*lo_reg as usize].to_index(),
                    ) else {
                        pc += 1;
                        continue;
                    };
                    // §11.5.1: a range that starts below bit 0 and ends in
                    // the vector writes only its bits from 0 up. The
                    // conversion below wraps the negative bound into a range
                    // of 2**32 bits, so the block runs on the main thread,
                    // whose `exec_insns` arm clips it.
                    if hi.min(lo) < 0 && hi.max(lo) >= 0 {
                        unsupported = true;
                        break;
                    }
                    let (hi, lo) = (hi as u32, lo as u32);
                    let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
                    let w = high - low + 1;
                    let mut val = vm_regs[*val_reg as usize].resize(w);
                    let id = *sig_id;
                    if signal_two_state.get(id).copied().unwrap_or(false) && val.has_xz() {
                        val = val.to_two_state();
                    }
                    let sig_w = signal_widths[id];
                    let high_eff = high.min(sig_w.saturating_sub(1));
                    if oob_write_discard(high as i64, low as i64, sig_w) {
                        pc += 1;
                        continue;
                    }
                    if low == 0 && high_eff + 1 >= sig_w {
                        let mut v = val.resize_for_assign(sig_w);
                        v.is_signed = signal_signed[id];
                        if view[id] != v {
                            view[id] = v;
                            dirtied.push(id as u32);
                        }
                    } else {
                        let mut new_val = view[id].clone();
                        let mut changed = false;
                        for bit_pos in low..=high_eff {
                            let src_bit = val.get_bit((bit_pos - low) as usize);
                            if new_val.get_bit(bit_pos as usize) != src_bit {
                                new_val.set_bit(bit_pos as usize, src_bit);
                                changed = true;
                            }
                        }
                        if changed {
                            new_val.is_signed = signal_signed[id];
                            view[id] = new_val;
                            dirtied.push(id as u32);
                        }
                    }
                }
                Insn::BlockingAssignArray(b_blocking_assign_array) => {
    let (array_name, idx_reg, val_reg, width) = (&b_blocking_assign_array.array, &b_blocking_assign_array.index_reg, &b_blocking_assign_array.value_reg, &b_blocking_assign_array.width);
                    // §11.5.1: an x/z index selects no element: the write
                    // is discarded (an out-of-range index is dropped by the
                    // element resolver below).
                    let Some(idx) = vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    let id = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        array_first_id,
                        signal_name_to_id,
                    );
                    if let Some(eid) = id {
                        if is_packed_id(eid) {
                            unsupported = true;
                            break;
                        }
                        let rhs = &vm_regs[*val_reg as usize];
                        let val = if !shortreal_signals.is_empty() && shortreal_signals.contains(&eid)
                        {
                            Value::from_f64(rhs.to_f64() as f32 as f64)
                        } else {
                            rhs.resize(*width)
                        };
                        comb_write_full!(eid, val);
                    }
                }
                // ── Deferred (non-blocking) writes — queued like settle ──
                Insn::NbaAssign(sig_id, val_reg, width) => {
                    let sig_id = &(*sig_id as usize);
                    let val = vm_regs[*val_reg as usize].resize_for_assign(*width);
                    // §10.4.2 last-write-wins: see the NbaAssignConst arm.
                    if let Some(i) = if nba_dup {
                        nba_out.iter().rposition(|n| n.signal_id == *sig_id)
                    } else {
                        None
                    } {
                        nba_out[i].value = val;
                        nba_out[i].mask = None;
                    } else if view[*sig_id] != val {
                        nba_out.push(NbaFast {
                            signal_id: *sig_id,
                            value: val,
                            block_index,
                         mask: None,
});
                    }
                }
                // Fused LoadSignal + LoadArrayElem + NbaAssign — see the
                // `exec_insns_isolated` sibling; reads come from `view`.
                Insn::NbaAssignArrayRead(b_nba_assign_array_read1) => {
    let (sig_id, array_name, idx_sig, width) = (&b_nba_assign_array_read1.dst_sig, &b_nba_assign_array_read1.array, &b_nba_assign_array_read1.idx_sig, &b_nba_assign_array_read1.width);
                    // §7.4.5 / §11.5.1: an x/z or OOB index reads 0 for 2-state
                    // elements and all-x for 4-state elements.
                    let miss_val = || {
                        if array_name.elem_two_state() {
                            Value::zero((*width).max(1))
                        } else {
                            Value::new((*width).max(1))
                        }
                    };
                    let val = match view[*idx_sig as usize].to_index() {
                        None => miss_val(),
                        Some(idx) => match resolve_bytecode_array_elem(
                            array_name,
                            idx,
                            array_first_id,
                            signal_name_to_id,
                        ) {
                            Some(eid) if is_packed_id(eid) => {
                                unsupported = true;
                                break;
                            }
                            Some(eid) => view[eid].resize_for_assign(*width),
                            None => miss_val(),
                        },
                    };
                    let sig_id = &(*sig_id as usize);
                    if let Some(i) = if nba_dup {
                        nba_out.iter().rposition(|n| n.signal_id == *sig_id)
                    } else {
                        None
                    } {
                        nba_out[i].value = val;
                        nba_out[i].mask = None;
                    } else if view[*sig_id] != val {
                        nba_out.push(NbaFast {
                            signal_id: *sig_id,
                            value: val,
                            block_index,
                         mask: None,
});
                    }
                }
                Insn::NbaAssignRange(b_nba_assign_range1) => {
    let (sig_id, hi, lo, val_reg) = (&b_nba_assign_range1.signal_id, &b_nba_assign_range1.hi, &b_nba_assign_range1.lo, &b_nba_assign_range1.value_reg);
                    let sig_id = &(*sig_id as usize);
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if oob_write_discard(high as i64, low as i64, signal_widths[*sig_id]) {
                        pc += 1;
                        continue;
                    }
                    let w = high - low + 1;
                    let val = vm_regs[*val_reg as usize].resize_for_assign(w);
                    let existing = nba_out.iter().rposition(|n| n.signal_id == *sig_id);
                    if let Some(i) = existing {
                        // In-place range patch (#1872 P2 item 5): no whole-wide
                        // clone on merge.
                        let sig_w = view[*sig_id].width;
                        nba_out[i]
                            .value
                            .copy_bits_from(low as usize, &val, 0, (high - low + 1) as usize);
                        if let Some(existing_mask) = &mut nba_out[i].mask {
                            if existing_mask.width != sig_w {
                                *existing_mask = existing_mask.resize(sig_w);
                            }
                            for bit_pos in low..=high {
                                existing_mask.set_bit_code(bit_pos as usize, 1);
                            }
                        }
                    } else {
                        // Compare FIRST (no clone): flop reloads usually match, and
                        // the unconditional clone of a wide signal (1 byte/bit Vec)
                        // was a top allocator cost on c910. Clone + merge only from
                        // the first differing bit.
                        let mut first_diff = None;
                        {
                            let src = &view[*sig_id];
                            for bit_pos in low..=high {
                                if src.get_bit(bit_pos as usize)
                                    != val.get_bit((bit_pos - low) as usize)
                                {
                                    first_diff = Some(bit_pos);
                                    break;
                                }
                            }
                        }
                        if let Some(start) = first_diff {
                            let mut new_val = view[*sig_id].clone();
                            let mut nba_mask = Value::zero(view[*sig_id].width);
                            for bit_pos in start..=high {
                                new_val.set_bit(
                                    bit_pos as usize,
                                    val.get_bit((bit_pos - low) as usize),
                                );
                                nba_mask.set_bit_code(bit_pos as usize, 1);
                            }
                            nba_out.push(NbaFast {
                                signal_id: *sig_id,
                                value: new_val,
                                mask: Some(nba_mask),
                                block_index,
                            });
                        }
                    }
                }
                Insn::NbaAssignBitDyn(sig_id, idx_reg, val_reg) => {
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z index modifies no bits.
                    if let Some(idx) = dyn_bit_index(&vm_regs[*idx_reg as usize]) {
                        let bit = vm_regs[*val_reg as usize].get_bit(0);
                        let existing = nba_out.iter().rposition(|n| n.signal_id == *sig_id);
                        if let Some(i) = existing {
                            // In-place single-bit patch (#1872 P2 item 5): no
                            // whole-wide clone on merge.
                            nba_out[i].value.set_bit(idx, bit);
                            if let Some(existing_mask) = &mut nba_out[i].mask {
                                if existing_mask.width != view[*sig_id].width {
                                    *existing_mask = existing_mask.resize(view[*sig_id].width);
                                }
                                existing_mask.set_bit_code(idx, 1);
                            }
                        } else if view[*sig_id].get_bit(idx) != bit {
                            let mut new_val = view[*sig_id].clone();
                            new_val.set_bit(idx, bit);
                            let mut nba_mask = Value::zero(view[*sig_id].width);
                            nba_mask.set_bit_code(idx, 1);
                            nba_out.push(NbaFast {
                                signal_id: *sig_id,
                                value: new_val,
                                mask: Some(nba_mask),
                                block_index,
                            });
                        }
                    }
                }
                Insn::NbaAssignArray(b_nba_assign_array1) => {
    let (array_name, idx_reg, val_reg, width) = (&b_nba_assign_array1.array, &b_nba_assign_array1.index_reg, &b_nba_assign_array1.value_reg, &b_nba_assign_array1.width);
                    // §11.5.1: an x/z index selects no element: the write
                    // is discarded (an out-of-range index is dropped by the
                    // element resolver below).
                    let Some(idx) = vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    let id = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        array_first_id,
                        signal_name_to_id,
                    );
                    if let Some(eid) = id {
                        if is_packed_id(eid) {
                            unsupported = true;
                            break;
                        }
                        let val = vm_regs[*val_reg as usize].resize_for_assign(*width);
                        // §10.4.2 last-write-wins: see the NbaAssign arm.
                        if let Some(i) = if nba_dup {
                            nba_out.iter().rposition(|n| n.signal_id == eid)
                        } else {
                            None
                        } {
                            nba_out[i].value = val;
                            nba_out[i].mask = None;
                        } else if view[eid] != val {
                            nba_out.push(NbaFast {
                                signal_id: eid,
                                value: val,
                                block_index,
                             mask: None,
});
                        }
                    }
                }
                Insn::Nop => {}
                // Insns this evaluator doesn't handle (dynamic-range writes,
                // array-range writes, AST fallback) — caller runs the entry
                // on the main thread.
                // EXHAUSTIVE ON PURPOSE — do not reintroduce a `_` arm here.
                //
                // These are the only `Insn`s this isolated evaluator cannot
                // run; hitting one makes the caller redo the entry on the main
                // thread. Listing them explicitly means a NEWLY ADDED opcode
                // fails to compile instead of silently landing here and being
                // treated as unsupported — which would look like a correct
                // fallback while quietly disabling parallel evaluation for
                // every block containing it. That silent-acceptance mode is
                // how this codebase has lost coverage before (the JIT's
                // `is_supported` list rotted to 28% with no build error), and
                // this match is the safety net for porting the exec loops to a
                // new instruction representation, so it must not have a hole.
                Insn::NbaAssignRangeDyn(..)
                | Insn::BlockingAssignDelayed(..)
                | Insn::BlockingAssignDelayedReg(..)
                | Insn::BlockingAssignDelayedSliceReg(..)
                | Insn::NbaAssignArrayRange(..)
                | Insn::BlockingAssignArrayRange(..)
                | Insn::StmtFallback(..)
                | Insn::AppendStruct(..)
                | Insn::NewSequence(..)
                | Insn::ClassParameter(..)
                | Insn::FlushChannels(..)
                | Insn::Urandom(..)
                | Insn::DynamicBits(..)
                | Insn::InsideEq(..)
                | Insn::BitQuery(..)
                | Insn::LoadVifSignal(..)
                | Insn::EvalExprFallback(..)
                | Insn::TimeRead(..)
                | Insn::RealMath(..)
                | Insn::NbaAssignDelayedReg(..)
                | Insn::FormatWrite(..)
                | Insn::LoadDynElem(..)
                | Insn::QueuePop(..)
                | Insn::StoreDynElem(..)
                | Insn::CovHit(..)
                | Insn::AssertImm(..)
                | Insn::QualViolation(..)
                | Insn::QualCheck(..) => {
                    unsupported = true;
                }
            });
            pc += 1;
        }
        (nba_out, unsupported)
    }

    /// Execute a compiled bytecode block. Returns true if executed successfully.
    #[inline]
    /// XEZIM_TRACE_ALWAYS: emit one line per always-block firing. `label`
    /// is built lazily by the caller only when tracing is on.
    pub(super) fn trace_always_fire(&self, label: &str) {
        if let Some(filter) = &self.trace_always {
            if filter.is_empty() || label.contains(filter.as_str()) {
                eprintln!("[AWTRACE] t={} {}", self.time, label);
            }
        }
    }

    /// Label for a comb entry: kind, index, scope, first written signals.
    pub(super) fn comb_entry_trace_label(&self, eidx: usize, entry: &CombEntry) -> String {
        let kind = match &entry.item {
            CombItem::AlwaysBlock { is_always_comb, .. }
            | CombItem::CompiledAlwaysBlock { is_always_comb, .. } => {
                if *is_always_comb {
                    "always_comb"
                } else {
                    "always@*"
                }
            }
            CombItem::ContAssign { .. }
            | CombItem::CompiledContAssign { .. }
            | CombItem::BulkArrayCopy { .. } => "assign",
            _ => "comb",
        };
        let writes: Vec<&str> = entry
            .cold
            .write_signal_ids
            .iter()
            .take(3)
            .filter_map(|&id| self.name_opt(id as usize))
            .collect();
        format!(
            "{}#{} scope={} writes={}",
            kind,
            eidx,
            entry.cold.scope_hint.as_deref().unwrap_or("-"),
            writes.join(",")
        )
    }

    /// `--trace-always` label construction for `exec_bytecode`. Kept `#[cold]`
    /// and out of line: it needs two `HashSet<String>`, a `Vec<String>` and a
    /// `format!` of stack scratch, and inlining that into `exec_bytecode` — a
    /// function whose whole job is a few loads and a call — inflated its frame
    /// and prologue for a branch that is not taken on any production run.
    #[cold]
    #[inline(never)]
    pub(super) fn exec_bytecode_trace(&mut self, block_idx: usize) {
        let label = {
            let blk = &self.edge_blocks[block_idx];
            let mut writes: HashSet<String> = HashSet::default();
            let mut reads: HashSet<String> = HashSet::default();
            Self::collect_stmt_reads(&blk.stmt, &self.module, &mut reads, &mut writes);
            let mut ws: Vec<String> = writes.into_iter().take(3).collect();
            ws.sort();
            format!(
                "always_ff#{} scope={} writes={}",
                block_idx,
                if blk.scope.is_empty() {
                    "-"
                } else {
                    blk.scope.as_str()
                },
                ws.join(",")
            )
        };
        self.trace_always_fire(&label);
    }

    /// Record the instance scope of the block about to run, for `%m`.
    /// `clear`+`push_str` keeps the existing allocation; the equality guard
    /// skips even the memcpy for the common case of consecutive blocks in one
    /// scope. See the `m_block_scope` field doc.
    #[inline]
    pub(super) fn set_m_block_scope(&mut self, scope: Option<&str>) {
        // Contents no longer correspond to an interned edge-block scope.
        self.m_block_scope_id = u32::MAX;
        self.m_block_active = true;
        match scope {
            Some(s) => {
                if self.m_block_scope != s {
                    self.m_block_scope.clear();
                    self.m_block_scope.push_str(s);
                }
            }
            None => self.m_block_scope.clear(),
        }
    }

    /// Scope for a `TsInsn::Fallback` of a comb entry: what the four-state
    /// comb path sets before evaluating the entry (`%m`, bare-name hint).
    #[cold]
    #[inline(never)]
    pub(super) fn ts_fallback_enter(
        &mut self,
    ) -> Option<TsFallbackScope> {
        let e = self.ts_cur_eidx as usize;
        if e == u32::MAX as usize {
            return None;
        }
        let (p, n) = self.settle_entries_view;
        let entry = if !p.is_null() && e < n {
            // SAFETY: the settle published the taken vector's buffer, which is
            // heap-stable and outlives this call (restored before returning).
            Some(unsafe { &*p.add(e) })
        } else {
            self.comb_entries.get(e)
        };
        let hint = entry.and_then(|en| en.cold.scope_hint.clone());
        let always_pid = entry.and_then(|en| en.cold.always_pid);
        let is_always = entry.is_some_and(|en| {
            matches!(
                en.item,
                CombItem::CompiledAlwaysBlock { .. } | CombItem::AlwaysBlock { .. }
            )
        });
        let prev_hint = self.name_resolve_hint.borrow().clone();
        let prev_act = match entry {
            Some(en) => self.enter_comb_scope(en),
            None => self.activation_scope.borrow().clone(),
        };
        let prev_ts = self.timescale_scope_override.take();
        let prev_pid = always_pid.map(|pid| std::mem::replace(&mut self.current_pid, pid));
        self.set_m_block_scope(hint.as_deref());
        if hint.is_some() {
            *self.name_resolve_hint.borrow_mut() = hint.clone();
        }
        // `$time`/`%t` in the fallback scale to the entry's module timescale,
        // as the four-state arm arranges.
        self.timescale_scope_override = if is_always {
            Some(hint.unwrap_or_default())
        } else {
            hint
        };
        Some((prev_hint, prev_ts, prev_pid, prev_act))
    }

    #[cold]
    #[inline(never)]
    pub(super) fn ts_fallback_exit(
        &mut self,
        saved: Option<TsFallbackScope>,
    ) {
        if let Some((prev_hint, prev_ts, prev_pid, prev_act)) = saved {
            *self.activation_scope.borrow_mut() = prev_act;
            if let Some(pid) = prev_pid {
                self.current_pid = pid;
            }
            *self.name_resolve_hint.borrow_mut() = prev_hint;
            self.timescale_scope_override = prev_ts;
        }
    }

    pub(super) fn exec_bytecode(&mut self, block_idx: usize) -> bool {
        // Install THIS block's activation scope (see `activation_scope`) —
        // the same contract as run_process_stmts. exec_bytecode is the edge
        // block's activation entry from every caller (sequential dispatch,
        // the needs_hint AST-fallback branch, parallel), and its interpreter
        // can execute StmtFallback insns — raw AST statements whose
        // bare names must resolve in this block's scope even after an
        // earlier statement's hierarchical reference ratcheted the resolve
        // hint into an instance (a `u_child.x = 1` write must not redirect
        // the block's own bare names into u_child). The needs_hint branch
        // re-installs the same value around its post-return AST fallback.
        // Fast path: a nested activation whose scope is already installed
        // skips the clone and RefCell churn.
        //
        // A light block (see `edge_block_light`) never resolves a name, so
        // it needs no activation scope at all. Returning before the install
        // keeps the per-firing String clone off the dispatch of the
        // overwhelming majority of RTL blocks.
        if self
            .edge_block_light
            .get(block_idx)
            .copied()
            .unwrap_or(false)
        {
            return self.exec_bytecode_inner(block_idx);
        }
        let already = {
            let scope = self
                .edge_blocks
                .get(block_idx)
                .map(|b| b.scope.as_str())
                .unwrap_or("");
            self.activation_scope.borrow().as_deref() == Some(scope)
        };
        if already {
            return self.exec_bytecode_inner(block_idx);
        }
        let saved_activation_scope = self.activation_scope.replace(Some(
            self.edge_blocks
                .get(block_idx)
                .map(|b| b.scope.clone())
                .unwrap_or_default(),
        ));
        let ran = self.exec_bytecode_inner(block_idx);
        *self.activation_scope.borrow_mut() = saved_activation_scope;
        ran
    }

    pub(super) fn exec_bytecode_inner(&mut self, block_idx: usize) -> bool {
        if self.trace_always.is_some() {
            self.exec_bytecode_trace(block_idx);
        }
        // Scope bookkeeping (`%m` buffer + `name_resolve_hint`) only matters
        // to blocks that can print `%m` or resolve a bare name — fallbacks
        // and `Format` insns. A "light" block (the overwhelming majority in
        // an RTL run) skips both; the hint clone in particular was a String
        // allocation on EVERY firing (~580 blocks/tick on c906).
        let light = self
            .edge_block_light
            .get(block_idx)
            .copied()
            .unwrap_or(false);
        if !light {
            self.m_block_active = true;
            // Record the firing block's instance scope for `%m`. Short-string
            // compare that usually falls through; only a genuine scope CHANGE
            // touches the buffer, and then `take`/put-back reuses the existing
            // allocation (the borrow checker needs the buffer out of `self`
            // to copy into it).
            let scope_id = self
                .edge_block_scope_id
                .get(block_idx)
                .copied()
                .unwrap_or(u32::MAX);
            if self.m_block_scope_id != scope_id {
                let mut mbs = std::mem::take(&mut self.m_block_scope);
                mbs.clear();
                mbs.push_str(&self.edge_blocks[block_idx].scope);
                self.m_block_scope = mbs;
                self.m_block_scope_id = scope_id;
            }
            // `name_resolve_hint` is a ratchet every resolution advances;
            // without a reset here, a fallback stmt in THIS block resolves
            // bare names under whatever scope the previous block or process
            // left behind — a TOP-module `$display(d)` after a sub-instance
            // block read the instance's same-named port copy. Install this
            // block's own scope (None for a top block) so intra-block
            // ratcheting still works but nothing leaks across blocks.
            let scope = &self.edge_blocks[block_idx].scope;
            *self.name_resolve_hint.borrow_mut() = if scope.is_empty() {
                None
            } else {
                Some(scope.clone())
            };
        }
        // Native two-state body first (XEZIM_TS_JIT=1): the executor's
        // stream as machine code; a bail falls through to the paths below,
        // which run this activation as they would without it.
        #[cfg(feature = "jit")]
        if self.ts_jit_on {
            if let Some(Some((f, off))) = self.ts_native_edge.get(block_idx).copied() {
                if self.ts_native_edge_run(block_idx, f, off) {
                    return true;
                }
            } else {
                self.ts_native_note_edge(block_idx);
            }
        }
        // Templated AOT slot first (same rc protocol as the JitFn path:
        // 0 = done, 1 = transient X/Z bail — interpreter runs this firing,
        // slot stays armed — >=2 = permanent, disarm).
        #[cfg(feature = "jit")]
        if let Some(Some((tf, toff, _tlen))) = self.edge_tpl_fns.get(block_idx).copied() {
            let map = unsafe { self.edge_tpl_map_blob.as_ptr().add(toff as usize) };
            let self_ptr: *mut u8 = self as *mut Self as *mut u8;
            match unsafe { tf(self_ptr, map) } {
                0 => {
                    self.prof_insns_executed += self
                        .edge_block_insn_len
                        .get(block_idx)
                        .copied()
                        .unwrap_or(0) as u64;
                    return true;
                }
                1 => {}
                _ => {
                    self.edge_tpl_fns[block_idx] = None;
                }
            }
        }
        // Fast path: if we JIT-compiled this block, call the native fn
        // directly. Zero-cost when the jit feature is off (jit_fns stays
        // empty; index returns None which short-circuits).
        if let Some(Some(jit_fn)) = self.jit_fns.get(block_idx).copied() {
            #[cfg(feature = "jit")]
            self.jit_plain_refresh();
            let self_ptr: *mut u8 = self as *mut Self as *mut u8;
            let rc = unsafe { jit_fn(self_ptr) };
            match rc {
                0 => {
                    // Success — JIT executed the entire block.
                    self.prof_insns_executed += self
                        .edge_block_insn_len
                        .get(block_idx)
                        .copied()
                        .unwrap_or(0) as u64;
                    return true;
                }
                1 => {
                    // Transient fallback: pre-check found X/Z on at least
                    // one input. JIT bailed BEFORE executing any side-
                    // effecting Insn — fall through to the interpreter
                    // for THIS execution but keep the JIT armed for next
                    // time (X/Z usually clears post-reset). Path B from
                    // the JIT roadmap.
                }
                _ => {
                    // Permanent fallback (rc >= 2): block hit a runtime
                    // condition the JIT can't recover from. Disable JIT
                    // for this block for the rest of the run.
                    self.jit_fns[block_idx] = None;
                }
            }
        }
        // On-demand compilation: one wake of the block's budget; the time
        // slot's end compiles it once the budget is spent.
        #[cfg(feature = "jit")]
        if let Some(n) = self.jit_hot_edge.get_mut(block_idx)
            && *n > 0
        {
            *n -= 1;
            // A block native two-state code will take waits for it; it
            // comes back here only if that refuses the stream.
            if *n == 0 && !(self.ts_jit_on && self.ts_native_edge_eligible(block_idx)) {
                self.jit_hot_queue.push(block_idx as u32);
            }
        }
        // Try the two-state arena after tracing, scope setup, and native dispatch.
        if let Some(h) = self.ts_edge_hdr.get(block_idx).copied()
            && h.kind() != 0
        {
            #[cfg(feature = "jit")]
            let w0 = self.ts_loop_work;
            let ok = self.ts_guard_and_exec_edge_arena(block_idx, h);
            #[cfg(feature = "jit")]
            self.ts_native_note_edge_work(block_idx, w0);
            return ok;
        }
        #[cfg(feature = "jit")]
        let w0 = self.ts_loop_work;
        // X-free edge bodies run on u64 words. NBA queue semantics are
        // preserved by StoreNba; blocking stores record §9.2 edge writes
        // through after_signal_write. The resolved slot is checked FIRST so
        // non-lowerable blocks pay one enum test; only the initial lowering
        // takes the block out (borrow) and puts it back.
        self.ts_cur_eidx = u32::MAX;
        match self.ts_edge.get(block_idx) {
            Some(TsSlot::No) => {}
            Some(TsSlot::Yes(ts)) => {
                let ts = std::sync::Arc::clone(ts);
                let ok = self.ts_guard_and_exec(&ts);
                #[cfg(feature = "jit")]
                self.ts_native_note_edge_work(block_idx, w0);
                if ok {
                    return true;
                }
                if self.ts_last_xbail {
                    self.ts_xbail_note(2, block_idx);
                }
                if self.ts_exec_aborted {
                    if block_idx >= self.ts_edge_abortn.len() {
                        self.ts_edge_abortn.resize(block_idx + 1, 0);
                    }
                    self.ts_edge_abortn[block_idx] =
                        self.ts_edge_abortn[block_idx].saturating_add(1);
                    if self.ts_edge_abortn[block_idx] >= TS_ABORT_DEMOTE {
                        self.ts_edge[block_idx] = TsSlot::No;
                        if let Some(h) = self.ts_edge_hdr.get_mut(block_idx) {
                            h.len_kind = 0;
                        }
                    }
                }
            }
            _ => {
                if let Some(cb) = self.compiled_edge_blocks[block_idx].take() {
                    // Every body is offered to the lowering, tiny ones
                    // included: with registers used in place and no per-fire
                    // `Arc` traffic the two-state entry is cheaper than the
                    // interpreter even for a 4-insn 2-flop sync (the old
                    // `>= 8` gate cost 0.85% of c906 memcpy cycles).
                    let ran = self.try_two_state_in(block_idx, &cb, true);
                    #[cfg(feature = "jit")]
                    self.ts_native_note_edge_work(block_idx, w0);
                    self.compiled_edge_blocks[block_idx] = Some(cb);
                    if ran {
                        return true;
                    }
                }
            }
        }
        // Interpreter path.
        self.exec_bytecode_interp(block_idx)
    }

    pub(super) fn exec_bytecode_interp(&mut self, block_idx: usize) -> bool {
        if !self.ts_sleep.is_empty() {
            if let Some(c) = self.ts_asleep_edge.get_mut(block_idx) {
                if *c != 0 {
                    *c = c.saturating_add(1);
                }
            }
        }
        let Some(block) = self.compiled_edge_blocks[block_idx].take() else {
            return false;
        };
        let num_regs = block.num_regs as usize;
        // The block runs in the CURRENT register window, resized up to its
        // register count. Restore the window length afterwards: a length
        // left behind makes the next `push_vec_frame` (a process-FSM wake)
        // refuse its O(1) buffer swap and clone the whole FSM frame in and
        // out instead — on a clocked design that is one clone per wake per
        // edge-block register. The buffer CONTENTS past the restored length
        // stay, so a later fire of the same block still sees its own stale
        // registers exactly as before.
        let saved_len = self.vm_regs.len();
        if saved_len < num_regs {
            self.vm_regs.resize(num_regs, Value::zero(1));
        }
        let at = self.prof_insns_executed;
        self.exec_insns(&block.instructions);
        self.vm_regs.restore_len(saved_len);
        self.compiled_edge_blocks[block_idx] = Some(block);

        if self.trace_comb_paths {
            if block_idx >= self.edge_path_counts.len() {
                self.edge_path_counts.resize(block_idx + 1, [0; 2]);
            }
            self.edge_path_counts[block_idx][0] += 1;
            self.edge_path_counts[block_idx][1] += self.prof_insns_executed - at;
        }
        true
    }

    /// Keep class-only dispatch out of the common VM loop.
    #[inline(never)]
    pub(super) fn exec_class_opcode(&mut self, insn: &super::bytecode::Insn) -> u64 {
        use super::bytecode::{CastDest, Insn};
        let mut local_count = 0;
        match insn {
            Insn::CallMethod(b_call_method) => {let (dest, handle_reg, mref, arg_start, n_args) = (&b_call_method.dest, &b_call_method.handle_reg, &b_call_method.target, &b_call_method.arg_start, &b_call_method.n_args);
                let method: &str = &mref.method;
                let static_class = mref.static_class.as_deref();
                let handle = self.vm_regs[*handle_reg as usize].to_u64().unwrap_or(0) as usize;
                let base = *arg_start as usize;
                let n = *n_args as usize;
                // class-perf P3: direct VM->VM dispatch when the callee
                // itself has a compiled fast-call entry — skips arg
                // materialization (the sized-hex round-trip) and the
                // interpreter's binding loop. Guards inside return
                // None for every shape the interpreter handles
                // specially (including omitted default arguments, which
                // fall back below with `static_class`).
                // §13.5.2: a frame actual is bound by name from this frame
                // (`frame_args`), so only the interpreter's binder can take
                // the call, never a register-sourced direct entry.
                let frame_args = b_call_method.frame_args.as_deref();
                if frame_args.is_none()
                    && let Some(v) = self.vm_try_direct_call_from(
                        handle,
                        None,
                        method,
                        Some(mref.as_ref()),
                        base,
                        n,
                    )
                {
                    self.vm_regs[*dest as usize] = v;
                    self.vm_ret_coll = self.pending_ret_collection.clone();
                    local_count += 1;
                } else {
                    let saved_light = self
                        .vm_light_class
                        .is_some()
                        .then(|| self.enter_light_ast_fallback())
                        .flatten();
                    // class-perf row 2: resolve the callee once more for the
                    // write-back temp set. A wrong guess here (ctor-stack
                    // dispatch edge) merely keeps the constant wrapper —
                    // the historic behavior — never a wrong write-back.
                    let callee_class = self
                        .heap
                        .get(handle)
                        .and_then(|i| i.as_ref().map(|inst| inst.class_name.to_string()));
                    if frame_args.is_none()
                        && let Some(ref cn) = callee_class
                        && self.can_stage_vm_value_args(handle, cn, method, n)
                    {
                        self.stage_vm_value_args(base, n);
                        let result =
                            self.exec_method_call_with_static(handle, method, &[], static_class);
                        self.clear_vm_value_args();
                        self.vm_regs[*dest as usize] = result;
                        self.vm_ret_coll = self.pending_ret_collection.take();
                        local_count += 1;
                    } else {
                        let (mut args, mut temps) = match callee_class {
                            Some(cn) => self.vm_args_with_writeback(&cn, method, handle, base, n),
                            None => {
                                let mut a = Vec::with_capacity(n);
                                for i in 0..n {
                                    let v = self
                                        .vm_regs
                                        .get(base + i)
                                        .cloned()
                                        .unwrap_or_else(|| Value::zero(32));
                                    a.push(self.value_method_arg_expr(&v));
                                }
                                (a, VmArgTemps::default())
                            }
                        };
                        if let Some(fa) = frame_args {
                            self.vm_bind_frame_args(&mut args, &mut temps, fa);
                        }
                        let result =
                            self.exec_method_call_with_static(handle, method, &args, static_class);
                        if temps.any() {
                            self.vm_drain_arg_temps(base, n, temps);
                        }
                        self.vm_regs[*dest as usize] = result;
                        // class-perf collection-return: only a following
                        // `AssignPendingColl` can consume a collection result, so
                        // move it there; a `pending_ret_collection` surviving here
                        // could only leak into an outer, unrelated assign (the AST
                        // path's `assign_pending_ret_collection` TAKES it too).
                        self.vm_ret_coll = self.pending_ret_collection.take();
                        local_count += 1;
                    }
                    if saved_light.is_some() {
                        self.exit_light_ast_fallback(saved_light);
                    }
                }
            }
            Insn::CallScopedMethod(b_call_scoped_method) => {let (dest, this_reg, names, arg_start, n_args) = (&b_call_scoped_method.dest, &b_call_scoped_method.this_reg, &b_call_scoped_method.target, &b_call_scoped_method.arg_start, &b_call_scoped_method.n_args);
                let (start_class, method) = (names.0.as_ref(), names.1.as_ref());
                let handle = self.vm_regs[*this_reg as usize].to_u64().unwrap_or(0) as usize;
                let base = *arg_start as usize;
                let n = *n_args as usize;
                // Value-const actuals + row-2 write-back temps, exactly
                // like CallMethod. The start class was baked at compile
                // time (§8.15 super / §8.20 non-virtual bare call): run
                // the body via the hierarchy walk from that class —
                // non-virtual, ctor chaining included.
                let frame_args = b_call_scoped_method.frame_args.as_deref();
                if frame_args.is_none()
                    && let Some(v) = self.vm_try_direct_call_from(
                        handle,
                        Some(start_class),
                        method,
                        None,
                        base,
                        n,
                    )
                {
                    self.vm_regs[*dest as usize] = v;
                    self.vm_ret_coll = self.pending_ret_collection.clone();
                    local_count += 1;
                    return local_count;
                }
                let saved_light = self
                    .vm_light_class
                    .is_some()
                    .then(|| self.enter_light_ast_fallback())
                    .flatten();
                if frame_args.is_none()
                    && handle != 0
                    && self.can_stage_vm_value_args(handle, start_class, method, n)
                {
                    self.stage_vm_value_args(base, n);
                    let result =
                        self.exec_method_in_class_hierarchy(handle, start_class, method, &[]);
                    self.clear_vm_value_args();
                    self.vm_regs[*dest as usize] = result;
                    self.vm_ret_coll = self.pending_ret_collection.clone();
                    local_count += 1;
                } else {
                    let (mut args, mut temps) =
                        self.vm_args_with_writeback(start_class, method, handle, base, n);
                    if let Some(fa) = frame_args {
                        self.vm_bind_frame_args(&mut args, &mut temps, fa);
                    }
                    let result = if handle == 0 {
                        // §8.23: a null receiver still has a legally callable
                        // STATIC target — a static method neither needs nor
                        // references `this` (§8.7), so it resolves on the
                        // declared class. §8.4: so does a non-virtual instance
                        // method (see `call_on_null_receiver`).
                        match self.call_on_null_receiver(start_class, method, &args) {
                            Some(v) => v,
                            None => self
                                .exec_static_method_via_object(start_class, method, &args, 0)
                                .unwrap_or_else(|| Value::zero(32)),
                        }
                    } else {
                        self.exec_method_in_class_hierarchy(handle, start_class, method, &args)
                    };
                    if temps.any() {
                        self.vm_drain_arg_temps(base, n, temps);
                    }
                    self.vm_regs[*dest as usize] = result;
                    self.vm_ret_coll = self.pending_ret_collection.clone();
                    local_count += 1;
                }
                if saved_light.is_some() {
                    self.exit_light_ast_fallback(saved_light);
                }
            }
            Insn::CallFreeFunction(b_call_free_function) => 'call: {
                let (dest, fname, arg_start, n_args) = (&b_call_free_function.dest, &b_call_free_function.func, &b_call_free_function.arg_start, &b_call_free_function.n_args);
                let base = *arg_start as usize;
                let n = *n_args as usize;
                // §23.8, §20.3: a hierarchical call runs in the callee's
                // instance, as `exec_scoped_fn_call` arranges for the AST.
                let scoped_call = b_call_free_function
                    .scope
                    .as_deref()
                    .map(|sc| self.enter_scoped_free_call(sc));
                // The callee resolves from the SAME table the compiler
                // admitted it from; a vanishing entry (module swap)
                // yields a benign zero like every other missing fn.
                let fd = self.fn_decl_rc(&fname.0);
                // §26.3: the package the callee's body runs in. A call the
                // compiler bound to `P::name` names it outright; any other
                // callee runs in its declaring scope.
                let pkg = match &fd {
                    Some(fd) => self.free_call_pkg(&fname.0, fd),
                    None => None,
                };
                // Fast dispatch when this callee has a compiled block
                // (compiled→compiled chain): it reads the argument registers
                // directly, so no AST actuals are synthesized on this route.
                if b_call_free_function.ref_locals.is_empty()
                    && let Some(fd) = &fd
                    && let Some(v) = self.vm_try_direct_free_fn_call(fd, pkg.as_deref(), base, n)
                {
                    self.vm_regs[*dest as usize] = v;
                    self.vm_ret_coll = self.pending_ret_collection.clone();
                    local_count += 1;
                    if let Some(saved) = scoped_call {
                        self.exit_scoped_free_call(saved);
                    }
                    break 'call;
                }
                // DPI imports are NOT in the function table. When the callee
                // resolves to an import, `output` formals must be written
                // back into the argument registers: the DPI bridge assigns
                // through `assign_value` on the synthesized actuals, so an
                // `output` position gets a scratch lvalue whose landing in
                // `self.signals` is copied back into `vm_regs` after the
                // call. The compiled caller then moves the register into its
                // own lvalue (compile-time copyback).
                let import_ports: Option<Vec<crate::ast::decl::FunctionPort>> = if fd.is_none() {
                    self.module
                        .dpi_imports
                        .get(fname.0.as_ref())
                        .and_then(|s| match &s.proto {
                            crate::ast::decl::DPIProto::Function(f) => Some(f.ports.clone()),
                            _ => None,
                        })
                } else {
                    None
                };
                let mut out_slots: Vec<(usize, String)> = Vec::new();
                let port_types: Option<&Vec<crate::ast::decl::FunctionPort>> =
                    fd.as_ref().map(|f| &f.ports).or(import_ports.as_ref());
                let mut args = Vec::with_capacity(n);
                for i in 0..n {
                    let v = self
                        .vm_regs
                        .get(base + i)
                        .cloned()
                        .unwrap_or_else(|| Value::zero(32));
                    let port_is_string = port_types.and_then(|p| p.get(i)).is_some_and(|p| {
                        matches!(
                            &p.data_type,
                            crate::ast::types::DataType::Simple {
                                kind: crate::ast::types::SimpleType::String,
                                ..
                            }
                        )
                    });
                    let is_output = import_ports
                        .as_ref()
                        .and_then(|p| p.get(i))
                        .is_some_and(|p| p.direction == PortDirection::Output);
                    let by_ref = b_call_free_function
                        .ref_locals
                        .iter()
                        .find(|(slot, _)| *slot == i);
                    if is_output || by_ref.is_some() {
                        let nm = by_ref
                            .map(|(_, n)| n.clone())
                            .unwrap_or_else(|| format!("__xz_dpi_out_{i}"));
                        args.push(Expression::new(
                            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                                root: None,
                                module_scoped: false,
                                path: vec![crate::ast::expr::HierPathSegment {
                                    name: crate::ast::Identifier {
                                        name: nm.clone(),
                                        span: crate::ast::Span::dummy(),
                                    },
                                    selects: Vec::new(),
                                    scoped: false,
                                }],
                                span: crate::ast::Span::dummy(),
                                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                cached_resolved_name: crate::ast::cache::NameCache::new(),
                                bound: crate::ast::binding::Bound::UNSET,
                            })),
                            crate::ast::Span::dummy(),
                        ));
                        if is_output {
                            out_slots.push((base + i, nm));
                        }
                    } else if port_is_string && !v.is_real {
                        if fd.is_some() {
                            args.push(self.make_intra_saved_expr(v, crate::ast::Span::dummy()));
                        } else {
                            // DPI C import expects a StringLiteral.
                            args.push(Expression::new(
                                ExprKind::StringLiteral(v.to_sv_string()),
                                crate::ast::Span::dummy(),
                            ));
                        }
                    } else {
                        args.push(self.value_method_arg_expr(&v));
                    }
                }
                let result = match fd {
                    Some(fd) => {
                        self.pending_pkg_scope = pkg.map(|p| p.to_string());
                        self.exec_function_call(&fd, &args)
                    }
                    None => self
                        .exec_dpi_import_call(&fname.0, &args)
                        .unwrap_or_else(|| Value::zero(32)),
                };
                for (slot, nm) in out_slots {
                    if let Some(v) = self.sig_remove(&nm) {
                        if slot < self.vm_regs.len() {
                            self.vm_regs[slot] = v;
                        }
                    }
                }
                self.vm_regs[*dest as usize] = result;
                self.vm_ret_coll = self.pending_ret_collection.clone();
                local_count += 1;
                if let Some(saved) = scoped_call {
                    self.exit_scoped_free_call(saved);
                }
            }
            Insn::CallStaticScoped(b_call_static_scoped) => {let (dest, names, arg_start, n_args) = (&b_call_static_scoped.dest, &b_call_static_scoped.target, &b_call_static_scoped.arg_start, &b_call_static_scoped.n_args);
                let (recv, method) = (names.0.as_ref(), names.1.as_ref());
                // Step 9h: class-scope static call — marshal register
                // args and re-enter the interpreter's SHARED resolution
                // (type-param binding, embedded spec, class name, typedef
                // aliases), exactly the AST member-call path.
                let base = *arg_start as usize;
                let n = *n_args as usize;
                // class-perf Change 3: a no-arg static call may run the
                // callee's compiled block in place, skipping the per-call
                // resolution walk + `try_run_compiled_method` prologue
                // (singleton getters in hot loops). `None` falls through to
                // the historic interpreter route, byte-identical.
                use super::bytecode::StaticReceiver;
                let target = match &b_call_static_scoped.receiver {
                    StaticReceiver::Plain => None,
                    StaticReceiver::MemberTypedef(alias) => self.resolve_class_member_typedef_spec(recv, alias),
                    StaticReceiver::Specialized(text)
                    | StaticReceiver::SpecializedMembers(text, _) => self.resolve_call_spec_params(
                        Some((recv.to_owned(), text.to_string())), &self.lexical_spec(),
                    ),
                };
                let v = if let StaticReceiver::SpecializedMembers(_, names) =
                    &b_call_static_scoped.receiver
                {
                    let args: Vec<_> = names.iter().map(|n| Self::frame_name_expr(&n.0)).collect();
                    if let Some((base_class, sig)) = target {
                        self.exec_static_in_spec(&base_class, sig, method, &args)
                    } else {
                        self.exec_class_scope_static_call(recv, method, &args)
                    }.unwrap_or_else(|| Value::zero(32))
                } else if let Some((base_class, sig)) = target {
                    // Only input arguments are admitted for class member typedefs.
                    let args: Vec<_> = (base..base + n)
                        .map(|r| self.value_method_arg_expr(&self.vm_regs[r])).collect();
                    self.exec_static_in_spec(&base_class, sig, method, &args)
                        .unwrap_or_else(|| Value::zero(32))
                } else if matches!(b_call_static_scoped.receiver, StaticReceiver::MemberTypedef(_)) {
                    // Never dispatch an unresolved alias on the owner itself.
                    Value::zero(32)
                } else if n == 0 && self.module.classes.contains_key(recv) {
                    self.vm_try_direct_static_call(recv, method, base, n)
                        .unwrap_or_else(|| {
                            let (args, temps) =
                                self.vm_args_with_writeback(recv, method, 0, base, n);
                            let v = self
                                .exec_class_scope_static_call(recv, method, &args)
                                .unwrap_or_else(|| Value::zero(32));
                            if temps.any() {
                                self.vm_drain_arg_temps(base, n, temps);
                            }
                            v
                        })
                } else {
                    let (args, temps) = self.vm_args_with_writeback(recv, method, 0, base, n);
                    let v = self
                        .exec_class_scope_static_call(recv, method, &args)
                        .unwrap_or_else(|| Value::zero(32));
                    if temps.any() {
                        self.vm_drain_arg_temps(base, n, temps);
                    }
                    v
                };
                self.vm_regs[*dest as usize] = v;
                self.vm_ret_coll = self.pending_ret_collection.clone();
                local_count += 1;
            }
            Insn::LoadClassStatic(dest, names) => {
                let (class, prop) = (names.0.as_ref(), names.1.as_ref());
                // Step 9g: static-property read — class_static_get does
                // the parent-chain walk AND the per-specialization
                // keying from the baked defining class, mirroring the
                // AST's unqualified-static fallback (lexical ctx).
                let v = self
                    .class_static_get(class, prop)
                    .unwrap_or_else(|| Value::zero(32));
                self.vm_regs[*dest as usize] = v;
                local_count += 1;
            }
            Insn::StoreClassStatic(names, src) => {
                let (class, prop) = (names.0.as_ref(), names.1.as_ref());
                // Step 9g: static-property store — the Value is stored
                // UNRESIZED (class_static_set semantics), immediately
                // visible to the interpreter.
                let v = self.vm_regs[*src as usize].clone();
                self.class_static_set(class, prop, v);
            }
            Insn::ConstructObject(b_construct_object) => {let (dest, class, arg_start, n_args) = (&b_construct_object.dest, &b_construct_object.class, &b_construct_object.arg_start, &b_construct_object.n_args);
                // `class\0mask`: positions of empty actuals (defaults).
                let (class, empty_mask): (&str, u64) = match class.0.split_once('\u{0}') {
                    Some((c, m)) => (c, m.parse().unwrap_or(0)),
                    None => (&class.0, 0),
                };
                // Step 9g: `new(args)` / bare `new` — §8.8 constructor
                // of the baked DEFINING class. Allocation, property
                // inits, and the ctor chain all stay in
                // instantiate_class (interpreter-owned).
                let base = *arg_start as usize;
                let mut argvals: Vec<Value> = Vec::with_capacity(*n_args as usize);
                for i in 0..*n_args as usize {
                    argvals.push(
                        self.vm_regs
                            .get(base + i)
                            .cloned()
                            .unwrap_or(Value::zero(32)),
                    );
                }
                let args: Vec<Expression> = argvals
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        if i < 64 && empty_mask & (1 << i) != 0 {
                            Expression::new(ExprKind::Empty, crate::ast::Span::dummy())
                        } else {
                            self.value_method_arg_expr(v)
                        }
                    })
                    .collect();
                let v = if let Some(cd) = self.module.classes.get(class).cloned() {
                    let v = self.instantiate_class(&cd, &args);
                    // §8.21: constructing an abstract/interface class is a
                    // run-time fatal that aborts the run. Stop here rather
                    // than letting later instructions execute on the null
                    // handle it returned (the VM loop also breaks on
                    // `finished` after this opcode group).
                    if self.finished {
                        return local_count + 1;
                    }
                    v
                } else if let Some(kind) = self.builtin_container_kind(class) {
                    let typed = class.contains('#');
                    let h = self.alloc_typed_container(kind, &args, typed);
                    Value::from_u64(h as u64, 32)
                } else {
                    Value::zero(32)
                };
                self.vm_regs[*dest as usize] = v;
                local_count += 1;
            }
            Insn::ShallowCopy(dest, src) => {
                let src_h = self.vm_regs[*src as usize].to_u64().unwrap_or(0) as usize;
                let v = self.copy_construct(src_h);
                self.vm_regs[*dest as usize] = v;
                local_count += 1;
            }
            Insn::CallCollMethod(b_call_coll_method) => {let (dest, handle_reg, names, arg_start, n_args, bare) = (&b_call_coll_method.dest, &b_call_coll_method.handle_reg, &b_call_coll_method.target, &b_call_coll_method.arg_start, &b_call_coll_method.n_args, &b_call_coll_method.bare);
                let (member, method) = (names.0.as_ref(), names.1.as_ref());
                let handle = self.vm_regs[*handle_reg as usize].to_u64().unwrap_or(0) as usize;
                let base = *arg_start as usize;
                let n = *n_args as usize;
                if let Some(indexed) = b_call_coll_method.row_push {
                    if let Some(store) = self.instance_assoc_member(member) {
                        let args = self.vm_regs.as_slice()[base..base + n].to_vec();
                        self.vm_push_row(&store, indexed, args);
                    }
                    self.vm_regs[*dest as usize] = Value::zero(32);
                    return 1;
                }
                let fast_result =
                    if handle == 0 && *bare == 0 && Self::split_local_coll_marker(member).is_none()
                    {
                        Some(Value::zero(32))
                    } else {
                        let resolved_store: Option<String> =
                            if let Some(bare_name) = Self::split_local_coll_marker(member) {
                                Some(self.local_coll_store(bare_name))
                            } else if *bare != 0 {
                                self.instance_assoc_member(member)
                                    .or_else(|| Some(member.to_string()))
                            } else {
                                self.vm_collection_store(handle, member)
                            };
                        resolved_store.as_deref().and_then(|store| {
                            self.try_exec_coll_method_values(store, method, base, n)
                        })
                    };
                if let Some(res) = fast_result {
                    self.vm_regs[*dest as usize] = res;
                    self.vm_ret_coll = self.pending_ret_collection.take();
                    local_count += 1;
                } else {
                    // Value-const actuals + row-2 write-back temps (the
                    // builtin arms read/eval them through the ordinary
                    // expression paths — §7.10.1 queue append, §15.5.5
                    // event keys, string keys — all carried).
                    let callee_class = self
                        .heap
                        .get(handle)
                        .and_then(|i| i.as_ref().map(|inst| inst.class_name.to_string()));
                    let (mut args, mut temps) = (Vec::with_capacity(n), VmArgTemps::default());
                    match callee_class {
                        Some(cn) => {
                            let (a, t) = self.vm_args_with_writeback(&cn, method, handle, base, n);
                            args = a;
                            temps = t;
                        }
                        None => {
                            for i in 0..n {
                                let v = self
                                    .vm_regs
                                    .get(base + i)
                                    .cloned()
                                    .unwrap_or_else(|| Value::zero(32));
                                args.push(self.value_method_arg_expr(&v));
                            }
                        }
                    }
                    let result = if let Some(bare_name) = Self::split_local_coll_marker(member) {
                        let m: &str = &method;
                        let store = self.local_coll_store(bare_name);
                        match self.eval_builtin_method(&store, m, &args) {
                            Some(v) => v,
                            None if handle == 0 => Value::zero(32),
                            None => self.exec_method_call(handle, m, &args),
                        }
                    } else if handle == 0 && *bare == 0 {
                        Value::zero(32)
                    } else if *bare != 0 {
                        let m: &str = &method;
                        match self.instance_assoc_member(member) {
                            Some(scoped) => match self.eval_builtin_method(&scoped, m, &args) {
                                Some(v) => v,
                                None => self.exec_method_call(handle, m, &args),
                            },
                            None => match self.eval_builtin_method(member, m, &args) {
                                Some(v) => v,
                                None => self.exec_method_call(handle, m, &args),
                            },
                        }
                    } else {
                        let m: &str = &method;
                        match self.vm_collection_store(handle, member) {
                            Some(scoped) => match self.eval_builtin_method(&scoped, m, &args) {
                                Some(v) => v,
                                None => self.exec_method_call(handle, m, &args),
                            },
                            None => self.exec_method_call(handle, m, &args),
                        }
                    };
                    if temps.any() {
                        self.vm_drain_arg_temps(base, n, temps);
                    }
                    self.vm_regs[*dest as usize] = result;
                    self.vm_ret_coll = self.pending_ret_collection.take();
                    local_count += 1;
                }
            }
            // Step 9b-ii: element READ of a class member collection
            // (`q[i]`, `aa[k]`, `this.aa[k]`, `obj.aa[k]`) inside a
            // compiled method body. Mirrors the `expr_assoc_name` arm of
            // the interpreter's Index eval (the only earlier guard that
            // arm could take for these shapes is the `$` index reject,
            // which the compiler refuses to emit): resolve the store,
            // narrow the key (assoc_key_str), read `store[key]` with the
            // zero(32) missing-key default, NO width fit (the compiler
            // emitted Resize for the context width; `q[$]` is excluded
            // so dollar_bound is irrelevant).
            Insn::LoadCollElem(b_load_coll_elem) => {let (dest, handle_reg, member, idx_reg) = (&b_load_coll_elem.dest, &b_load_coll_elem.handle_reg, &b_load_coll_elem.member, &b_load_coll_elem.index_reg);
                if let Some(prefix)=&b_load_coll_elem.fixed_prefix{
                    let backing=member.strip_prefix("\0this:").and_then(|n|self.instance_assoc_member(n));
                    let elem=self.vm_fixed_cell_name(backing.as_deref().unwrap_or(member),prefix,*idx_reg);
                    self.vm_regs[*dest as usize]=elem.and_then(|key|self.sig_get(&key).cloned())
                        .or_else(||self.coll_missing_elem_value(member)).unwrap_or_else(||Value::new(32));
                    return 1;
                }
                let idx_val = self.vm_regs[*idx_reg as usize].clone();
                let store: Option<String> = if let Some(name) = member.strip_prefix("\0static:") {
                    Some(self.spec_static_coll_key(name).into_owned())
                } else if let Some(name) = member.strip_prefix("\0pkg:") {
                    Some(name.to_owned())
                }else if let Some(bare_name) =
                    Self::split_local_coll_marker(member)
                {
                    // Row 3: local collection — the interpreter's
                    // per-call `@name#id` store (innermost frame wins;
                    // a same-named `this` member is shadowed).
                    Some(self.local_coll_store(bare_name))
                } else if *handle_reg == 0 {
                    // Bare receiver: the collection is a member of
                    // `this` — the interpreter's own resolution chain
                    // (instance member, then static / param-bound
                    // special keys). A None here is unreachable for
                    // admitted shapes (the compile-side plan set is a
                    // subset); interpret as zero, like a null read.
                    self.instance_assoc_member(member)
                } else {
                    let handle = self.vm_regs[*handle_reg as usize].to_u64().unwrap_or(0) as usize;
                    // Dotted receiver: null handle reads zero, per the
                    // funnel's fall-through (`Value::zero(32)`).
                    if handle == 0 {
                        None
                    } else {
                        self.vm_collection_store(handle, member)
                    }
                };
                let value = match store {
                    Some(an) => {
                        if let Some(row) = b_load_coll_elem.row {
                            let i = self.vm_regs[row as usize].to_i64().unwrap_or(-1);
                            let base = format!("{an}[{i}]");
                            self.coll_elem_read(&base, &base, idx_val, 32)
                        } else if let Some((field, false)) = &b_load_coll_elem.projection {
                            let key = if self.is_associative_array(&an) {
                                self.assoc_key_from_val(&an, &idx_val)
                                    .map(|k| k.to_canon_string())
                            } else {
                                idx_val.to_index().map(|i| i.to_string())
                            };
                            key.and_then(|key| {
                                self.sig_get(&format!("{an}[{key}].{field}")).cloned()
                            })
                            .unwrap_or_else(|| Value::zero(32))
                        } else if let Some((h, slot, ..)) = self.parse_class_seq_slot(&an) {
                            let idx = idx_val.to_i64().unwrap_or(-1);
                            if idx < 0 {
                                self.coll_missing_elem_value(&an)
                                    .unwrap_or_else(|| Value::zero(32))
                            } else if let Some(v) = self.heap[h]
                                .as_deref()
                                .and_then(|inst| inst.seq_coll(slot))
                                .and_then(|seq| seq.get(idx as usize))
                            {
                                v.clone()
                            } else {
                                self.coll_missing_elem_value(&an)
                                    .unwrap_or_else(|| Value::zero(32))
                            }
                        } else if self.is_associative_array(&an) {
                            self.coll_elem_read(&an, &an, idx_val, 32)
                        } else {
                            // §7.4.6: a fixed array's labels run over its
                            // declared range, which need not start at 0.
                            if let Some(label) = idx_val.to_index().filter(|&i| {
                                self.fixed_array_has_label(&an, i).unwrap_or_else(|| {
                                    i >= 0 && (i as u64) < self.get_queue_size(&an)
                                })
                            }) {
                                let elem = Self::name_with_key(&an, &label.to_string());
                                self.sig_get(&elem)
                                    .cloned()
                                    .unwrap_or_else(|| Value::zero(32))
                            } else {
                                self.coll_missing_elem_value(&an)
                                    .unwrap_or_else(|| Value::zero(32))
                            }
                        }
                    }
                    None => Value::zero(32),
                };
                let value = if let Some((field, true)) = &b_load_coll_elem.projection {
                    self.this_stack
                        .last()
                        .copied()
                        .flatten()
                        .and_then(|h| self.packed_collection_layout(h, member.to_string()))
                        .and_then(|su| {
                            self.packed_agg_layout(&su)
                                .0
                                .into_iter()
                                .find(|(n, ..)| n == field.as_ref())
                        })
                        .map(|(_, off, w)| {
                            oob_range_select(&value, (off + w - 1) as i64, off as i64)
                        })
                        .unwrap_or_else(|| Value::zero(32))
                } else {
                    value
                };
                self.vm_regs[*dest as usize] = value;
                local_count += 1;
            }
            // Element WRITE counterpart. Mirrors the `expr_assoc_name`
            // arm of `assign_value_index` (51285): queue/dynamic-array
            // append growth, §10.7 width fit off the live store, exact
            // changed-detect insert, touch_queue on change — then the
            // same waiter notify `assign_value` would run (the AST path
            // reaches that check through the `assign_value` wrapper;
            // a synthetic name-only lvalue walks exactly like the real
            // one because the name collectors never inspect indexes).
            Insn::NbaMember(src, lhs) => {
                let val = self.vm_regs[*src as usize].clone();
                self.exec_nba_value_assign(lhs, lhs, val, None, None, false);
                local_count += 1;
            }
            Insn::StoreCollElem(b_store_coll_elem) => {let (handle_reg, member, idx_reg, val_reg) = (&b_store_coll_elem.handle_reg, &b_store_coll_elem.member, &b_store_coll_elem.index_reg, &b_store_coll_elem.value_reg);
                if let Some(prefix)=&b_store_coll_elem.fixed_prefix{
                    let backing=member.strip_prefix("\0this:").and_then(|n|self.instance_assoc_member(n));
                    let root=backing.as_deref().unwrap_or(member);
                    let elem=self.vm_fixed_cell_name(root,prefix,*idx_reg);
                    let value=self.vm_regs[*val_reg as usize].clone();
                    if let Some(key)=elem && let Some(v)=if backing.is_some(){Some(self.fit_coll_store_elem(root,value))}else{self.fit_static_class_array_elem(root,&key,&value)}
                        && self.sig_get(&key)!=Some(&v){
                        self.sig_insert(key.clone(),v);
                        self.mark_dirty(&key);
                        self.touch_queue(root);
                        self.settle_after_proc_write();
                    }
                    return 1;
                }
                let idx_val = self.vm_regs[*idx_reg as usize].clone();
                let mut val = self.vm_regs[*val_reg as usize].clone();
                if let Some(p) = &b_store_coll_elem.packed {
                    // §11.5.1: an unknown select never writes the element.
                    let Some(k) = self.vm_regs[p.select as usize].to_index() else { return 1 };
                    let mut merged = self.vm_regs[p.original as usize].clone();
                    let bits = p.stride as usize;
                    let rhs = val.resize_for_assign(p.stride * p.count);
                    let mut changed = false;
                    for i in 0..p.count as i64 {
                        let step = if p.left >= p.right { i } else { p.count as i64 - 1 - i };
                        let delta = if p.down { step - (p.count as i64 - 1) } else { step };
                        let Some(label) = k.checked_add(delta) else { continue };
                        if label < p.left.min(p.right) || label > p.left.max(p.right) { continue; }
                        let offset = label.abs_diff(p.right) as usize * bits;
                        merged.copy_bits_from(offset, &rhs, i as usize * bits, bits);
                        changed = true;
                    }
                    if !changed {
                        return 1;
                    }
                    val = merged;
                }
                let store: Option<String> = if let Some(name) = member.strip_prefix("\0pkg:") {
                    Some(name.to_owned())
                }else if let Some(bare_name) =
                    Self::split_local_coll_marker(member)
                {
                    // Row 3: local collection — the interpreter's
                    // per-call `@name#id` store (innermost frame wins;
                    // a same-named `this` member is shadowed).
                    Some(self.local_coll_store(bare_name))
                } else if *handle_reg == 0 {
                    self.instance_assoc_member(member)
                } else {
                    let handle = self.vm_regs[*handle_reg as usize].to_u64().unwrap_or(0) as usize;
                    if handle == 0 {
                        // Null-receiver store: the AST funnel's write
                        // resolves no store and drops silently.
                        None
                    } else {
                        self.vm_collection_store(handle, member)
                    }
                };
                if let Some(an) = store {
                    let is_assoc = self.is_associative_array(&an);
                    if is_assoc {
                        let Some(key) = self.assoc_key_from_packed_val(&an, &idx_val) else {
                            self.warn_invalid_assoc_index(&an);
                            return 1;
                        };
                        let fitted = self.fit_assoc_elem_val(&an, val);
                        let changed = self.assoc_set_scalar(&an, key, fitted);
                        if changed {
                            self.touch_queue(&an);
                            if !self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty() {
                                let lhs = Expression::new(
                                    ExprKind::Ident(Box::new(HierarchicalIdentifier {
                                        root: None,
                                        module_scoped: false,
                                        path: vec![HierPathSegment {
                                            name: crate::ast::Identifier {
                                                name: member.to_string(),
                                                span: crate::ast::Span::dummy(),
                                            },
                                            selects: Vec::new(),
                                            scoped: false,
                                        }],
                                        span: crate::ast::Span::dummy(),
                                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                                        bound: crate::ast::binding::Bound::UNSET,
                                    })),
                                    crate::ast::Span::dummy(),
                                );
                                self.check_condition_waiters_for_write(&lhs);
                            }
                        }
                        return 1;
                    }
                    if let Some((h, slot, elem_width, ..)) = self.parse_class_seq_slot(&an) {
                        let Some(idx_i) = self.prepare_sequence_write(&an, &idx_val) else {
                            return 1;
                        };
                        let mut fitted = match self.assoc_elem_width(&an) {
                            Some(w) if w != val.width && !val.is_real => val.resize_for_assign(w),
                            _ => val.clone(),
                        };
                        fitted = self.fit_coll_store_elem(&an, fitted);
                        if !fitted.is_real && !fitted.is_signed && self.signed_class_coll(&an) {
                            fitted = self.fit_signed_class_coll_elem(&an, fitted);
                        }
                        let mut changed = false;
                        if idx_i >= 0
                            && let Some(inst) = self.heap[h].as_deref_mut()
                        {
                            let i = idx_i as usize;
                            let seq = inst.seq_coll_or_default(slot);
                            if i < seq.len() {
                                changed = seq[i] != fitted;
                                seq[i] = fitted;
                            } else {
                                if i > seq.len() {
                                    seq.resize(i, Value::zero(elem_width.max(1)));
                                }
                                seq.push_back(fitted);
                                changed = true;
                            }
                        }
                        if changed {
                            self.touch_queue(&an);
                            if !self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty() {
                                let lhs = Expression::new(
                                    ExprKind::Ident(Box::new(HierarchicalIdentifier {
                                        root: None,
                                        module_scoped: false,
                                        path: vec![HierPathSegment {
                                            name: crate::ast::Identifier {
                                                name: member.to_string(),
                                                span: crate::ast::Span::dummy(),
                                            },
                                            selects: Vec::new(),
                                            scoped: false,
                                        }],
                                        span: crate::ast::Span::dummy(),
                                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                                        bound: crate::ast::binding::Bound::UNSET,
                                    })),
                                    crate::ast::Span::dummy(),
                                );
                                self.check_condition_waiters_for_write(&lhs);
                            }
                        }
                        return 1;
                    }
                    // §7.4.6: a write with an invalid index, or outside a
                    // fixed array's declared range, is ignored.
                    let Some(label) = idx_val.to_index() else {
                        return 1;
                    };
                    let writable = match self.fixed_array_has_label(&an, label) {
                        Some(in_range) => in_range,
                        None => self.prepare_sequence_write(&an, &idx_val).is_some(),
                    };
                    if !writable {
                        return 1;
                    }
                    // class-perf: pre-sized manual renderer, as in `LoadCollElem`.
                    let elem_name = Self::name_with_key(&an, &label.to_string());
                    // §10.7: fit to the DECLARED element width when one
                    // was recorded; otherwise store as-is.
                    let mut fitted = match self.assoc_elem_width(&an) {
                        Some(w) if w != val.width && !val.is_real => val.resize_for_assign(w),
                        _ => val.clone(),
                    };
                    // §7.10/§10.7: a queue or dynamic-array element takes
                    // the element type (an `int unsigned` element of -1
                    // is 2**32-1).
                    fitted = self.fit_coll_store_elem(&an, fitted);
                    if !fitted.is_real && !fitted.is_signed && self.signed_class_coll(&an) {
                        fitted = self.fit_signed_class_coll_elem(&an, fitted);
                    }
                    let changed = self.sig_get(&elem_name) != Some(&fitted);
                    self.sig_insert(elem_name, fitted);
                    if changed {
                        self.touch_queue(&an);
                        // Waiter notify, as `assign_value` does for the
                        // AST path. The synthetic lvalue is name-only —
                        // the target-name collectors ignore indexes.
                        if !self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty() {
                            let lhs = Expression::new(
                                ExprKind::Ident(Box::new(HierarchicalIdentifier {
                                    root: None,
                                    module_scoped: false,
                                    path: vec![HierPathSegment {
                                        name: crate::ast::Identifier {
                                            name: member.to_string(),
                                            span: crate::ast::Span::dummy(),
                                        },
                                        selects: Vec::new(),
                                        scoped: false,
                                    }],
                                    span: crate::ast::Span::dummy(),
                                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                                    bound: crate::ast::binding::Bound::UNSET,
                                })),
                                crate::ast::Span::dummy(),
                            );
                            self.check_condition_waiters_for_write(&lhs);
                        }
                        // The AST statement route settles the comb
                        // layer after every blocking element write
                        // (`exec_stmt_blocking_assign` →
                        // `settle_after_proc_write`), even when the
                        // value did not change. Here the settle runs
                        // only on a change: with no cell changed it is
                        // a pure recompute (no observable effect), and
                        // skipping it avoids paying a full comb pass
                        // for same-value stores.
                        self.settle_after_proc_write();
                    }
                }
                local_count += 1;
            }
            // class-perf Step 9c: `$cast(dest, src)` — the runtime
            // compatibility check runs the interpreter's own
            // `cast_type_ok` on the carried dest AST (the type overlays
            // it reads are LIVE during compiled exec: formals and the
            // return cell were recorded by the binding loop, top-level
            // body decls are pre-recorded at method entry). Assignment
            // routes mirror the AST funnel: Reg = the frame arm's fit
            // into the VM register; Member = StoreClassMember semantics
            // (fit_class_prop + heap); Scope = `assign_value` on the
            // carried AST. The §8.16 task form (stmt_form) prints the
            // same runtime error on failure that the statement
            // interpreter does; the function form is silent.
            Insn::Cast(b_cast) => {let (ci, out, src_reg) = (&b_cast.insn, &b_cast.dest, &b_cast.src);
                let (dest, dest_expr, stmt_form) = (&ci.dest, &ci.expr, ci.stmt_form);
                let src_ref = &self.vm_regs[*src_reg as usize];
                let h = if !src_ref.is_real {
                    src_ref.to_u64().unwrap_or(0) as usize
                } else {
                    0
                };
                let ok = if h != 0 {
                    let mut cached = ci.cached_dest_meta.get();
                    if cached == 0 || ci.cached_gen.get() != self.type_tables_gen {
                        cached = u32::MAX;
                        let dest_cls: Option<std::borrow::Cow<'_, str>> =
                            if let Some(dc) = ci.decl_class.as_deref() {
                                Some(std::borrow::Cow::Borrowed(dc))
                            } else if matches!(dest, CastDest::Reg(_))
                                && self.current_spec.is_none()
                                && self
                                    .vm_light_class
                                    .as_deref()
                                    .or_else(|| {
                                        self.class_context_stack
                                            .last()
                                            .and_then(|c| c.as_ref())
                                    })
                                    .and_then(|cc| self.resolve_class_meta_id(cc.as_str()))
                                    .is_some_and(|id| {
                                        let (hp, dep) = self.class_meta_flags(id);
                                        !hp && !dep
                                    })
                            {
                                self.cast_dest_declared_type(dest_expr)
                                    .map(std::borrow::Cow::Owned)
                            } else {
                                None
                            };
                        if let Some(dc) = dest_cls.as_deref()
                            && !dc.contains('#')
                            && !self.dep_typedefs.contains(dc)
                            && !self.is_current_class_type_param(dc)
                            && matches!(&dest_expr.kind, ExprKind::Ident(hh) if hh.path.len() == 1 && self.enum_receiver_type(dest_expr).is_none())
                            && let Some(sup_id) = self.resolve_class_meta_id(dc)
                        {
                            let (has_params, is_dep) = self.class_meta_flags(sup_id);
                            if !has_params && !is_dep && !self.typedef_unroll(dc).contains('#') {
                                cached = sup_id + 1;
                            }
                        }
                        ci.cached_dest_meta.set(cached);
                        ci.cached_gen.set(self.type_tables_gen);
                    }
                    if cached != u32::MAX
                        && let Some(sub_id) = self
                            .heap
                            .get(h)
                            .and_then(|o| o.as_ref())
                            .and_then(|inst| self.instance_meta_id(inst))
                    {
                        let fast_ok = self.class_meta.borrow().is_a_ids(sub_id, cached - 1);
                        #[cfg(debug_assertions)]
                        {
                            let src_v = self.vm_regs[*src_reg as usize].clone();
                            debug_assert_eq!(
                                fast_ok,
                                self.cast_type_ok_ex(
                                    dest_expr,
                                    Some(&ci.src_expr),
                                    &src_v,
                                    ci.decl_class.as_deref(),
                                    ci.src_decl_class.as_deref(),
                                )
                            );
                        }
                        fast_ok
                    } else {
                        let v = self.vm_regs[*src_reg as usize].clone();
                        self.cast_type_ok_ex(
                            dest_expr,
                            Some(&ci.src_expr),
                            &v,
                            ci.decl_class.as_deref(),
                            ci.src_decl_class.as_deref(),
                        )
                    }
                } else {
                    let v = self.vm_regs[*src_reg as usize].clone();
                    self.cast_type_ok_ex(
                        dest_expr,
                        Some(&ci.src_expr),
                        &v,
                        ci.decl_class.as_deref(),
                        ci.src_decl_class.as_deref(),
                    )
                };
                if ok {
                    let v = self.vm_regs[*src_reg as usize].clone();
                    match dest {
                        CastDest::Reg(r) => {
                            // Frame-arm fit (assign_value's local slot):
                            // resize against the slot's CURRENT
                            // width/realness, real→int conversion
                            // included — byte-identical to the AST
                            // path's frame write.
                            let r = *r as usize;
                            let (p_real, p_width, p_signed) = {
                                let p = &self.vm_regs[r];
                                (p.is_real, p.width, p.is_signed)
                            };
                            let fitted = if p_real && !v.is_real {
                                Value::from_f64(v.to_f64())
                            } else if !p_real && !v.is_real && p_width > 0 && v.width != p_width {
                                v.resize(p_width)
                            } else if !p_real && v.is_real {
                                let mut f = Self::real_to_int(v.to_f64(), p_width.max(1));
                                f.is_signed = p_signed;
                                f
                            } else {
                                v
                            };
                            self.vm_regs[r] = fitted;
                        }
                        CastDest::Member(hreg, field) => {
                            let h = self.vm_regs[*hreg as usize].to_u64().unwrap_or(0) as usize;
                            let fitted = self.fit_class_prop(h, field, &v);
                            if let Some(o) = self.heap.get_mut(h).and_then(|o| o.as_mut()) {
                                o.write_prop(field.as_ref(), fitted);
                            }
                        }
                        CastDest::Scope => {
                            self.assign_value(dest_expr, &v);
                        }
                    }
                } else if stmt_form {
                    let m = format!(
                        "[xezim][error] $cast: source object is not \
                         assignment-compatible with the destination (t={})",
                        self.time
                    );
                    self.record_output(m.clone());
                    self.stdout_writeln(&m);
                }
                self.vm_regs[*out as usize] = if ok {
                    Value::from_u64(1, 32)
                } else {
                    Value::zero(32)
                };
                local_count += 1;
            }
            // class-perf Step 9d: materialize the iteration keys of a
            // member collection for a compiled foreach — the same store
            // resolution as LoadCollElem (bare → `instance_assoc_member`,
            // dotted → `handle_collection_name`, null receiver → no
            // store), then the interpreter's OWN key walk: `array_iter_keys`
            // (dense `.size` range for queue/dynamic, sparse first-key-seg
            // scan for assoc, string vs numeric §7.9 ordering) and
            // `assoc_index_width_for` (§7.8.2 key width/signedness). Each
            // key's loop-var Value is precomputed with the sync foreach
            // arm's exact conversion so ForeachNext can only move it.
            Insn::ForeachKeys(b_foreach_keys) => {let (slot, handle_reg, member) = (&b_foreach_keys.slot, &b_foreach_keys.handle_reg, &b_foreach_keys.member);
                let store: Option<String> = if let Some(name)=member.strip_prefix("\0static:") {
                    Some(self.spec_static_coll_key(name).into_owned())
                } else if let Some(name)=member.strip_prefix("\0pkg:") {Some(name.to_owned())} else if let Some(bare_name) =
                    Self::split_local_coll_marker(member)
                {
                    // Row 3: local collection — the interpreter's
                    // per-call `@name#id` store (innermost frame wins;
                    // a same-named `this` member is shadowed).
                    Some(self.local_coll_store(bare_name))
                } else if *handle_reg == 0 {
                    self.instance_assoc_member(member)
                } else {
                    let handle = self.vm_regs[*handle_reg as usize].to_u64().unwrap_or(0) as usize;
                    if handle == 0 {
                        // Null receiver: no store → no keys → zero
                        // iterations, matching the interpreter's
                        // expr_assoc_name fall-through.
                        None
                    } else {
                        self.vm_collection_store(handle, member)
                    }
                };
                let axis = b_foreach_keys.row;
                let fixed = if let Some(name) = member.strip_prefix("\0fixed:") {
                    self.instance_assoc_member(name)
                        .and_then(|key| self.static_class_array_dims(&key))
                        .and_then(|dims| dims.get(usize::from(axis.is_some())).copied())
                } else if axis.is_some() {
                    store
                        .as_ref()
                        .and_then(|key| self.coll_fixed_row_dims(key))
                        .map(|(dims, desc)| {
                            let (lo, hi) = dims[0];
                            if desc[0] { (hi, lo) } else { (lo, hi) }
                        })
                } else {
                    None
                };
                let (keys,is_str,kw,ks_sign)=if let Some((l,r))=fixed {
                    let mut keys:Vec<_>=(l.min(r)..=l.max(r)).map(|i|i.to_string()).collect();
                    if l>r {keys.reverse()}
                    (keys,false,32,true)
                } else {match store {
                    Some(mut an) => {
                        // §12.7.3: each dynamic row has its own bounds.
                        if let Some(row) = axis {
                            let index = self.vm_regs[row as usize].to_i64().unwrap_or(-1);
                            an = format!("{an}[{index}]");
                        }
                        let (mut ks, is_str) = self.array_iter_keys(&an);
                        // §12.7.3: fixed slots are enumerated numerically.
                        // A descending declaration visits its left bound first.
                        if self.is_descending_array(&an) && !self.is_associative_array(&an) {
                            ks.reverse();
                        }
                        let (kw, ks_sign) = self.foreach_key_type(&an);
                        (ks, is_str, kw, ks_sign)
                    }
                    None => (Vec::new(), false, 32, false),
                }};
                // Precompute each iteration's loop-var Value exactly as
                // the sync foreach arm does (string → from_string;
                // else signed parse at the declared key width).
                let vals: Vec<Value> = keys
                    .iter()
                    .map(|key| {
                        if is_str {
                            Self::name_key_value(key)
                        } else {
                            let mut v = Value::from_u64(key.parse::<i64>().unwrap_or(0) as u64, kw);
                            v.is_signed = ks_sign;
                            v
                        }
                    })
                    .collect();
                let s = *slot as usize;
                if s >= self.foreach_arena.len() {
                    self.foreach_arena.resize(s + 1, (Vec::new(), 0));
                }
                self.foreach_arena[s] = (vals, 0);
                local_count += 1;
            }
            Insn::ConcatMemberQueues(data) => {
                let (target, members) = data.as_ref();
                let dst = self.local_coll_store(&target.0);
                let mut total = 0usize;
                let mut sources = Vec::with_capacity(members.len());
                for member in members {
                    if let Some(src) = self.instance_assoc_member(&member.0) {
                        let n = self.get_queue_size(&src);
                        total = total.saturating_add(n as usize);
                        sources.push((src, n));
                    }
                }
                let limit = self.bounded_write_len(&dst, total) as u64;
                let mut written = 0;
                for (src, n) in sources {
                    for i in 0..n.min(limit - written) {
                        self.queue_copy_elem(&src, i, &dst, written);
                        written += 1;
                    }
                }
                self.set_queue_size(&dst, written);
                self.settle_after_proc_write();
                local_count += 1;
            }
            Insn::TriggerMember(name, nonblocking) => {
                if let Some(key) = self.resolve_this_event_field(&name.0) {
                    if *nonblocking {
                        self.pending_nba_instance_triggers.push(key);
                    } else {
                        self.fire_instance_event(key);
                    }
                }
                local_count += 1;
            }
            Insn::CopyLocalQueue(names) => {
                let src = self.local_coll_store(&names.1);
                if let Some(dst) = self.instance_assoc_member(&names.0) {
                    self.copy_whole_queue(&dst, &src);
                    self.settle_after_proc_write();
                }
                local_count += 1;
            }
            // class-perf collection-return: materialize the returned literal
            // into the reserved interpreter snapshot store and hand it
            // through `pending_ret_collection`, byte-identical to the AST
            // path's `populate_queue_from_init(RET_SNAP, e)` + hand-off.
            Insn::RetCollection(arg_start, n) => {
                const RET_SNAP: &str = "__xz_ret_coll__";
                let base = *arg_start as usize;
                let n = *n as usize;
                // Fast channel: capture the flat element values straight out
                // of the callee registers so AssignPendingColl can copy them
                // into a local queue without the signal-snapshot round trip.
                let mut vals = Vec::with_capacity(n);
                for r in base..base + n {
                    vals.push(
                        self.vm_regs
                            .get(r)
                            .cloned()
                            .unwrap_or_else(|| Value::zero(32)),
                    );
                }
                self.vm_ret_vals = Some(vals);
                // Defer the string-keyed `__xz_ret_coll__[i]` snapshot: it is
                // only ever materialized on the destination path that cannot
                // consume the flat `vm_ret_vals` fast channel (see
                // `assign_pending_ret_collection`), so writing the signal cells
                // + width rows + `.size` here, before we know the destination
                // resolves to a writable base, is wasted on every hot
                // collection-return call.
                self.pending_ret_collection = Some(RET_SNAP.to_string());
                local_count += 1;
            }
            // §13.4 `q = f(..)` into a bare local collection: the tail of the
            // interpreter's blocking assign after a call RHS. The collection
            // the call handed back is copied whole into `q`; with none (a
            // plain value return) the call's result is assigned instead.
            Insn::AssignPendingColl(b_assign_pending_coll) => {let (key, val) = (&b_assign_pending_coll.key, &b_assign_pending_coll.src);
                let bare = Self::split_local_coll_marker(key).unwrap_or(key);
                let span = crate::ast::Span::dummy();
                let lv = Self::hier_ident_expr(Self::iface_path_segs(bare, span), span);
                // Fast path: a compiled `RetCollection` stashed the flat
                // element values. Write them straight onto the resolved
                // destination (element cells + size) without materializing the
                // `__xz_ret_coll__` signal snapshot or the per-element reads
                // in `copy_whole_queue` (which scans the class table and
                // rebuilds formatted keys per element). The destination is
                // resolved by the exact helper `assign_pending_ret_collection`
                // uses, so when it cannot resolve a writable base we fall back
                // to the historic path, byte-identical.
                let resolved_dst = self.pending_coll_dst(&lv);
                if let Some(vals) = self.vm_ret_vals.take() {
                    self.pending_ret_collection = self.vm_ret_coll.take();
                    match resolved_dst {
                        Some(dst) => {
                            // Consumed: no by-name reader may see it again.
                            self.pending_ret_collection = None;
                            for (i, v) in vals.iter().enumerate() {
                                self.set_signal_value_by_name(&format!("{dst}[{i}]"), v.clone());
                            }
                            self.set_queue_size(&dst, vals.len() as u64);
                            self.settle_after_proc_write();
                        }
                        None => {
                            // Destination not resolvable to a writable base:
                            // put the values back on the fast channel and take
                            // the historic snapshot path (which also settles
                            // internally when it copies).
                            self.vm_ret_vals = Some(vals);
                            if !self.assign_pending_ret_collection(&lv) {
                                let v = self.vm_regs[*val as usize].clone();
                                self.assign_value(&lv, &v);
                                self.settle_after_proc_write();
                            }
                        }
                    }
                    local_count += 1;
                } else {
                    self.pending_ret_collection = self.vm_ret_coll.take();
                    if !self.assign_pending_ret_collection(&lv) {
                        let v = self.vm_regs[*val as usize].clone();
                        self.assign_value(&lv, &v);
                        self.settle_after_proc_write();
                    }
                    local_count += 1;
                }
            }
            _ => unreachable!("unexpected opcode in class executor"),
        }
        local_count
    }

    /// Core bytecode VM loop.
    #[inline]
    pub(super) fn exec_insns(&mut self, insns: &[super::bytecode::Insn]) {
        use super::bytecode::{
            BlockingAssignDelayedData, BlockingAssignDelayedSliceRegData, BlockingAssignRangeData, Insn,
        };

        // Process-FSM resume point; 0 (the ordinary case) unless
        // `run_proc_fsm` set it just before this call.
        let mut pc: usize = std::mem::take(&mut self.fsm_start_pc) as usize;
        let len = insns.len();
        let mut local_count: u64 = 0;
        // XEZIM_OPCODE_CENSUS: dynamic opcode + adjacent-pair counts. Both
        // this flag and the SoA-read table length are hoisted into locals:
        // neither can change while the loop runs, and re-loading them from
        // `self` on every instruction measurably inflates the hot path (it
        // cost ~2.5% of retired instructions on the c906 memcpy when read
        // per-iteration).
        // Compile-time gated: the per-instruction census costs a load+branch
        // on the VM's critical path (measured ~1% of the whole c906 run, for a
        // tool that is off by default), and `perf annotate` shows this loop is
        // a latency chain — discriminant load, jump-table index, indirect jump
        // — where an extra dependent test is not free even when perfectly
        // predicted. Build with `--features opcode-census` to get it back;
        // `XEZIM_OPCODE_CENSUS=1` then still selects it at run time.
        #[cfg(feature = "opcode-census")]
        let census_on = self.census_enabled;
        let soa_len = self.soa_read_ok.len();
        #[cfg(feature = "opcode-census")]
        let mut census_prev: usize = usize::MAX;
        while pc < len {
            local_count += 1;
            #[cfg(feature = "opcode-census")]
            if census_on {
                const NOP: usize = super::dispatch::NUM_OPCODES;
                if self.census_counts.is_empty() {
                    self.census_counts = vec![0u64; NOP];
                    self.census_pairs = vec![0u64; NOP * NOP];
                }
                let op = super::dispatch::Opcode::from_insn(&insns[pc]) as usize;
                self.census_counts[op] += 1;
                if census_prev < NOP {
                    self.census_pairs[census_prev * NOP + op] += 1;
                }
                census_prev = op;
            }
            match &insns[pc] {
                // Process-FSM wait points (roadmap 11-12): record the resume
                // pc + payload and stop executing; `run_proc_fsm` parks the
                // process. Never present in edge/comb blocks.
                Insn::WaitDelayReg(r) => {
                    let v = self.vm_regs[*r as usize].clone();
                    let t = self.fsm_delay_ticks(&v, self.fsm_precision_diff);
                    self.fsm_suspend = Some((pc as u32 + 1, FsmWait::Delay(t)));
                    break;
                }
                Insn::WaitEdge(ix) => {
                    self.fsm_suspend = Some((pc as u32 + 1, FsmWait::Edge(*ix)));
                    break;
                }
                Insn::CaseLut(b_case_lut1) => {let (d, src, lut) = (&b_case_lut1.dest, &b_case_lut1.base, b_case_lut1);
                    let sv = &self.vm_regs[*src as usize];
                    let hit = if sv.has_xz() {
                        None
                    } else {
                        sv.to_u64().and_then(|i| lut.table.get(i as usize))
                    };
                    let out = hit.unwrap_or(&lut.default).clone();
                    self.vm_regs[*d as usize] = out;
                }
                Insn::LoadConst(dest, val) => {
                    // Reuse vm_regs[dest]'s buffer via copy_from — no alloc.
                    self.vm_regs[*dest as usize].copy_from(val.as_ref());
                }
                Insn::LoadSignal(dest, sig_id) => {
                    let d = *dest as usize;
                    let s = *sig_id as usize;
                    // Prefetch the next LoadSignal's signal_table[s'] — for
                    // c910 with 465K signals × 32 B Value = 15 MB
                    // signal_table, the access pattern misses L3 often.
                    // Looking ahead one Insn gives the CPU's prefetcher a
                    // cycle of headstart on the next read.
                    #[cfg(target_arch = "x86_64")]
                    if pc + 1 < len {
                        match &insns[pc + 1] {
                            Insn::LoadSignal(_, s2) => {
                                let s2 = &(*s2 as usize);
                                let p = self.signal_table.as_ptr().wrapping_add(*s2);
                                unsafe {
                                    core::arch::x86_64::_mm_prefetch(
                                        p as *const i8,
                                        core::arch::x86_64::_MM_HINT_T0,
                                    );
                                }
                            }, Insn::LoadSignalSigned(_, s2) => {
                                let s2 = &(*s2 as usize);
                                let p = self.signal_table.as_ptr().wrapping_add(*s2);
                                unsafe {
                                    core::arch::x86_64::_mm_prefetch(
                                        p as *const i8,
                                        core::arch::x86_64::_MM_HINT_T0,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                    // SoA read fast path (XEZIM_INLINE_BITS=1): rebuild the
                    // Value from the 16-byte hot store instead of touching the
                    // 32-byte signal_table cell. soa_read_ok is empty when the
                    // store is off, so the default path is one bounds check.
                    if s < soa_len && self.soa_read_ok[s] {
                        let [v, x] = self.signal_inline_bits[s];
                        if self.soa_shadow {
                            let (cv, cx) = self.signal_table[s].raw_bits_fast();
                            if v != cv || x != cx {
                                eprintln!(
                                    "[SOA-SHADOW] LoadSignal mismatch sid={} inline=({:#x},{:#x}) table=({:#x},{:#x}) — aborting",
                                    s, v, x, cv, cx
                                );
                                self.abort_run();
                            }
                        }
                        let (w, sg) = (self.signal_widths[s], self.signal_signed[s]);
                        vm_store(&mut self.vm_regs[d], v, x, w, sg);
                    } else {
                        self.vm_regs[d].copy_from(&self.signal_table[s]);
                    }
                }
                Insn::LoadSignalSigned(dest, sig_id) => {
                    let d = *dest as usize;
                    let s = *sig_id as usize;
                    #[cfg(target_arch = "x86_64")]
                    if pc + 1 < len {
                        match &insns[pc + 1] {
                            Insn::LoadSignal(_, s2) => {
                                let s2 = &(*s2 as usize);
                                let p = self.signal_table.as_ptr().wrapping_add(*s2);
                                unsafe {
                                    core::arch::x86_64::_mm_prefetch(
                                        p as *const i8,
                                        core::arch::x86_64::_MM_HINT_T0,
                                    );
                                }
                            }, Insn::LoadSignalSigned(_, s2) => {
                                let s2 = &(*s2 as usize);
                                let p = self.signal_table.as_ptr().wrapping_add(*s2);
                                unsafe {
                                    core::arch::x86_64::_mm_prefetch(
                                        p as *const i8,
                                        core::arch::x86_64::_MM_HINT_T0,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                    if s < soa_len && self.soa_read_ok[s] {
                        let [v, x] = self.signal_inline_bits[s];
                        if self.soa_shadow {
                            let (cv, cx) = self.signal_table[s].raw_bits_fast();
                            if v != cv || x != cx {
                                eprintln!(
                                    "[SOA-SHADOW] LoadSignalSigned mismatch sid={} inline=({:#x},{:#x}) table=({:#x},{:#x}) — aborting",
                                    s, v, x, cv, cx
                                );
                                self.abort_run();
                            }
                        }
                        self.vm_regs[d] = Value::from_inline(v, x, self.signal_widths[s]);
                    } else {
                        self.vm_regs[d].copy_from(&self.signal_table[s]);
                    }
                    self.vm_regs[d].is_signed = true;
                }
                Insn::LoadProcessLocal(b_load_process_local2) => {let (dest, name) = (&b_load_process_local2.dest, &b_load_process_local2.name);
                    let value = self
                        .local_stack
                        .last()
                        .and_then(|frame| frame.get(name.as_ref()))
                        .cloned()
                        .unwrap_or_else(|| Value::new(1));
                    self.vm_regs[*dest as usize] = value;
                }
                // §6.21: a process block's static variable lives in the
                // interpreter's cell of its name; the compiled block works on
                // a register between these two.
                Insn::LoadStaticLocal(dest, cell) => {
                    let value = self.sig_get(cell.0.as_ref())
                        .cloned()
                        .unwrap_or_else(|| cell.1.clone());
                    self.vm_regs[*dest as usize] = value;
                }
                Insn::StoreStaticLocal(b_store_static_local) => {let (name, src) = (&b_store_static_local.name, &b_store_static_local.src);
                    let value = self.vm_regs[*src as usize].clone();
                    match self.sig_get_mut(name.as_ref()) {
                        Some(slot) => *slot = value,
                        None => {
                            self.sig_insert(name.to_string(), value);
                        }
                    }
                }
                // §6.21: a subroutine's static local lives in the cell the
                // interpreter keys by class, specialization and subroutine
                // (`static_local_storage_key`), shared by every call.
                Insn::MethodStaticUnset(d) => {
                    let unset = self
                        .static_local_storage_key(&d.name)
                        .is_none_or(|key| !self.static_local_vars.contains_key(&key));
                    self.vm_regs[d.dest as usize] = Value::from_u64(unset as u64, 1);
                }
                Insn::LoadMethodStatic(d) => {
                    if let Some(value) = self
                        .static_local_storage_key(&d.name)
                        .and_then(|key| self.static_local_vars.get(&key))
                    {
                        self.vm_regs[d.dest as usize] = value.clone();
                    }
                }
                Insn::StoreMethodStatic(d) => {
                    let value = self.vm_regs[d.src as usize].clone();
                    if let Some(key) = self.static_local_storage_key(&d.name) {
                        self.static_local_vars.insert(key, value.clone());
                    }
                    if let Some(frame) = self.local_stack.last_mut() {
                        frame.make_mut().insert(d.name.to_string(), value);
                    }
                }
                Insn::InsideEq(d, a, b) => {
                    self.vm_regs[*d as usize] = Self::inside_values_equal(
                        &self.vm_regs[*a as usize],
                        &self.vm_regs[*b as usize],
                    );
                }
                Insn::ClassParameter(dest, name) => {
                    use super::bytecode::ParameterRead;
                    self.vm_regs[*dest as usize] = match name.as_ref() {
                        ParameterRead::Scalar(n) => self.scoped_param_value(n),
                        ParameterRead::Field(m) => {
                            self.class_param_struct_member(&m.expr, &m.member)
                        }
                    }
                    .unwrap_or_else(|| Value::new(32));
                }
                Insn::FlushChannels(fd) => {
                    let raw = fd.and_then(|r| self.vm_regs[r as usize].to_i64()).unwrap_or(0);
                    self.flush_channels(raw as i32);
                }
                Insn::Urandom(dest) => {
                    let sample = self.rng_u32();
                    self.vm_regs[*dest as usize] = Value::from_u64(u64::from(sample), 32);
                }
                Insn::DynamicBits(dest, expr) => {
                    let ExprKind::SystemCall(call) = &expr.kind else {
                        unreachable!()
                    };
                    let mut v = if let Some(bits) = self.special_bits_operand(&call.args[0], false)
                    {
                        Value::from_u64(bits, 32)
                    } else {
                        self.prof_fallback_insns += 1;
                        self.eval_expr(expr)
                    };
                    v.is_signed = true;
                    self.vm_regs[*dest as usize] = v;
                }
                Insn::AppendStruct(h, n, prop) => {
                    let handle = self.vm_regs[*h as usize].to_u64().unwrap_or(0) as usize;
                    let mut idx = u64::MAX;
                    if let Some(store) = self.vm_collection_store(handle, &prop.0) {
                        let size = self.get_queue_size(&store);
                        if self
                            .queue_max_size_for(&store)
                            .is_none_or(|max| size < u64::from(max))
                        {
                            self.set_queue_size(&store, size + 1);
                            self.touch_queue(&store);
                            idx = size;
                        }
                    }
                    self.vm_regs[*n as usize] = Value::from_u64(idx, 64);
                }
                Insn::NewSequence(h, n, prop) => {
                    let handle = self.vm_regs[*h as usize].to_u64().unwrap_or(0) as usize;
                    let store = if let Some(local) = Self::split_local_coll_marker(&prop.0) {
                        Some(self.local_coll_store(local))
                    } else {
                        self.instance_assoc_member(&prop.0)
                            .or_else(|| self.vm_collection_store(handle, &prop.0))
                    };
                    if let Some(store) = store {
                        let size = self.vm_regs[*n as usize].clone();
                        self.fill_sized_new_value(&store, size, None);
                        self.settle_after_proc_write();
                    }
                }
                Insn::BitQuery(dest, src, unknown) => {
                    let value = &self.vm_regs[*src as usize];
                    if *unknown {
                        self.vm_regs[*dest as usize] = Value::from_u64(value.has_xz() as u64, 1);
                    } else {
                        let count = (0..value.width as usize)
                            .filter(|&i| value.get_bit(i) == super::value::LogicBit::One)
                            .count();
                        let mut value = Value::from_u64(count as u64, 32);
                        value.is_signed = true;
                        self.vm_regs[*dest as usize] = value;
                    }
                }
                Insn::LoadVifSignal(read) => {
                    let owner = self.vm_regs[read.owner as usize].to_u64().unwrap_or(0) as usize;
                    let value = if let Some(value) = self.vm_vif_read(owner, read) {
                        value
                    } else {
                        self.prof_fallback_insns += 1;
                        if let super::bytecode::VifAccess::Store(src, _) = read.access {
                            let val = self.vm_regs[src as usize].clone();
                            let at = self.fb_frame_push(&read.locals);
                            self.assign_value(&read.expr, &val);
                            self.fb_frame_pop(&read.locals, at);
                            Value::zero(1)
                        } else if read.locals.is_empty() {
                            self.eval_expr_ctx(&read.expr, read.width)
                        } else {
                            self.fb_eval_expr_with_locals(&read.locals, &read.expr, read.width)
                        }
                    };
                    self.vm_regs[read.dest as usize] = value;
                    if self.finished {
                        break;
                    }
                }
                Insn::LoadProcessStatus(dest, handle) => {
                    let hreg = *handle as usize;
                    let h = self.vm_regs[hreg].to_u64().unwrap_or(0);
                    // A null (or non-process) handle reads like the
                    // interpreter's `p.status` on it: the 32-bit zero of a
                    // member read through a null handle, not RUNNING.
                    let st =
                        Self::proc_handle_to_pid(h).map_or(0, |pid| self.proc_status(pid) as u64);
                    self.vm_regs[*dest as usize] = Value::from_u64(st, 32);
                }
                // class-perf tier-1 opcodes: read/write an object member off
                // the heap, addressed by a register-held handle. `this` is
                // held in the `this_handle` VM register slot that the method-
                // body prologue seeds. Missing object / missing member yield
                // a zero value and a no-op drop write respectively.
                Insn::LoadClassMember(b_load_class_member) => {let (dest, handle, mref) = (&b_load_class_member.reg0, &b_load_class_member.reg1, &b_load_class_member.r#ref);
                    let hreg = *handle as usize;
                    let h = self.vm_regs[hreg].to_u64().unwrap_or(0) as usize;
                    if h == 0 && self.null_this_property_fault(0, mref.field.as_ref()) {
                        self.vm_regs[*dest as usize] = Value::new(32);
                        break;
                    }
                    let value = if let Some(cell) = &b_load_class_member.cell {
                        self.vm_struct_cell(h, mref, cell, false)
                            .map(|r| self.read_class_agg(&r))
                            .unwrap_or_else(|| Value::new(mref.agg_width.unwrap_or(1)))
                    } else if let Some(w) = mref.agg_width {
                            // An UNPACKED-STRUCT instance-property member
                            // cell (`p.<member>` in the unslotted side map).
                            // Mirrors the interpreter's
                            // `ClassAggRef::Unpacked` read: the absent-cell
                            // default is `Value::zero(w.max(1))`, not
                            // `Value::zero(1)`.
                            self.heap
                                .get(h)
                                .and_then(|o| o.as_ref())
                                .and_then(|inst| inst.get_unslotted_prop(mref.field.as_ref()))
                                .cloned()
                                .unwrap_or_else(|| Value::zero(w.max(1)))
                        } else if mref.lexical_class.is_some() {
                        // A shadowed member of the method's lexical class
                        // resolves at runtime against the object's leaf class
                        // (§8.14): the copy `base` declares when a descendant
                        // re-declares it (key `base::m`), else bare `m`. The
                        // interpreter applies the identical
                        // `shadowed_prop_key_in` rule. The slot hint points at
                        // the compile-class layout, which may differ from the
                        // resolved key's slot, so read un-hinted.
                        let key = self.member_resolved_key(mref, h);
                        self.heap
                            .get(h)
                            .and_then(|o| o.as_ref())
                            .and_then(|inst| inst.read_prop(&key))
                            .cloned()
                            .unwrap_or_else(|| Value::zero(1))
                    } else {
                        self.heap
                            .get(h)
                            .and_then(|o| o.as_ref())
                            .and_then(|inst| {
                                inst.read_prop_hinted(mref.field.as_ref(), mref.slot_hint)
                            })
                            .cloned()
                            .unwrap_or_else(|| Value::zero(1))
                    };
                    self.vm_regs[*dest as usize] = value;
                }
                Insn::StoreClassMember(b_store_class_member) => {let (handle, value, mref) = (&b_store_class_member.reg0, &b_store_class_member.reg1, &b_store_class_member.r#ref);
                    let hreg = *handle as usize;
                    let h = self.vm_regs[hreg].to_u64().unwrap_or(0) as usize;
                    if h == 0 && self.null_this_property_fault(0, mref.field.as_ref()) {
                        break;
                    }
                    if let Some(cell) = &b_store_class_member.cell {
                        if let Some(r) = self.vm_struct_cell(h, mref, cell, true) {
                            let val = self.vm_regs[*value as usize].clone();
                            self.write_class_agg(&r, &val);
                            if !self.condition_waiters.is_empty()
                                || !self.cg_member_waiters.is_empty()
                            {
                                self.check_condition_waiters_for_member_write(&mref.field);
                            }
                        }
                        pc += 1;
                        continue;
                    }
                    // A shadowed member of the method's lexical class
                    // resolves at runtime against the object's leaf class,
                    // exactly as the load path does (un-hinted: the resolved
                    // key's slot may differ from the compile-class hint).
                    let key = if mref.lexical_class.is_some() {
                        Some(self.member_resolved_key(mref, h))
                    } else {
                        None
                    };
                    if let Some(w) = mref.agg_width {
                        // An UNPACKED-STRUCT instance-property member cell
                        // (`p.<member>` in the unslotted side map). Mirrors
                        // the interpreter's `ClassAggRef::Unpacked` write +
                        // `fit_member_cell(key, w.max(1), val)`: the member
                        // is admitted integral (non-string/non-real), so
                        // `resize_for_assign` is exact and no string-overflow
                        // guard is needed, and no real conversion. The cell
                        // holds the member's own signedness (§6.11.3), not
                        // the right-hand side's. The cell is the whole store:
                        // the declared-property path below finds no property
                        // named `p.<member>` and would write the unfitted
                        // value over it.
                        let mut nv = self.vm_regs[*value as usize].resize_for_assign(w.max(1));
                        nv.is_signed = mref.agg_signed;
                        if let Some(Some(o)) = self.heap.get_mut(h) {
                            o.insert_unslotted_prop(mref.field.to_string(), nv);
                        }
                        pc += 1;
                        continue;
                    }
                    // Fit the value to the member's DECLARED width and
                    // signedness exactly as the interpreter's `obj.member = e`
                    // write does (`fit_class_prop`) — otherwise a compiled
                    // store could leave a differently-sized value in the heap
                    // than the AST path, diverging on the next read.
                    let v = &self.vm_regs[*value as usize];
                    let wrote_slotted = self
                        .heap
                        .get_mut(h)
                        .and_then(|o| o.as_mut())
                        .is_some_and(|o| {
                            if let Some(ref key) = key {
                                o.fit_and_write_slotted_hinted(key, u16::MAX, v)
                            } else {
                                o.fit_and_write_slotted_hinted(mref.field.as_ref(), mref.slot_hint, v)
                            }
                        });
                    if !wrote_slotted {
                        let fitted = if let Some(ref key) = key {
                            self.fit_class_prop(h, key, v)
                        } else {
                            self.fit_class_prop(h, &mref.field, v)
                        };
                        if let Some(o) = self.heap.get_mut(h).and_then(|o| o.as_mut()) {
                            if let Some(key) = key {
                                o.write_prop(&key, fitted);
                            } else {
                                o.write_prop(mref.field.as_ref(), fitted);
                            }
                        }
                    }
                    // §9.4.3: wake a `wait` on this property now, as the
                    // interpreter's `assign_value` does (#2444).
                    if !self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty() {
                        self.check_condition_waiters_for_member_write(mref.field.as_ref());
                    }
                }
                Insn::CallMethod(..)
                | Insn::CallScopedMethod(..)
                | Insn::CallFreeFunction(..)
                | Insn::CallStaticScoped(..)
                | Insn::LoadClassStatic(..)
                | Insn::StoreClassStatic(..)
                | Insn::ConstructObject(..)
                | Insn::ShallowCopy(..)
                | Insn::CallCollMethod(..)
                | Insn::LoadCollElem(..)
                | Insn::NbaMember(..)
                | Insn::StoreCollElem(..)
                | Insn::Cast(..)
                | Insn::ForeachKeys(..)
                | Insn::RetCollection(..)
                | Insn::TriggerMember(..)
                | Insn::ConcatMemberQueues(..)
                | Insn::CopyLocalQueue(..)
                | Insn::AssignPendingColl(..) => {
                    local_count += self.exec_class_opcode(&insns[pc]);
                    if self.finished {
                        break;
                    }
                }
                // Advance a compiled foreach: pop the slot's next key into
                // the var register; `ok` = 0 at exhaustion (loop exit).
                Insn::ForeachNext(ok, slot, var) => {
                    let s = *slot as usize;
                    let exhausted = self
                        .foreach_arena
                        .get(s)
                        .map(|(vals, pos)| *pos as usize >= vals.len())
                        .unwrap_or(true);
                    let (o, v) = (*ok as usize, *var as usize);
                    if exhausted {
                        self.vm_regs[o] = Value::zero(32);
                    } else {
                        self.vm_regs[o] = Value::from_u64(1, 32);
                        let p = self.foreach_arena[s].1 as usize;
                        self.vm_regs[v] = self.foreach_arena[s].0[p].clone();
                        self.foreach_arena[s].1 += 1;
                    }
                    local_count += 1;
                }
                // 10.8% of all executed bytecode — the second most frequent
                // opcode. Rewriting the register's two words and its width in
                // place removes the fresh 32-byte `Value`, the 32-byte move
                // and the drop of the old contents that `= r.resize(w)` paid.
                Insn::Resize(reg, width) => {
                    let r = *reg as usize;
                    let w = *width;
                    let vr = &mut self.vm_regs[r];
                    if vr.width != w {
                        let (cw, sg) = (vr.width, vr.is_signed);
                        let bits = if vr.is_real || vr.is_fill {
                            None
                        } else {
                            vr.inline_bits()
                        };
                        // §11.8.3: widening a signed four-state value copies
                        // its sign on both planes, including an x or z MSB.
                        let resized = bits.and_then(|(v, x)| {
                            if sg && w > cw && cw > 0 && x & (1u64 << (cw - 1)) != 0 {
                                None
                            } else {
                                vm_resize_bits(v, x, cw, sg, w)
                            }
                        });
                        match resized {
                            Some((nv, nx)) => {
                                vr.set_inline_bits(nv, nx);
                                vr.width = w;
                            }
                            None => {
                                let resized = self.vm_regs[r].resize_for_assign(w);
                                self.vm_regs[r] = resized;
                            }
                        }
                    }
                }
                Insn::Add(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_add_sub(&self.vm_regs[l], &self.vm_regs[r], false) {
                        Some((v, x, w, s)) => vm_store(&mut self.vm_regs[d], v, x, w, s),
                        None => self.vm_regs[d] = self.vm_regs[l].add(&self.vm_regs[r]),
                    }
                }
                Insn::Sub(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_add_sub(&self.vm_regs[l], &self.vm_regs[r], true) {
                        Some((v, x, w, s)) => vm_store(&mut self.vm_regs[d], v, x, w, s),
                        None => self.vm_regs[d] = self.vm_regs[l].sub(&self.vm_regs[r]),
                    }
                }
                Insn::Mul(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].mul(&self.vm_regs[*r as usize]);
                }
                Insn::Div(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].div(&self.vm_regs[*r as usize]);
                }
                Insn::Mod(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].modulo(&self.vm_regs[*r as usize]);
                }
                Insn::BitAnd(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_bitand(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some((v, x, w, s)) => vm_store(&mut self.vm_regs[d], v, x, w, s),
                        None => self.vm_regs[d] = self.vm_regs[l].bitwise_and(&self.vm_regs[r]),
                    }
                }
                Insn::BitOr(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_bitor(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some((v, x, w, s)) => vm_store(&mut self.vm_regs[d], v, x, w, s),
                        None => self.vm_regs[d] = self.vm_regs[l].bitwise_or(&self.vm_regs[r]),
                    }
                }
                Insn::BitXor(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_bitxor(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some((v, x, w, s)) => vm_store(&mut self.vm_regs[d], v, x, w, s),
                        None => self.vm_regs[d] = self.vm_regs[l].bitwise_xor(&self.vm_regs[r]),
                    }
                }
                Insn::BitXnor(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_bitxnor(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some((v, x, w, s)) => vm_store(&mut self.vm_regs[d], v, x, w, s),
                        None => {
                            self.vm_regs[d] =
                                self.vm_regs[l].bitwise_xor(&self.vm_regs[r]).bitwise_not()
                        }
                    }
                }
                Insn::LogAnd(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_logic2(&self.vm_regs[l], &self.vm_regs[r], false) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].logic_and(&self.vm_regs[r]),
                    }
                }
                Insn::LogOr(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_logic2(&self.vm_regs[l], &self.vm_regs[r], true) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].logic_or(&self.vm_regs[r]),
                    }
                }
                Insn::Eq(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_is_equal(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some(e) => vm_store(&mut self.vm_regs[d], e as u64, 0, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].is_equal(&self.vm_regs[r]),
                    }
                }
                Insn::Neq(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_is_equal(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some(e) => vm_store(&mut self.vm_regs[d], !e as u64, 0, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].is_not_equal(&self.vm_regs[r]),
                    }
                }
                Insn::CaseEq(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_case_eq(&self.vm_regs[l], &self.vm_regs[r]) {
                        Some(e) => vm_store(&mut self.vm_regs[d], e as u64, 0, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].case_eq(&self.vm_regs[r]),
                    }
                }
                // Fused `LoadConst` + binop. Character-for-character the
                // `Add`/`Eq`/`CaseEq` arms above with `&self.vm_regs[r]`
                // replaced by the embedded constant, which the elided
                // `LoadConst` would have `copy_from`'d into `vm_regs[r]`
                // verbatim (width/is_signed/is_real/is_fill included) — same
                // `vm_*` fast helper, same `Value` fallback, so the 4-state,
                // signedness and §5.7.1 `is_fill` rules cannot drift.
                Insn::BinOpConstAdd2(a) => {
                    // Each half runs EXACTLY the K::Add path below — same
                    // vm_add_sub fast helper, same Value fallback — so the
                    // superinstruction cannot drift from the pair it merged.
                    match vm_add_sub(&self.vm_regs[a.s1 as usize], &a.k1, false) {
                        Some((v, x, w, sg)) => {
                            vm_store(&mut self.vm_regs[a.d1 as usize], v, x, w, sg)
                        }
                        None => {
                            self.vm_regs[a.d1 as usize] = self.vm_regs[a.s1 as usize].add(&a.k1)
                        }
                    }
                    match vm_add_sub(&self.vm_regs[a.s2 as usize], &a.k2, false) {
                        Some((v, x, w, sg)) => {
                            vm_store(&mut self.vm_regs[a.d2 as usize], v, x, w, sg)
                        }
                        None => {
                            self.vm_regs[a.d2 as usize] = self.vm_regs[a.s2 as usize].add(&a.k2)
                        }
                    }
                }
                Insn::BinOpConst(b_bin_op_const1) => {let (d, s, k, kind) = (&b_bin_op_const1.dest, &b_bin_op_const1.src, &b_bin_op_const1.val, &b_bin_op_const1.kind);
                    use super::bytecode::BinOpConstKind as K;
                    let (d, s) = (*d as usize, *s as usize);
                    match kind {
                        K::Add => match vm_add_sub(&self.vm_regs[s], &**k, false) {
                            Some((v, x, w, sg)) => vm_store(&mut self.vm_regs[d], v, x, w, sg),
                            None => self.vm_regs[d] = self.vm_regs[s].add(&**k),
                        },
                        K::Eq => match vm_is_equal(&self.vm_regs[s], &**k) {
                            Some(e) => vm_store(&mut self.vm_regs[d], e as u64, 0, 1, false),
                            None => self.vm_regs[d] = self.vm_regs[s].is_equal(&**k),
                        },
                        K::CaseEq => match vm_case_eq(&self.vm_regs[s], &**k) {
                            Some(e) => vm_store(&mut self.vm_regs[d], e as u64, 0, 1, false),
                            None => self.vm_regs[d] = self.vm_regs[s].case_eq(&**k),
                        },
                        K::Xor => self.vm_regs[d] = self.vm_regs[s].bitwise_xor(&**k),
                        K::And => self.vm_regs[d] = self.vm_regs[s].bitwise_and(&**k),
                        K::Or => self.vm_regs[d] = self.vm_regs[s].bitwise_or(&**k),
                        K::Mul => self.vm_regs[d] = self.vm_regs[s].mul(&**k),
                        K::Sub => self.vm_regs[d] = self.vm_regs[s].sub(&**k),
                    }
                }
                Insn::CasezEq(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].casez_eq(&self.vm_regs[*r as usize]);
                }
                Insn::CasexEq(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].casex_eq(&self.vm_regs[*r as usize]);
                }
                Insn::Lt(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_less(&self.vm_regs[l], &self.vm_regs[r], false) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].less_than(&self.vm_regs[r]),
                    }
                }
                Insn::Leq(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_less(&self.vm_regs[l], &self.vm_regs[r], true) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].less_equal(&self.vm_regs[r]),
                    }
                }
                // `greater_than`/`greater_equal` are `other.less_*(self)` —
                // the operands swap, nothing else.
                Insn::Gt(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_less(&self.vm_regs[r], &self.vm_regs[l], false) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].greater_than(&self.vm_regs[r]),
                    }
                }
                Insn::Geq(d, l, r) => {
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    match vm_less(&self.vm_regs[r], &self.vm_regs[l], true) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[l].greater_equal(&self.vm_regs[r]),
                    }
                }
                Insn::Shl(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].shift_left(&self.vm_regs[*r as usize]);
                }
                Insn::Shr(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].shift_right(&self.vm_regs[*r as usize]);
                }
                Insn::AShr(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].arith_shift_right(&self.vm_regs[*r as usize]);
                }
                Insn::BitNot(d, s) => {
                    let (d, s) = (*d as usize, *s as usize);
                    match vm_bitnot(&self.vm_regs[s]) {
                        Some((v, x, w, sg)) => vm_store(&mut self.vm_regs[d], v, x, w, sg),
                        None => self.vm_regs[d] = self.vm_regs[s].bitwise_not(),
                    }
                }
                Insn::LogNot(d, s) => {
                    let (d, s) = (*d as usize, *s as usize);
                    match vm_logic_not(&self.vm_regs[s]) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[s].logic_not(),
                    }
                }
                Insn::Negate(d, s) => {
                    self.vm_regs[*d as usize] = Self::negate_value(&self.vm_regs[*s as usize]);
                }
                Insn::ReduceAnd(d, s) => {
                    self.vm_regs[*d as usize] = self.vm_regs[*s as usize].reduce_and();
                }
                Insn::ReduceOr(d, s) => {
                    self.vm_regs[*d as usize] = self.vm_regs[*s as usize].reduce_or();
                }
                Insn::ReduceXor(d, s) => {
                    self.vm_regs[*d as usize] = self.vm_regs[*s as usize].reduce_xor();
                }
                Insn::BitSelect(d, base, idx) => {
                    let (d, base) = (*d as usize, *base as usize);
                    // §11.5.1: an x/z or negative index reads x.
                    let Some(i) = self.vm_regs[*idx as usize].to_index().filter(|&i| i >= 0) else {
                        self.vm_regs[d] = Value::new(1);
                        pc += 1;
                        continue;
                    };
                    let i = i as usize;
                    match vm_bit_select(&self.vm_regs[base], i) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[base].bit_select(i),
                    }
                }
                Insn::BitSelectConst(d, base, idx) => {
                    let (d, base, i) = (*d as usize, *base as usize, *idx as usize);
                    match vm_bit_select(&self.vm_regs[base], i) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.vm_regs[base].bit_select(i),
                    }
                }
                Insn::RangeSelectW(b_range_select_w1) => {let (d, base, idx, w, up) = (&b_range_select_w1.dest, &b_range_select_w1.base, &b_range_select_w1.idx, &b_range_select_w1.width, &b_range_select_w1.up);
                    // §11.5.1: an x/z index reads a whole-x select of the
                    // declared width; otherwise the bounds are formed here.
                    let dv = match self.vm_regs[*idx as usize].to_index() {
                        None => Value::new(*w),
                        Some(i) => {
                            let i = i as i32 as i64;
                            let (lo, hi) = if *up {
                                (i, i + *w as i64 - 1)
                            } else {
                                (i - *w as i64 + 1, i)
                            };
                            oob_range_select(&self.vm_regs[*base as usize], hi, lo)
                        }
                    };
                    self.vm_regs[*d as usize] = dv;
                }
                Insn::RangeSelect(b_range_select1) => {let (d, base, l, r) = (&b_range_select1.dest, &b_range_select1.base, &b_range_select1.left, &b_range_select1.right);
                    // §11.5.1 signed low-bound recovery — see the twin site.
                    // §11.5.1: an x/z bound selects nothing (see the twin site).
                    let (av, bv) = (&self.vm_regs[*l as usize], &self.vm_regs[*r as usize]);
                    let (Some(a), Some(b)) = (av.to_index(), bv.to_index()) else {
                        let a = av.to_u64().unwrap_or(0) as u32 as i32 as i64;
                        let b = bv.to_u64().unwrap_or(0) as u32 as i32 as i64;
                        self.vm_regs[*d as usize] = Value::new(((a - b).unsigned_abs() + 1) as u32);
                        pc += 1;
                        continue;
                    };
                    let (a, b) = (a as i32 as i64, b as i32 as i64);
                    let (lo, hi) = (a.min(b), a.max(b));
                    self.vm_regs[*d as usize] =
                        oob_range_select(&self.vm_regs[*base as usize], hi, lo);
                }
                Insn::RangeSelectConst(b_range_select_const1) => {let (d, base, l, r) = (&b_range_select_const1.dest, &b_range_select_const1.base, &b_range_select_const1.left, &b_range_select_const1.right);
                    let (d, base, l, r) = (*d as usize, *base as usize, *l as usize, *r as usize);
                    if l.max(r) >= self.vm_regs[base].width as usize {
                        // Partially out of range: §11.5.1 whole-x (see the helper).
                        self.vm_regs[d] =
                            oob_range_select(&self.vm_regs[base], l.max(r) as i64, l.min(r) as i64);
                    } else {
                        match vm_range_select(&self.vm_regs[base], l, r) {
                            Some((v, x, w)) => vm_store(&mut self.vm_regs[d], v, x, w, false),
                            None => self.vm_regs[d] = self.vm_regs[base].range_select(l, r),
                        }
                    }
                }
                // Fused load+select (finish() peephole): slice straight out of
                // the signal — no whole-Value copy into a register first.
                Insn::LoadSignalRangeDyn(b_load_signal_range_dyn2) => {let (d, sig_id, lo_reg, w) = (&b_load_signal_range_dyn2.dest, &b_load_signal_range_dyn2.signal_id, &b_load_signal_range_dyn2.lo_reg, &b_load_signal_range_dyn2.width);
                    // §11.5.1: an x/z offset selects nothing — whole-x at the
                    // slice's width. Otherwise read the slice in place.
                    let lo_v = &self.vm_regs[*lo_reg as usize];
                    let out = match lo_v.to_index() {
                        Some(lo) => {
                            let lo = lo as i32 as i64;
                            oob_range_select(
                                &self.signal_table[*sig_id as usize],
                                lo + *w as i64 - 1,
                                lo,
                            )
                        }
                        None => Value::new(*w),
                    };
                    self.vm_regs[*d as usize] = out;
                }
                Insn::LoadSignalRange(b_load_signal_range2) => {let (d, sig_id, l, r) = (&b_load_signal_range2.dest, &b_load_signal_range2.signal_id, &b_load_signal_range2.left, &b_load_signal_range2.right);
                    let sig_id = &(*sig_id as usize);
                    let (d, l, r) = (*d as usize, *l as usize, *r as usize);
                    if l.max(r) >= self.signal_table[*sig_id].width as usize {
                        // §11.5.1: partially out of range (see `oob_range_select`).
                        self.vm_regs[d] = oob_range_select(
                            &self.signal_table[*sig_id],
                            l.max(r) as i64,
                            l.min(r) as i64,
                        );
                    } else {
                        match vm_range_select(&self.signal_table[*sig_id], l, r) {
                            Some((v, x, w)) => vm_store(&mut self.vm_regs[d], v, x, w, false),
                            None => self.vm_regs[d] = self.signal_table[*sig_id].range_select(l, r),
                        }
                    }
                }
                Insn::LoadSignalBit(d, sig_id, idx) => {
                    let sig_id = &(*sig_id as usize);
                    let (d, idx) = (*d as usize, *idx as usize);
                    match vm_bit_select(&self.signal_table[*sig_id], idx) {
                        Some((v, x)) => vm_store(&mut self.vm_regs[d], v, x, 1, false),
                        None => self.vm_regs[d] = self.signal_table[*sig_id].bit_select(idx),
                    }
                }
                Insn::Concat(d, part_regs) => {
                    // `concat_refs` is a cross-crate call that walks the
                    // iterator twice (once to sum widths, once to pack) and
                    // returns a fresh `Value`. For a result that fits inline
                    // — the common RTL case — do the pack here and write the
                    // destination's two words in place. Bit-for-bit the same
                    // fold as `concat_refs`' `total_width <= 64` arm.
                    let d = *d as usize;
                    let mut total: u32 = 0;
                    for p in part_regs.iter() {
                        total += self.vm_regs[*p as usize].width;
                    }
                    if total <= 64 {
                        let (mut out_v, mut out_x, mut offset) = (0u64, 0u64, 0u32);
                        for p in part_regs.iter().rev() {
                            let val = &self.vm_regs[*p as usize];
                            if val.width == 0 {
                                continue;
                            }
                            let (v, x) = val.raw_bits_fast();
                            let mask = vm_mask(val.width);
                            out_v |= (v & mask) << offset;
                            out_x |= (x & mask) << offset;
                            offset += val.width;
                        }
                        vm_store(&mut self.vm_regs[d], out_v, out_x, total, false);
                    } else if total <= 128 {
                        // Two 128-bit accumulators, written into the
                        // destination register IN PLACE: the register keeps
                        // its two-word allocation across evaluations instead
                        // of a fresh three-allocation `Value` per concat.
                        let (mut out_v, mut out_x, mut offset) = (0u128, 0u128, 0u32);
                        for p in part_regs.iter().rev() {
                            let val = &self.vm_regs[*p as usize];
                            if val.width == 0 {
                                continue;
                            }
                            let (v, x) = val.bits128();
                            out_v |= v << offset;
                            out_x |= x << offset;
                            offset += val.width;
                        }
                        self.vm_regs[d].assign_wide128(out_v, out_x, total);
                    } else {
                        let result = Value::concat_refs(
                            part_regs.iter().map(|r| &self.vm_regs[*r as usize]),
                        );
                        self.vm_regs[d] = result;
                    }
                }
                Insn::Replicate(d, s, n) => {
                    let (d, s, n) = (*d as usize, *s as usize, *n as usize);
                    if n == 0 {
                        vm_store(&mut self.vm_regs[d], 0, 0, 0, false); // Value::zero(0)
                    } else if n == 1 {
                        // §11.8.1: "Concatenation results are unsigned, regardless
                        // of the operands." `{1{x}}` is still a concatenation, so it
                        // must not hand the operand's sign flag through.
                        let v = self.vm_regs[s].clone();
                        let mut result = v;
                        result.is_signed = false;
                        self.vm_regs[d] = result;
                    } else {
                        // `{n{x}}` used to build a `Vec<Value>` of `n` clones
                        // (a heap allocation each, for `Wide`) and hand it to
                        // `Value::concat`. `concat_refs` — a cross-crate call
                        // that walks its iterator TWICE, once to sum the
                        // widths — was still 1.8% of the whole run.
                        // Every part here is the SAME value, so the width sum
                        // is one multiply and the fold needs no iterator at
                        // all. Bit-for-bit the `total_width <= 64` arm of
                        // `concat_refs`; wider results still go there.
                        match vm_replicate(&self.vm_regs[s], n) {
                            Some((v, x, total)) => {
                                vm_store(&mut self.vm_regs[d], v, x, total, false)
                            }
                            None => {
                                let src = &self.vm_regs[s];
                                if src.width == 1 && !src.is_fill && !src.is_real {
                                    // `{N{bit}}` over a wide bus: a word fill
                                    // written into the register in place.
                                    let (v, x) = src.raw_bits_fast();
                                    let total = n as u32;
                                    self.vm_regs[d].assign_replicated_bit(v, x, total);
                                } else {
                                    let result = src.replicate(n);
                                    self.vm_regs[d] = result;
                                }
                            }
                        }
                    }
                }
                Insn::BranchIfFalse(reg, target) => {
                    if !self.vm_regs[*reg as usize].is_true() {
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::MoveResize(d, s, w) => {
                    // Exact composition of Move+Resize (same-width runtime
                    // skip preserves `is_fill` verbatim).
                    let sv = &self.vm_regs[*s as usize];
                    let nv = if sv.width != *w {
                        sv.resize_for_assign(*w)
                    } else {
                        sv.clone()
                    };
                    self.vm_regs[*d as usize] = nv;
                }
                Insn::CmpBranchConst(b_cmp_branch_const1) => {let (kind, src, k, _tmp, target) = (&b_cmp_branch_const1.kind, &b_cmp_branch_const1.src, &b_cmp_branch_const1.val, &b_cmp_branch_const1.tmp, &b_cmp_branch_const1.target);
                    use super::bytecode::BinOpConstKind as K;
                    let a = &self.vm_regs[*src as usize];
                    let res = match kind {
                        K::Eq => a.is_equal(k),
                        K::CaseEq => a.case_eq(k),
                        _ => unreachable!("constant branch requires an equality comparison"),
                    };
                    if !res.is_true() {
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::CmpBranch(b_cmp_branch1) => {let (kind, l, r, _tmp, target) = (&b_cmp_branch1.kind, &b_cmp_branch1.l, &b_cmp_branch1.r, &b_cmp_branch1.r#tmp, &b_cmp_branch1.target);
                    use super::bytecode::CmpKind as CK;
                    let a = &self.vm_regs[*l as usize];
                    let b = &self.vm_regs[*r as usize];
                    let res = match kind {
                        CK::Eq => a.is_equal(b),
                        CK::Neq => a.is_not_equal(b),
                        CK::CaseEq => a.case_eq(b),
                        CK::Lt => a.less_than(b),
                        CK::Leq => a.less_equal(b),
                        CK::Gt => a.greater_than(b),
                        CK::Geq => a.greater_equal(b),
                    };
                    if !res.is_true() {
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::NbaAssignConst(b_nba_assign_const2) => {let (sig_id, k, _width) = (&b_nba_assign_const2.signal_id, &b_nba_assign_const2.val, &b_nba_assign_const2.width);
                    let sig_id = &(*sig_id as usize);
                    // Const pre-resized at fuse time: compare, clone only on change.
                    if let Some(i) = self.nba_slot(*sig_id) {
                        // §10.4.2 last-write-wins. A value already QUEUED for
                        // this signal in this time step is what it will become,
                        // so the elision below must not compare against
                        // signal_table — that is the stale pre-update value.
                        // Eliding here let an earlier NBA survive a later one
                        // that happened to match the old value, which is how
                        // `x <= a; if (rst) {x,y} <= 0;` kept `a` under reset.
                        self.nba_fast[i].value = (**k).clone();
                        self.nba_fast[i].mask = None;
                    } else {
                        // §10.4.2: NBA is the last assignment in the time step;
                        // schedule-time elision against stale signal_table is
                        // removed; commit-time elision drops the no-op.
                        self.nba_fast_index.insert(*sig_id, self.nba_fast.len());
                        self.nba_fast.push(NbaFast {
                            block_index: 0,
                            signal_id: *sig_id,
                            value: (**k).clone(),
                            mask: None,
                        });
                    }
                }
                Insn::BranchUnlessZero(reg, target) => {
                    // Fused LogNot+BranchIfFalse: jump unless DEFINITE zero —
                    // exact composition of logic_not with !is_true (X branches).
                    if self.vm_regs[*reg as usize].is_nonzero() != Some(false) {
                        // do-while back-edge: see `Insn::Jump`.
                        if (*target as usize) <= pc && loop_stop_requested() {
                            self.take_interrupt();
                            break;
                        }
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::BranchIfSignalFalse(sig_id, target, bit) => {
                    let sig_id = &(*sig_id as usize);
                    let sv = &self.signal_table[*sig_id];
                    let cond_true = if *bit == u32::MAX {
                        sv.is_true()
                    } else {
                        // `bit_select(..).is_true()` on a 1-bit inline result is
                        // exactly "that bit is a DEFINITE 1" (`is_nonzero()`
                        // returns Some(true) only for val=1,xz=0, and both
                        // Some(false) and None end up false through
                        // `unwrap_or(false)`). No Value is built.
                        match vm_bit_select(sv, *bit as usize) {
                            Some((v, x)) => v & !x != 0,
                            None => sv.bit_select(*bit as usize).is_true(),
                        }
                    };
                    if !cond_true {
                        pc = *target as usize;
                        continue;
                    }
                }
                Insn::Select(b_select1) => {let (dest, cond, then_r, else_r) = (&b_select1.dest, &b_select1.cond, &b_select1.r#then, &b_select1.r#else);
                    // §11.4.11 + §5.7.1: a fill branch ('z/'1/...) takes the
                    // width of the other branch (tristate lowering builds
                    // `cond ? then : 'z`; a 1-bit z leaking through would
                    // zero-extend at the assign instead of z-filling).
                    {
                        let (tw, tf) = (
                            self.vm_regs[*then_r as usize].width,
                            self.vm_regs[*then_r as usize].is_fill,
                        );
                        let (ew, ef) = (
                            self.vm_regs[*else_r as usize].width,
                            self.vm_regs[*else_r as usize].is_fill,
                        );
                        if tf && !ef {
                            self.vm_regs[*then_r as usize] =
                                self.vm_regs[*then_r as usize].resize(ew);
                        } else if ef && !tf {
                            self.vm_regs[*else_r as usize] =
                                self.vm_regs[*else_r as usize].resize(tw);
                        }
                    }
                    let v = match self.vm_regs[*cond as usize].is_nonzero() {
                        Some(true) => self.vm_regs[*then_r as usize].clone(),
                        Some(false) => self.vm_regs[*else_r as usize].clone(),
                        None => b_select1.kind.merge_unknown(
                            &self.vm_regs[*then_r as usize],
                            &self.vm_regs[*else_r as usize],
                        ),
                    };
                    self.vm_regs[*dest as usize] = v;
                }
                Insn::Jump(target) => {
                    // A backward jump closes a loop iteration: poll Ctrl-C
                    // here, or a long loop inside one time slot never
                    // reaches the event loop's slot-boundary poll.
                    if (*target as usize) <= pc && loop_stop_requested() {
                        self.take_interrupt();
                        break;
                    }
                    pc = *target as usize;
                    continue;
                }
                Insn::CaseJump(src, cj) => {
                    // Compile gate guarantees the selector is unsigned and
                    // <=64 bits, so raw numeric dispatch matches the ===
                    // chain it replaces; any x/z bit matches no constant
                    // pattern -> default (table holes also hold default).
                    let s = &self.vm_regs[*src as usize];
                    let t = if s.has_xz() {
                        cj.default
                    } else {
                        match s.to_u64() {
                            Some(i) => cj.table.get(i as usize).copied().unwrap_or(cj.default),
                            None => cj.default,
                        }
                    };
                    pc = t as usize;
                    continue;
                }
                Insn::CaseMaskJump(src, mj) => {
                    // Dispatch on the always-defined window; any x/z there
                    // (or non-inline storage) walks the full chain instead.
                    let s = &self.vm_regs[*src as usize];
                    let t = match s.inline_bits() {
                        Some((v, xz)) if !s.is_fill => {
                            let m = if s.width >= 64 {
                                u64::MAX
                            } else {
                                (1u64 << s.width) - 1
                            };
                            let wmask = (1u64 << mj.width) - 1;
                            let has_xz = if mj.check_all_xz {
                                (xz & m) != 0
                            } else {
                                (((xz & m) >> mj.lo) & wmask) != 0
                            };
                            if !has_xz {
                                mj.table[(((v & m) >> mj.lo) & wmask) as usize]
                            } else {
                                mj.xz_path
                            }
                        }
                        _ => mj.xz_path,
                    };
                    pc = t as usize;
                    continue;
                }
                Insn::Format(dst, f) => {
                    self.vm_regs[*dst as usize] = Value::from_string(&Self::exec_format_text(f, self.vm_regs.as_slice(), Some(self)));
                }
                // §21.3.1: `write_file_handle_named` on register values.
                Insn::FormatWrite(d) => {
                    let mut text =
                        Self::exec_format_text(&d.fmt, self.vm_regs.as_slice(), Some(self));
                    if let Some(fd) = d.fd {
                        let raw = self.vm_regs[fd as usize].to_i64().unwrap_or(0) as i32;
                        if d.newline {
                            text.push('\n');
                        }
                        self.write_channels(raw, &text);
                    } else {
                        self.record_output(text.clone());
                        if d.newline { self.stdout_writeln(&text); } else { self.stdout_write(&text); }
                    }
                }
                Insn::StrOp(b_str_op1) => {let (dst, kind, args) = (&b_str_op1.dest, &b_str_op1.kind, &b_str_op1.args);
                    self.vm_regs[*dst as usize] =
                        Self::exec_str_op(*kind, args, self.vm_regs.as_slice());
                }
                Insn::NbaAssign(sig_id, val_reg, width) => {
                    let sig_id = &(*sig_id as usize);
                    let val = self.vm_regs[*val_reg as usize].resize_for_assign(*width);

                    // Eval-time elision: skip the queue push when the
                    // value already matches signal_table.  See the
                    // exec_insns_isolated sibling.  Bumps prof_nba_elided.
                    //
                    // §10.4.2 last-write-wins: an entry already QUEUED for this
                    // signal is what it will become, so the elision must not
                    // compare against the stale signal_table value — overwrite
                    // the queued entry instead.
                    if let Some(i) = self.nba_slot(*sig_id) {
                        self.nba_fast[i].value = val;
                        self.nba_fast[i].mask = None;
                    } else {
                        // §10.4.2: the NBA is the LAST assignment in the time
                        // step, so schedule-time elision against the (now-)
                        // stale signal_table is removed — a same-region
                        // blocking write must be overridden. Commit-time
                        // elision in `apply_nba_entry` still drops a no-op.
                        // Update nba_fast_index too so a follow-up partial-range
                        // or bit NBA to the same signal merges into THIS new
                        // whole-value entry, not into a stale earlier partial.
                        self.nba_fast_index.insert(*sig_id, self.nba_fast.len());
                        self.nba_fast.push(NbaFast {
                            block_index: 0,
                            signal_id: *sig_id,
                            value: val,
                            mask: None,
                        });
                    }
                }
                // Fused `LoadSignal ; LoadArrayElem ; NbaAssign` — an RTL
                // memory read feeding a flop, and 3.7% of the C906 memcpy
                // instruction stream. Exactly the composition of those three
                // arms with the two intermediate VM registers elided: the
                // index is read from signal_table (what `LoadSignal` copied
                // into a register), the element value is resized for assign
                // straight from signal_table (what `LoadArrayElem` copied),
                // and the queue/elision logic is the `NbaAssign` arm verbatim.
                // The unresolved-element fallback reproduces `LoadArrayElem`'s
                // 1-bit X. The SoA (`XEZIM_INLINE_BITS`) read shortcut is
                // deliberately not replicated — `soa_read_ok` only ever holds
                // for signals whose inline bits are asserted equal to the
                // canonical table cell, so reading the table is the same value.
                Insn::NbaAssignArrayRead(b_nba_assign_array_read2) => {let (sig_id, array_name, idx_sig, width) = (&b_nba_assign_array_read2.dst_sig, &b_nba_assign_array_read2.array, &b_nba_assign_array_read2.idx_sig, &b_nba_assign_array_read2.width);
                    // §7.4.5 / §11.5.1: an x/z or OOB index reads 0 for 2-state
                    // elements and all-x for 4-state elements.
                    let two_state_elem = bytecode_array_is_two_state(
                        array_name,
                        &self.array_first_id,
                        Some(&self.signal_two_state),
                    );
                    let miss_val = || {
                        if two_state_elem {
                            Value::zero((*width).max(1))
                        } else {
                            Value::new((*width).max(1))
                        }
                    };
                    let Some(idx) = self.signal_table[*idx_sig as usize].to_index() else {
                        let val = miss_val();
                        let sig_id = *sig_id as usize;
                        if let Some(i) = self.nba_slot(sig_id) {
                            self.nba_fast[i].value = val;
                            self.nba_fast[i].mask = None;
                        } else if self.signal_table[sig_id] != val || !self.nba_queue.is_empty() {
                            self.nba_fast_index.insert(sig_id, self.nba_fast.len());
                            self.nba_fast.push(NbaFast {
                                block_index: 0,
                                signal_id: sig_id,
                                value: val,
                             mask: None,
});
                        }
                        pc += 1;
                        continue;
                    };
                    let val = match resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        &self.array_first_id,
                        &self.signal_name_to_id,
                    ) {
                        Some(eid) if is_packed_id(eid) => {
                            if self.packed.is_wide(eid) {
                                self.packed.read(eid).resize_for_assign(*width)
                            } else {
                                let (v, x, _) = self.packed.raw(eid);
                                Value::from_inline(v, x, *width)
                            }
                        }
                        Some(eid) => self.signal_table[eid].resize_for_assign(*width),
                        None => miss_val(),
                    };
                    let sig_id = *sig_id as usize;
                    if let Some(i) = self.nba_slot(sig_id) {
                        self.nba_fast[i].value = val;
                        self.nba_fast[i].mask = None;
                    } else {
                        // §10.4.2: NBA is the last assignment in the time step
                        // — schedule-time elision against stale signal_table is
                        // removed; commit-time elision drops the no-op.
                        self.nba_fast_index.insert(sig_id, self.nba_fast.len());
                        self.nba_fast.push(NbaFast {
                            block_index: 0,
                            signal_id: sig_id,
                            value: val,
                            mask: None,
                        });
                    }
                }
                Insn::NbaAssignRange(b_nba_assign_range2) => {let (sig_id, hi, lo, val_reg) = (&b_nba_assign_range2.signal_id, &b_nba_assign_range2.hi, &b_nba_assign_range2.lo, &b_nba_assign_range2.value_reg);
                    let sig_id = &(*sig_id as usize);
                    // O(1) lookup via nba_fast_index instead of the prior
                    // O(N) `iter().rposition` scan. Mutate the existing
                    // entry in-place (no clone) when we find one — falls
                    // back to seeding from `signal_table[id].clone()` only
                    // for the first NBA to a given signal in this window.
                    //
                    // Eval-time elision: when there's no existing queue
                    // entry AND the merged result matches signal_table[id],
                    // skip the push (apply_nba would drop it anyway).
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if oob_write_discard(high as i64, low as i64, self.signal_widths[*sig_id]) {
                        pc += 1;
                        continue;
                    }
                    // §11.5.1: labels above the MSB are outside the vector;
                    // only the in-range window is composed (the blocking arm
                    // clamps the same way — unclamped, `x[4:-1] <= v` put a
                    // fifth bit into a 4-bit signal).
                    let high = high.min(self.signal_widths[*sig_id].saturating_sub(1));
                    if low > high {
                        pc += 1;
                        continue;
                    }
                    let w = high - low + 1;
                    let mut val = self.vm_regs[*val_reg as usize].resize_for_assign(w);
                    let id = *sig_id;
                    if self.signal_two_state.get(id).copied().unwrap_or(false) && val.has_xz() {
                        val = val.to_two_state();
                    }
                    if self.signal_widths[id] <= 64 && !self.signal_real[id] {
                        let (src_v, src_x) = val.raw_bits_fast();
                        if let Some(i) = self.nba_slot(id) {
                            let target = &mut self.nba_fast[i].value;
                            let (base_v, base_x) = target.raw_bits_fast();
                            let (new_v, new_x) = Self::compose_inline_range_bits(
                                base_v, base_x, src_v, src_x, low, high,
                            );
                            target.set_inline_bits(new_v, new_x);
                            target.is_signed = self.signal_signed[id];
                            nba_mask_union_range(
                                &mut self.nba_fast[i],
                                self.signal_widths[id],
                                low as i64,
                                high as i64,
                            );
                        } else {
                            let (base_v, base_x) = self.signal_table[id].raw_bits_fast();
                            let (new_v, new_x) = Self::compose_inline_range_bits(
                                base_v, base_x, src_v, src_x, low, high,
                            );
                            // §10.4.2: NBA is the last assignment in the time
                            // step — schedule-time elision against stale
                            // signal_table removed; commit-time elision drops
                            // the no-op. Partial write carries its bit-mask.
                            let mut new_val =
                                Value::from_inline(new_v, new_x, self.signal_widths[id]);
                            new_val.is_signed = self.signal_signed[id];
                            let nba_mask =
                                nba_range_mask(self.signal_widths[id], low as i64, high as i64);
                            self.nba_fast_index.insert(id, self.nba_fast.len());
                            self.nba_fast.push(NbaFast {
                                block_index: 0,
                                signal_id: id,
                                value: new_val,
                                mask: Some(nba_mask),
                            });
                        }
                    } else if let Some(i) = self.nba_slot(id) {
                        let target = &mut self.nba_fast[i].value;
                        target.copy_bits_from(low as usize, &val, 0, w as usize);
                        nba_mask_union_range(
                            &mut self.nba_fast[i],
                            self.signal_widths[id],
                            low as i64,
                            high as i64,
                        );
                    } else {
                        let mut new_val = self.signal_table[id].clone();
                        new_val.copy_bits_from(low as usize, &val, 0, w as usize);
                        // §10.4.2: NBA is the last assignment in the time step
                        // — always queue (commit-time elision drops a no-op).
                        let nba_mask =
                            nba_range_mask(self.signal_widths[id], low as i64, high as i64);
                        self.nba_fast_index.insert(id, self.nba_fast.len());
                        self.nba_fast.push(NbaFast {
                            block_index: 0,
                            signal_id: id,
                            value: new_val,
                            mask: Some(nba_mask),
                        });
                    }
                }
                Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => {let (sig_id, hi_reg, lo_reg, val_reg) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg);
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z bound discards the write.
                    let (Some(hi), Some(lo)) = (
                        self.vm_regs[*hi_reg as usize].to_index(),
                        self.vm_regs[*lo_reg as usize].to_index(),
                    ) else {
                        pc += 1;
                        continue;
                    };
                    // §11.5.1 with a negative base (`x[i +: 6]`, i = -1):
                    // labels below bit 0 are outside the vector, so the
                    // value's low bits are dropped and only the in-range
                    // window is written. Converting the bounds to u32 first
                    // wrapped -1 to 4294967295 and dropped the whole write.
                    let (low_i, high_i) = (hi.min(lo), hi.max(lo));
                    let width = self.signal_widths[*sig_id];
                    if oob_write_discard(high_i, low_i, width)
                        || high_i < 0 || low_i >= i64::from(width) || width == 0
                    {
                        pc += 1;
                        continue;
                    }
                    // Bound the temporary allocation by the destination width.
                    let below = low_i.saturating_neg().clamp(0, u32::MAX as i64) as u32;
                    let low = low_i.max(0) as u32;
                    let high = high_i.min(i64::from(width) - 1) as u32;
                    let w = high - low + 1;
                    let mut val = if below > 0 {
                        self.vm_regs[*val_reg as usize]
                            .shift_right(&Value::from_u64(below as u64, 32))
                            .resize(w)
                    } else {
                        self.vm_regs[*val_reg as usize].resize_for_assign(w)
                    };
                    let id = *sig_id;
                    if self.signal_two_state.get(id).copied().unwrap_or(false) && val.has_xz() {
                        val = val.to_two_state();
                    }
                    let sig_w = self.signal_widths[id];
                    let high_eff = high.min(sig_w.saturating_sub(1));
                    let copy_count = high_eff.saturating_add(1).saturating_sub(low) as usize;

                    if low == 0 && high_eff + 1 >= sig_w {
                        // Whole-signal write — §10.4.2 (NBA last in the time
                        // step): schedule-time elision against stale
                        // signal_table is removed; commit-time elision drops
                        // the no-op.
                        let mut v = val.resize_for_assign(sig_w);
                        v.is_signed = self.signal_signed[id];
                        self.nba_fast_index.insert(id, self.nba_fast.len());
                        self.nba_fast.push(NbaFast {
                            block_index: 0,
                            signal_id: id,
                            value: v,
                            mask: None,
                        });
                    } else if self.signal_widths[id] <= 64 && !self.signal_real[id] {
                        let (src_v, src_x) = val.raw_bits_fast();
                        if let Some(i) = self.nba_slot(id) {
                            let target = &mut self.nba_fast[i].value;
                            let (base_v, base_x) = target.raw_bits_fast();
                            let (new_v, new_x) = Self::compose_inline_range_bits(
                                base_v, base_x, src_v, src_x, low, high_eff,
                            );
                            target.set_inline_bits(new_v, new_x);
                            target.is_signed = self.signal_signed[id];
                            nba_mask_union_range(
                                &mut self.nba_fast[i], sig_w, low as i64, high_eff as i64,
                            );
                        } else {
                            let (base_v, base_x) = self.signal_table[id].raw_bits_fast();
                            let (new_v, new_x) = Self::compose_inline_range_bits(
                                base_v, base_x, src_v, src_x, low, high_eff,
                            );
                            // §10.4.2: NBA is the last assignment in the time step.
                            let mut new_val = Value::from_inline(new_v, new_x, sig_w);
                            new_val.is_signed = self.signal_signed[id];
                            let nba_mask =
                                nba_range_mask(sig_w, low as i64, high_eff as i64);
                            self.nba_fast_index.insert(id, self.nba_fast.len());
                            self.nba_fast.push(NbaFast {
                                block_index: 0,
                                signal_id: id,
                                value: new_val,
                                mask: Some(nba_mask),
                            });
                        }
                    } else {
                        if let Some(i) = self.nba_slot(id) {
                            let target = &mut self.nba_fast[i].value;
                            target.copy_bits_from(low as usize, &val, 0, copy_count);
                            nba_mask_union_range(
                                &mut self.nba_fast[i], sig_w, low as i64, high_eff as i64,
                            );
                        } else {
                            let mut new_val = self.signal_table[id].clone();
                            new_val.copy_bits_from(low as usize, &val, 0, copy_count);
                            // §10.4.2: NBA is the last assignment in the time step.
                            let nba_mask =
                                nba_range_mask(sig_w, low as i64, high_eff as i64);
                            self.nba_fast_index.insert(id, self.nba_fast.len());
                            self.nba_fast.push(NbaFast {
                                block_index: 0,
                                signal_id: id,
                                value: new_val,
                                mask: Some(nba_mask),
                            });
                        }
                    }
                }
                Insn::NbaAssignBitDyn(sig_id, idx_reg, val_reg) => {
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z index modifies no bits.
                    if let Some(idx) = dyn_bit_index(&self.vm_regs[*idx_reg as usize]) {
                        let id = *sig_id;
                        let bit = Self::coerce_bit_two_state(
                            self.vm_regs[*val_reg as usize].get_bit(0),
                            self.signal_two_state.get(id).copied().unwrap_or(false),
                        );
                        if let Some(i) = self.nba_slot(id) {
                            self.nba_fast[i].value.set_bit(idx, bit);
                            nba_mask_union_bit(&mut self.nba_fast[i], self.signal_widths[id], idx);
                        } else {
                            // §10.4.2: NBA is the last assignment in the time
                            // step — always queue (commit-time elision drops a
                            // no-op), carrying the bit-mask.
                            let mut new_val = self.signal_table[id].clone();
                            new_val.set_bit(idx, bit);
                            let mut nba_mask = Value::zero(self.signal_widths[id]);
                            nba_mask.set_bit_code(idx, 1);
                            self.nba_fast_index.insert(id, self.nba_fast.len());
                            self.nba_fast.push(NbaFast {
                                block_index: 0,
                                signal_id: id,
                                value: new_val,
                                mask: Some(nba_mask),
                            });
                        }
                    }
                }
                Insn::LoadDynElem(b_load_dyn_elem) => {let (dest, op, idx_reg) = (&b_load_dyn_elem.dest, &b_load_dyn_elem.op, &b_load_dyn_elem.index_reg);
                    let v = self.load_dyn_elem(op, *idx_reg);
                    self.vm_regs[*dest as usize] = v;
                }
                Insn::QueuePop(dest, queue, front) => {
                    let method = if *front { "pop_front" } else { "pop_back" };
                    self.vm_regs[*dest as usize] = self
                        .eval_builtin_method(&queue.0, method, &[])
                        .unwrap_or_else(|| Value::zero(32));
                }
                Insn::StoreDynElem(b_store_dyn_elem) => {let (op, idx_reg, val_reg) = (&b_store_dyn_elem.op, &b_store_dyn_elem.index_reg, &b_store_dyn_elem.value_reg);
                    self.store_dyn_elem(op, *idx_reg, *val_reg);
                    // §20.2: as after a statement fallback.
                    if self.finished {
                        break;
                    }
                }
                // §20.3: the interpreter's `$time` / `$stime` / `$realtime`
                // reads, in the unit of the executing scope.
                Insn::ScopedTime(dest, kind, unit) => {
                    use super::bytecode::TimeReadKind;
                    self.vm_regs[*dest as usize] = match kind {
                        TimeReadKind::Time => Value::from_u64(self.rounded_time_in_unit(*unit), 64),
                        TimeReadKind::STime => Value::from_u64(self.rounded_time_in_unit(*unit), 32),
                        TimeReadKind::RealTime => Value::from_f64(self.real_time_in_unit(*unit)),
                    };
                }
                Insn::TimeRead(dest, kind) => {
                    use super::bytecode::TimeReadKind;
                    self.vm_regs[*dest as usize] = match kind {
                        TimeReadKind::Time => {
                            Value::from_u64(self.rounded_time_in_current_unit(), 64)
                        }
                        TimeReadKind::STime => {
                            Value::from_u64(self.rounded_time_in_current_unit(), 32)
                        }
                        TimeReadKind::RealTime => Value::from_f64(self.time_in_current_unit()),
                    };
                }
                // §20.8.2: the interpreter's real math function arm, on the
                // operands' self-determined values.
                Insn::RealMath(dest, a, b, op) => {
                    // §20.5: the bit conversions read the operand's bits.
                    let v = match op.bit_cast(&self.vm_regs[*a as usize]) {
                        Some(v) => v,
                        None => {
                            let x = self.vm_regs[*a as usize].to_f64();
                            let y = self.vm_regs[*b as usize].to_f64();
                            Value::from_f64(op.apply(x, y))
                        }
                    };
                    self.vm_regs[*dest as usize] = v;
                }
                // §9.4.5, §10.4.2: `lhs <= #(d) rhs` to a whole variable,
                // scheduled as `exec_nba_value_assign` schedules it.
                Insn::NbaAssignDelayedReg(d) => {
                    let delay_val = self.vm_regs[d.delay_reg as usize].clone();
                    let value = self.vm_regs[d.value_reg as usize].clone();
                    self.exec_compiled_delayed_nba(d, &delay_val, value);
                }
                Insn::EvalExprFallback(b_eval_expr_fallback) => {let (payload, r, ctxw) = (&b_eval_expr_fallback.fallback, &b_eval_expr_fallback.dest, &b_eval_expr_fallback.width);
                    // Expression-level AST escape hatch: interpret one
                    // sub-expression; the rest of the statement stays
                    // compiled. Counted in the fallback_reason table so the
                    // remaining interpreter surface stays visible.
                    self.prof_fallback_insns += 1;
                    let (r, ctxw) = (*r as usize, *ctxw);
                    let v = if payload.2.is_empty() {
                        self.eval_expr_ctx(&payload.0, ctxw)
                    } else {
                        self.fb_eval_expr_with_locals(&payload.2, &payload.0, ctxw)
                    };
                    self.vm_regs[r] = v;
                    if self.profile_timing {
                        let ent = self
                            .prof_fallback_by_reason
                            .entry(payload.1.clone())
                            .or_insert((0u64, 0u64));
                        ent.0 += 1;
                    }
                    if self.finished {
                        break;
                    }
                }
                // §10.6.1, §10.6.2: a `release` or `deassign` with nothing to
                // lift, without the interpreter's set-up.
                Insn::StmtFallback(payload)
                    if payload.2.is_empty() && self.skip_idle_release(&payload.0) =>
                {
                    if self.finished {
                        break;
                    }
                }
                Insn::StmtFallback(payload) => {
                    self.prof_fallback_insns += 1;
                    // The `[PROF] fallback_reason` table's time and count, kept
                    // only when profiling: the clock and the reason's hash
                    // cost more than many of the statements they measure.
                    let t0 = self.profile_timing.then(std::time::Instant::now);
                    if payload.2.is_empty() {
                        self.exec_statement(&payload.0);
                    } else {
                        self.fb_exec_stmt_with_locals(&payload.2, &payload.0);
                    }
                    if let Some(t0) = t0 {
                        let elapsed = t0.elapsed().as_nanos() as u64;
                        let e = self
                            .prof_fallback_by_reason
                            .entry(payload.1.clone())
                            .or_insert((0u64, 0u64));
                        e.0 += 1;
                        e.1 += elapsed;
                    }
                    // §20.2: an AST system task can terminate this stream.
                    if self.finished {
                        break;
                    }
                }
                Insn::InitLocalColl(payload) => {
                    // class-perf: a function-local QUEUE/unsized-dynarray decl
                    // with no init. Register empty storage through the exact
                    // interpreter path (`exec_statement`→`exec_stmt_var_decl`),
                    // byte-identical to the old `VarDecl_local_coll` fallback,
                    // but under a DEDICATED opcode so the enclosing block is
                    // NOT pessimized by `has_forbidden`.
                    let s = payload.0.clone();
                    self.exec_statement(&s);
                }
                Insn::AssertImm(pred, data) => {
                    // #1920: immediate assertion — tally the site and, on
                    // failure, print the default report. Out of line (the
                    // `cov_count` precedent) so this loop stays as it is
                    // without assertions.
                    let v = self.vm_regs[*pred as usize].clone();
                    self.vm_assert_imm(&v, data);
                }
                Insn::QualViolation(d) => {
                    self.report_qual_violation(d.qual, d.is_case, d.overlap, d.span);
                }
                Insn::QualCheck(d) => {
                    let count = d
                        .regs
                        .iter()
                        .filter(|&&r| self.vm_regs[r as usize].is_true())
                        .count();
                    self.check_qual_violation(count, d.has_default, d.is_case, d.qual, d.span);
                }
                Insn::BlockingAssign(sig_id, val_reg, width) => {
                    let sig_id = &(*sig_id as usize);
                    let id = *sig_id;
                    // §10.6.1/§10.6.2: a `force`d or procedurally-continuously-
                    // `assign`ed target ignores ordinary procedural writes until
                    // release/deassign. The slow path's `write_sig!` already
                    // honors this, but the raw-bit fast path below writes
                    // `signal_table` directly — so an edge/procedural block's
                    // blocking assign overrode a force. Treat a forced target as
                    // already handled (drop the write on BOTH paths), except a
                    // variable forced only in part: its other bits take the
                    // store, through `write_sig!` on the slow path (§10.6.2).
                    let forced =
                        !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id);
                    let mut handled = forced && !self.partly_forced_variable(id);
                    // Fast inline path for <=64-bit signals (including 2-state
                    // targets, coercing X/Z -> 0 before change detection).
                    let dst_two_state = self.signal_two_state.get(id).copied().unwrap_or(false);
                    let src_ref = &self.vm_regs[*val_reg as usize];
                    if !forced
                        // Step 9e: width 0 (a class-handle signal — the plan
                        // widths of class formals are 0) must skip the raw-bit
                        // fast path: the mask degenerates to 0 and the write
                        // is silently dropped. The slow path stores the value
                        // untouched (fit_value_to_signal's w==0 rule), which
                        // is exactly what the AST does.
                        && *width > 0
                        && *width <= 64
                        && self.signal_widths[id] == *width
                        && !self.signal_real[id]
                        && !self.signal_is_string.get(id).copied().unwrap_or(false)
                        && !src_ref.is_real
                        && !src_ref.is_fill
                        && (src_ref.width >= *width || !src_ref.is_signed)
                    {
                        let dst_mask = if *width >= 64 {
                            u64::MAX
                        } else {
                            (1u64 << *width) - 1
                        };
                        let src_mask = if src_ref.width >= 64 {
                            u64::MAX
                        } else if src_ref.width == 0 {
                            0
                        } else {
                            (1u64 << src_ref.width) - 1
                        };
                        let (mut src_v, mut src_x) = src_ref.raw_bits_fast();
                        let eff_mask = dst_mask & src_mask;
                        src_v &= eff_mask;
                        src_x &= eff_mask;
                        if dst_two_state {
                            src_v &= !src_x;
                            src_x = 0;
                        }
                        let dst_ref = &self.signal_table[id];
                        let (dst_v, dst_x) = dst_ref.raw_bits_fast();
                        let dst_shape_ok = dst_ref.width == *width
                            && !dst_ref.is_real
                            && !dst_ref.is_fill
                            && dst_ref.is_signed == self.signal_signed[id];
                        if self.warn_x && self.time > 0 && !dst_two_state {
                            self.warn_x_note_bits(
                                id,
                                dst_v & dst_mask,
                                dst_x & dst_mask,
                                src_v,
                                src_x,
                            );
                        }
                        if dst_shape_ok
                            && src_v == (dst_v & dst_mask)
                            && src_x == (dst_x & dst_mask)
                        {
                            handled = true;
                        } else if self.signal_table[id].width == *width
                            && !self.signal_table[id].is_real
                            && !self.signal_table[id].is_fill
                            && self.signal_table[id].set_inline_bits(src_v, src_x)
                        {
                            self.sync_mirror(id);
                            self.signal_table[id].is_signed = self.signal_signed[id];
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                            self.after_signal_write(id);
                            handled = true;
                        }
                    }
                    if !handled {
                        let val = self.fit_value_to_signal(id, &self.vm_regs[*val_reg as usize]);
                        if forced {
                            // §23.3.3: before the compare (see
                            // `note_port_store`).
                            self.note_port_store(id, 0, &val, None);
                        }
                        if self.signal_table[id] != val {
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            write_sig!(self, id, val);
                            self.table_modified = true;
                        }
                    }
                }
                Insn::BlockingAssignString(sig_id, val_reg) => {
                    // §6.16 string store: `fit_value_to_signal` keeps the
                    // value's own width (string-aware), no fast masking path.
                    let id = *sig_id as usize;
                    let forced =
                        !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id);
                    if !forced {
                        let val = self.fit_value_to_signal(id, &self.vm_regs[*val_reg as usize]);
                        if self.signal_table[id] != val {
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            write_sig!(self, id, val);
                            self.table_modified = true;
                        }
                    }
                }
                Insn::BlockingAssignDelayed(d) if d.delay == BlockingAssignDelayedData::ANNOTATED => {
                    // §32.9: `delay_compiled_store` made this from a
                    // `BlockingAssign`.
                    let id = d.signal_id as usize;
                    let delay = self.sdf_delays.get(id).copied().unwrap_or(0);
                    if delay > 0 && self.time > 0 {
                        let val = self.fit_value_to_signal(id, &self.vm_regs[d.value_reg as usize]);
                        if self.signal_table[id] == val {
                            self.cancel_delayed(id);
                        } else if !self.delayed_update_pending_is(id, &val) {
                            self.schedule_delayed_transition(id, val, delay, None, None, false);
                        }
                    } else {
                        let width = self.signal_widths[id];
                        self.exec_insns(&[Insn::BlockingAssign(d.signal_id, d.value_reg, width)]);
                    }
                }
                Insn::BlockingAssignDelayed(b_blocking_assign_delayed) => {let (sig_id, val_reg, delay) = (&b_blocking_assign_delayed.signal_id, &b_blocking_assign_delayed.value_reg, &b_blocking_assign_delayed.delay);
                    // §10.3.3 pure explicit-`#N` whole-net continuous
                    // assignment, compiled to bytecode. Mirror the AST
                    // delayed branch exactly: normalize real<->integral, then
                    // compare against the CURRENT committed value for
                    // glitch/termination detection and either schedule the
                    // inertial transition or cancel a pending one (the
                    // scheduler owns the actual commit + downstream
                    // re-evaluation when it matures). No forced-signal check:
                    // a delayed CA never drives a forced target.
                    let id = *sig_id as usize;
                    self.note_late_driver(id);
                    let src = &self.vm_regs[*val_reg as usize];
                    let val = if self.signal_real[id] {
                        self.fit_value_to_signal(id, src)
                    } else if src.is_real {
                        Self::real_to_int(src.to_f64(), self.signal_widths[id])
                    } else {
                        self.two_state_fit(id, src.clone())
                    };
                    if self.signal_table[id] != val {
                        if !self.delayed_update_pending_is(id, &val) {
                            // Only a delay the source gives compiles to this
                            // store, so a zero one is `#0` (§4.9.1).
                            self.schedule_delayed_transition(id, val, *delay, None, None, true);
                        }
                    } else {
                        self.cancel_delayed(id);
                    }
                }
                Insn::BlockingAssignDelayedReg(d) => {
                    // §10.3.3: as `BlockingAssignDelayed`, with the delay
                    // evaluated on every execution, as the interpreter's
                    // `eval_driver_delays` does. A zero delay still goes
                    // through the scheduler, as it does there.
                    let id = d.signal_id as usize;
                    self.note_late_driver(id);
                    let delay_val = self.vm_regs[d.delay_reg as usize].clone();
                    let delay = apply_delay_mode(self.compiled_delay_ticks(
                        &delay_val,
                        id,
                        d.precision_diff,
                    ));
                    let src = &self.vm_regs[d.value_reg as usize];
                    let val = if self.signal_real[id] {
                        self.fit_value_to_signal(id, src)
                    } else if src.is_real {
                        Self::real_to_int(src.to_f64(), self.signal_widths[id])
                    } else {
                        self.two_state_fit(id, src.clone())
                    };
                    if self.signal_table[id] != val {
                        if !self.delayed_update_pending_is(id, &val) {
                            self.schedule_delayed_transition(id, val, delay, None, None, true);
                        }
                    } else {
                        self.cancel_delayed(id);
                    }
                }
                Insn::BlockingAssignDelayedSliceReg(d)
                    if d.precision_diff == BlockingAssignDelayedSliceRegData::ANNOTATED =>
                {
                    // §32.9: as above, from a `BlockingAssignRange`.
                    let id = d.signal_id as usize;
                    let (lo, width) = (u32::from(d.lo), u32::from(d.width));
                    if self.time > 0 && self.sdf_delays.get(id).is_some_and(|&t| t > 0) {
                        let value = self.vm_regs[d.value_reg as usize].resize(width);
                        self.schedule_delayed_bits(id, lo, width, &value, 0, None, None, false);
                    } else {
                        self.exec_insns(&[Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                            d.signal_id,
                            lo + width - 1,
                            lo,
                            d.value_reg,
                        ))]);
                    }
                }
                Insn::BlockingAssignDelayedSliceReg(d) => {
                    // §10.3.3: a constant select target with one run-time
                    // delay, as the interpreter's `schedule_delayed_cont_lhs`
                    // schedules it: one delay for every transition, merged
                    // into the net's pending update by the slice scheduler.
                    let id = d.signal_id as usize;
                    self.note_late_driver(id);
                    let delay_val = self.vm_regs[d.delay_reg as usize].clone();
                    let delay = apply_delay_mode(self.compiled_delay_ticks(
                        &delay_val,
                        id,
                        d.precision_diff,
                    ));
                    let (lo, width) = (u32::from(d.lo), u32::from(d.width));
                    let value = self.vm_regs[d.value_reg as usize].resize(width);
                    self.schedule_delayed_slice(id, lo, width, &value, delay, true);
                }
                Insn::BlockingAssignBitDyn(sig_id, idx_reg, val_reg) => {
                    let sig_id = &(*sig_id as usize);
                    // Hot path on c910: a single bit in some packed signal
                    // (e.g. `mem[i][7:0] = 0` after parser flatten). The
                    // previous version cloned the *entire* signal_table[id]
                    // — a wide signal can be many KB — just to flip one
                    // bit, then full-value compared to detect change. For
                    // wipe loops that touch thousands of cells per cycle
                    // this dominated allocator + memcpy time. Now: read
                    // current bit, skip the write if it matches; otherwise
                    // set in-place and mark dirty.
                    // §11.5.1: an x/z index modifies no bits. `to_u64` masks
                    // x bits to zero, so this cannot be folded into the range
                    // check below -- an unknown index looked like bit 0.
                    if let Some(idx) = dyn_bit_index(&self.vm_regs[*idx_reg as usize]) {
                        let id = *sig_id;
                        let bit = Self::coerce_bit_two_state(
                            self.vm_regs[*val_reg as usize].get_bit(0),
                            self.signal_two_state.get(id).copied().unwrap_or(false),
                        );
                        // §10.6.2: a forced signal keeps its forced value
                        // (this writes the table directly, past `write_sig!`),
                        // and a variable forced only in part takes the bit
                        // unless it is one of the forced ones.
                        let forced = !self.forced_signals.is_empty()
                            && self.forced_signals.contains_key(&id);
                        if forced {
                            if idx < self.signal_widths[id] as usize
                                && self.partly_forced_variable(id)
                            {
                                let mut piece = Value::new(1);
                                piece.set_bit(0, bit);
                                self.store_partly_forced(id, idx, &piece);
                            }
                        } else if idx < self.signal_widths[id] as usize {
                            let cur = self.signal_table[id].get_bit(idx);
                            if cur != bit {
                                self.signal_table[id].set_bit(idx, bit);
                                self.sync_mirror(id);
                                self.signal_table[id].is_signed = self.signal_signed[id];
                                if !self.dirty_signals[id] {
                                    self.dirty_signals[id] = true;
                                    self.dirty_list.push(id);
                                }
                                self.dirty_any = true;
                                self.table_modified = true;
                                self.after_signal_write(id);
                            }
                        }
                    }
                }
                Insn::BlockingAssignRange(b_blocking_assign_range1) => {let (sig_id, hi, lo, val_reg) = (&b_blocking_assign_range1.signal_id, &b_blocking_assign_range1.hi, &b_blocking_assign_range1.lo, &b_blocking_assign_range1.value_reg);
                    let sig_id = &(*sig_id as usize);
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    let w = high - low + 1;
                    let id = *sig_id;
                    let mut val = self.vm_regs[*val_reg as usize].resize(w);
                    if self.signal_two_state.get(id).copied().unwrap_or(false) && val.has_xz() {
                        val = val.to_two_state();
                    }
                    let sig_w = self.signal_widths[id];
                    let high_eff = high.min(sig_w.saturating_sub(1));
                    if oob_write_discard(high as i64, low as i64, sig_w) {
                        pc += 1;
                        continue;
                    }
                    // §10.6.2: a forced signal keeps its forced value. The
                    // whole-signal branch below drops the write in
                    // `write_sig!`; the partial ones write the table
                    // directly, so check here (one branch when nothing is
                    // forced, as in `write_sig!`). A variable forced only in
                    // part takes the store on its other bits.
                    if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
                        if self.partly_forced_variable(id) {
                            self.store_partly_forced(id, low as usize, &val);
                        }
                        pc += 1;
                        continue;
                    }
                    let copy_count = high_eff.saturating_add(1).saturating_sub(low) as usize;

                    if low == 0 && high_eff + 1 >= sig_w {
                        let mut v = val.resize_for_assign(sig_w);
                        v.is_signed = self.signal_signed[id];
                        if self.signal_table[id] != v {
                            write_sig!(self, id, v);
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                        }
                    } else if sig_w <= 64 && !self.signal_real[id] && low <= high_eff {
                        // `low > high_eff` means the select lies entirely
                        // ABOVE the signal's width — `high_eff` is clamped to
                        // `sig_w-1` but `low` is not. That happens when a
                        // declared width was itself clamped (a `[N*W-1:0]` wire
                        // over SANE_MAX_PACKED_WIDTH collapses to 1 bit) while
                        // the select still asks for high bits. Writing nothing
                        // is correct; computing `high_eff - low` underflows,
                        // panicking in debug and silently corrupting
                        // neighbouring bits in release.
                        let (src_v, src_x) = val.raw_bits_fast();
                        let (base_v, base_x) = self.signal_table[id].raw_bits_fast();
                        let (new_v, new_x) = Self::compose_inline_range_bits(
                            base_v, base_x, src_v, src_x, low, high_eff,
                        );
                        let mask_width = high_eff - low + 1;
                        let src_mask = if mask_width >= 64 {
                            u64::MAX
                        } else {
                            ((1u64 << mask_width) - 1) << low
                        };
                        if (base_v ^ new_v) & src_mask != 0 || (base_x ^ new_x) & src_mask != 0 {
                            self.signal_table[id].set_inline_bits(new_v, new_x);
                            self.sync_mirror(id);
                            self.signal_table[id].is_signed = self.signal_signed[id];
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                            self.after_signal_write(id);
                        }
                    } else {
                        let changed =
                            self.signal_table[id].copy_bits_from(low as usize, &val, 0, copy_count);
                        if changed {
                            self.signal_table[id].is_signed = self.signal_signed[id];
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                            self.after_signal_write(id);
                        }
                    }
                }
                Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn1) => {let (sig_id, hi_reg, lo_reg, val_reg) = (&b_blocking_assign_range_dyn1.signal_id, &b_blocking_assign_range_dyn1.hi_reg, &b_blocking_assign_range_dyn1.lo_reg, &b_blocking_assign_range_dyn1.value_reg);
                    let sig_id = &(*sig_id as usize);
                    // §11.5.1: an x/z bound discards the write.
                    let (Some(hi), Some(lo)) = (
                        self.vm_regs[*hi_reg as usize].to_index(),
                        self.vm_regs[*lo_reg as usize].to_index(),
                    ) else {
                        pc += 1;
                        continue;
                    };
                    // §11.5.1 with a negative base (`x[i +: 6]`, i = -1):
                    // labels below bit 0 are outside the vector, so the
                    // value's low bits are dropped and only the in-range
                    // window is written. Converting the bounds to u32 first
                    // wrapped -1 to 4294967295 and dropped the whole write.
                    let (low_i, high_i) = (hi.min(lo), hi.max(lo));
                    let width = self.signal_widths[*sig_id];
                    if oob_write_discard(high_i, low_i, width)
                        || high_i < 0 || low_i >= i64::from(width) || width == 0
                    {
                        pc += 1;
                        continue;
                    }
                    // Bound the temporary allocation by the destination width.
                    let below = low_i.saturating_neg().clamp(0, u32::MAX as i64) as u32;
                    let low = low_i.max(0) as u32;
                    let high = high_i.min(i64::from(width) - 1) as u32;
                    let w = high - low + 1;
                    let mut val = if below > 0 {
                        self.vm_regs[*val_reg as usize]
                            .shift_right(&Value::from_u64(below as u64, 32))
                            .resize(w)
                    } else {
                        self.vm_regs[*val_reg as usize].resize(w)
                    };
                    let id = *sig_id;
                    if self.signal_two_state.get(id).copied().unwrap_or(false) && val.has_xz() {
                        val = val.to_two_state();
                    }
                    // §10.6.2: a forced signal keeps its forced value, as in
                    // `BlockingAssignRange`.
                    if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
                        if self.partly_forced_variable(id) {
                            self.store_partly_forced(id, low as usize, &val);
                        }
                        pc += 1;
                        continue;
                    }
                    let sig_w = self.signal_widths[id];
                    let high_eff = high.min(sig_w.saturating_sub(1));
                    let copy_count = high_eff.saturating_add(1).saturating_sub(low) as usize;

                    if low == 0 && high_eff + 1 >= sig_w {
                        let mut v = val.resize_for_assign(sig_w);
                        v.is_signed = self.signal_signed[id];
                        if self.signal_table[id] != v {
                            write_sig!(self, id, v);
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                        }
                    } else if sig_w <= 64 && !self.signal_real[id] && low <= high_eff {
                        // `low > high_eff` means the select lies entirely
                        // ABOVE the signal's width — `high_eff` is clamped to
                        // `sig_w-1` but `low` is not. That happens when a
                        // declared width was itself clamped (a `[N*W-1:0]` wire
                        // over SANE_MAX_PACKED_WIDTH collapses to 1 bit) while
                        // the select still asks for high bits. Writing nothing
                        // is correct; computing `high_eff - low` underflows,
                        // panicking in debug and silently corrupting
                        // neighbouring bits in release.
                        let (src_v, src_x) = val.raw_bits_fast();
                        let (base_v, base_x) = self.signal_table[id].raw_bits_fast();
                        let (new_v, new_x) = Self::compose_inline_range_bits(
                            base_v, base_x, src_v, src_x, low, high_eff,
                        );
                        let mask_width = high_eff - low + 1;
                        let src_mask = if mask_width >= 64 {
                            u64::MAX
                        } else {
                            ((1u64 << mask_width) - 1) << low
                        };
                        if (base_v ^ new_v) & src_mask != 0 || (base_x ^ new_x) & src_mask != 0 {
                            self.signal_table[id].set_inline_bits(new_v, new_x);
                            self.sync_mirror(id);
                            self.signal_table[id].is_signed = self.signal_signed[id];
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                            self.after_signal_write(id);
                        }
                    } else {
                        let changed =
                            self.signal_table[id].copy_bits_from(low as usize, &val, 0, copy_count);
                        if changed {
                            self.signal_table[id].is_signed = self.signal_signed[id];
                            if !self.dirty_signals[id] {
                                self.dirty_signals[id] = true;
                                self.dirty_list.push(id);
                            }
                            self.dirty_any = true;
                            self.table_modified = true;
                            self.after_signal_write(id);
                        }
                    }
                }
                Insn::LoadArrayElem(b_load_array_elem2) => {let (dest, array_name, idx_reg) = (&b_load_array_elem2.dest, &b_load_array_elem2.array, &b_load_array_elem2.index_reg);
                    // Use the dense array_elem_ids Vec cache — eliminates
                    // the per-call `format!("{}[{}]", name, idx)` allocation
                    // and HashMap lookup, which alone cost ~500ns/call and
                    // dominated c910's per-cycle bytecode execution
                    // (thousands of array reads per clock). The cache is
                    // populated lazily by `get_array_elem_id` on first
                    // miss; subsequent calls are a Vec index away.
                    // §7.4.6 / §11.5.1: an UNKNOWN index reads x, NOT element 0.
                    // `to_u64()` returns None for an x/z value, and the old
                    // `unwrap_or(0)` silently read arr[0] — an AES S-box
                    // indexed by an uninitialized input returned real table
                    // data, so downstream logic resolved to a definite WRONG
                    // value instead of propagating x. A sentinel below `lo`
                    // makes the element resolve MISS, taking the existing
                    // out-of-range arm that already yields x.
                    let idx = {
                        let ir = &self.vm_regs[*idx_reg as usize];
                        // x/z index: force a resolve MISS so the existing
                        // out-of-range arm yields x. `to_u64()` masks x bits to
                        // ZERO and never returns None, so it cannot be used to
                        // detect this -- the old code silently read arr[0].
                        if ir.has_xz() {
                            i64::MIN
                        } else {
                            ir.to_u64().unwrap_or(0) as i64
                        }
                    };
                    if let Some(eid) = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        &self.array_first_id,
                        &self.signal_name_to_id,
                    ) {
                        // SoA read fast path (XEZIM_INLINE_BITS=1); with
                        // XEZIM_ARRAY_SOA_SHADOW=1 also assert coherence with
                        // the canonical signal_table before trusting it.
                        if is_packed_id(eid) {
                            if self.packed.is_wide(eid) {
                                self.vm_regs[*dest as usize] = self.packed.read(eid);
                            } else {
                                let (v, x, w, signed) = self.packed.raw_signed(eid);
                                vm_store(&mut self.vm_regs[*dest as usize], v, x, w, signed);
                            }
                        } else if eid < soa_len && self.soa_read_ok[eid] {
                            let [v, x] = self.signal_inline_bits[eid];
                            if self.soa_shadow {
                                let (cv, cx) = self.cell_read(eid).raw_bits_fast();
                                if v != cv || x != cx {
                                    eprintln!(
                                        "[SOA-SHADOW] LoadArrayElem mismatch eid={} inline=({:#x},{:#x}) table=({:#x},{:#x}) — aborting",
                                        eid, v, x, cv, cx
                                    );
                                    self.abort_run();
                                }
                            }
                            let (w, sg) = (self.signal_widths[eid], self.signal_signed[eid]);
                            vm_store(&mut self.vm_regs[*dest as usize], v, x, w, sg);
                        } else {
                            self.vm_regs[*dest as usize].copy_from(&self.signal_table[eid]);
                        }
                    } else {
                        // x/z or out-of-range index: x at the ELEMENT width.
                        let first_id = match array_name.as_ref() {
                            super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                                Some(*first_id)
                            }
                            super::bytecode::ArrayOperand::Named(name) => self
                                .array_first_id
                                .get(name.as_str())
                                .map(|&(first, _, _)| first),
                        };
                        let w = first_id
                            .filter(|id| is_packed_id(*id))
                            .map(|id| self.packed.width(id))
                            .unwrap_or_else(|| {
                                bytecode_array_elem_width(
                                    array_name,
                                    &self.array_first_id,
                                    &self.signal_table,
                                )
                            });
                        let two_state_elem = bytecode_array_is_two_state(
                            array_name,
                            &self.array_first_id,
                            Some(&self.signal_two_state),
                        );
                        if w > 64 {
                            self.vm_regs[*dest as usize] = if two_state_elem {
                                Value::zero(w)
                            } else {
                                Value::new(w)
                            };
                        } else {
                            let xm = if two_state_elem {
                                0
                            } else if w >= 64 {
                                u64::MAX
                            } else {
                                (1u64 << w) - 1
                            };
                            vm_store(&mut self.vm_regs[*dest as usize], 0, xm, w, false);
                        }
                    }
                }
                Insn::NbaAssignArray(b_nba_assign_array2) => {let (array_name, idx_reg, val_reg, width) = (&b_nba_assign_array2.array, &b_nba_assign_array2.index_reg, &b_nba_assign_array2.value_reg, &b_nba_assign_array2.width);
                    // §11.5.1: an x/z index selects no element: discarded.
                    let Some(idx) = self.vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    if let Some(eid) = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        &self.array_first_id,
                        &self.signal_name_to_id,
                    ) {
                        let val = self.vm_regs[*val_reg as usize].resize_for_assign(*width);
                        // §10.4.2 last-write-wins, THEN eval-time elision: an
                        // earlier NBA in this evaluation must be OVERWRITTEN,
                        // and the elision may only compare against the
                        // register when nothing is pending. Eliding on the
                        // register alone dropped a conditional override whose
                        // value happened to equal the CURRENT value while the
                        // unconditional default sat in the queue — a taken
                        // branch-to-self on the 4004 committed pc+2 (issue
                        // #142; every sibling arm already had this guard).
                        if is_packed_id(eid) {
                            // Issue #147: queue, do not commit — an NBA into
                            // a packed RAM must mature in the NBA region like
                            // any other, or a same-timestep reader in another
                            // edge block sees it a delta early.
                            let val = self.vm_regs[*val_reg as usize].resize_for_assign(*width);
                            if self.packed.is_wide(eid) {
                                self.queue_packed_wide_nba(eid, val);
                            } else {
                                let (bv, bx) = val.raw_bits_fast();
                                self.queue_packed_nba(eid, bv, bx);
                            }
                        } else if let Some(i) = self.nba_slot(eid) {
                            self.nba_fast[i].value = val;
                            self.nba_fast[i].mask = None;
                        } else {
                            // §10.4.2: NBA is the last assignment in the time
                            // step; schedule-time elision against stale
                            // signal_table removed; commit-time elision drops
                            // the no-op.
                            self.nba_fast_index.insert(eid, self.nba_fast.len());
                            self.nba_fast.push(NbaFast {
                                block_index: 0,
                                signal_id: eid,
                                value: val,
                                mask: None,
                            });
                        }
                    }
                }
                Insn::BlockingAssignArray(b_blocking_assign_array1) => {let (array_name, idx_reg, val_reg, width) = (&b_blocking_assign_array1.array, &b_blocking_assign_array1.index_reg, &b_blocking_assign_array1.value_reg, &b_blocking_assign_array1.width);
                    // §11.5.1: an x/z index selects no element: discarded.
                    let Some(idx) = self.vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    if let Some(eid) = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        &self.array_first_id,
                        &self.signal_name_to_id,
                    ) {
                        if is_packed_id(eid) {
                            let val = self.vm_regs[*val_reg as usize].resize_for_assign(*width);
                            if self.packed.is_wide(eid) {
                                self.packed_store_value(eid, &val);
                            } else {
                                let (bv, bx) = val.raw_bits_fast();
                                self.packed_store(eid, bv, bx);
                            }
                        } else {
                            let mut val = self.vm_regs[*val_reg as usize].resize_for_assign(*width);
                            // §6.11.2/§10.7: a 2-state element (`int a[4]`)
                            // stores x/z bits of the RHS as 0.
                            if self.signal_two_state[eid] {
                                val = val.to_two_state();
                            }
                            val.is_signed = self.signal_signed[eid];
                            if self.signal_table[eid] != val {
                                write_sig!(self, eid, val);
                                if !self.dirty_signals[eid] {
                                    self.dirty_signals[eid] = true;
                                    self.dirty_list.push(eid);
                                }
                                self.dirty_any = true;
                                self.table_modified = true;
                            }
                        }
                    }
                }
                Insn::NbaAssignArrayRange(b_nba_assign_array_range) => {let (array_name, idx_reg, hi_reg, lo_reg, val_reg) = (&b_nba_assign_array_range.array, &b_nba_assign_array_range.index_reg, &b_nba_assign_array_range.hi_reg, &b_nba_assign_array_range.lo_reg, &b_nba_assign_array_range.value_reg);
                    // §11.5.1: an x/z index selects no element: discarded.
                    let Some(idx) = self.vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    if let Some(eid) = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        &self.array_first_id,
                        &self.signal_name_to_id,
                    ) {
                        let (Some(hi), Some(lo)) = (
                            self.vm_regs[*hi_reg as usize].to_index().and_then(|i| u32::try_from(i).ok()),
                            self.vm_regs[*lo_reg as usize].to_index().and_then(|i| u32::try_from(i).ok()),
                        ) else {
                            pc += 1;
                            continue;
                        };
                        let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
                        let w = high - low + 1;
                        let val = self.vm_regs[*val_reg as usize].resize_for_assign(w);
                        if is_packed_id(eid) {
                            // Issue #147: no signal_widths/table slot for an
                            // arena id (the indexing below would panic).
                            // Compose the range into the PENDING queued value
                            // when one exists, else the cell, then queue.
                            let cell_w = self.packed.width(eid);
                            if oob_write_discard(high as i64, low as i64, cell_w) {
                                pc += 1;
                                continue;
                            }
                            let high_eff = high.min(cell_w.saturating_sub(1));
                            if self.packed.is_wide(eid) {
                                let mut cur = self
                                    .packed_wide_nba
                                    .iter()
                                    .rev()
                                    .find(|(i, _)| *i == eid)
                                    .map(|(_, v)| v.clone())
                                    .unwrap_or_else(|| self.packed.read(eid));
                                for bit_pos in low..=high_eff {
                                    cur.set_bit(
                                        bit_pos as usize,
                                        val.get_bit((bit_pos - low) as usize),
                                    );
                                }
                                self.queue_packed_wide_nba(eid, cur);
                            } else {
                                let (mut cv, mut cx) =
                                    match self.packed_nba.iter().find(|(i, _, _)| *i == eid) {
                                        Some(&(_, v, x)) => (v, x),
                                        None => {
                                            let (v, x, _) = self.packed.raw(eid);
                                            (v, x)
                                        }
                                    };
                                let (sv, sx) = val.raw_bits_fast();
                                cv = splice_bits(cv, sv, low, high_eff);
                                cx = splice_bits(cx, sx, low, high_eff);
                                self.queue_packed_nba(eid, cv, cx);
                            }
                            // Advance past the store (see the blocking arm):
                            // a bare `continue` re-ran this NBA forever.
                            pc += 1;
                            continue;
                        }
                        let sig_w = self.signal_widths[eid];
                        let high_eff = high.min(sig_w.saturating_sub(1));
                        if oob_write_discard(high as i64, low as i64, sig_w) {
                            pc += 1;
                            continue;
                        }

                        if low == 0 && high_eff + 1 >= sig_w {
                            // Whole-element write — §10.4.2 last-write-wins
                            // against a pending entry FIRST, then elide if
                            // same as the register. Same defect class as the
                            // NbaAssignArray arm (issue #142): eliding on the
                            // register alone dropped an override equal to the
                            // current value while an earlier NBA sat queued.
                            let mut v = val.resize_for_assign(sig_w);
                            v.is_signed = self.signal_signed[eid];
                            if let Some(i) = self.nba_slot(eid) {
                                self.nba_fast[i].value = v;
                                self.nba_fast[i].mask = None;
                            } else {
                                // §10.4.2: NBA is the last assignment in the
                                // time step; schedule-time elision against stale
                                // signal_table removed; commit-time elision
                                // drops the no-op.
                                self.nba_fast_index.insert(eid, self.nba_fast.len());
                                self.nba_fast.push(NbaFast {
                                    block_index: 0,
                                    signal_id: eid,
                                    value: v,
                                    mask: None,
                                });
                            }
                        } else {
                            if let Some(i) = self.nba_slot(eid) {
                                let target = &mut self.nba_fast[i].value;
                                for bit_pos in low..=high_eff {
                                    target.set_bit(
                                        bit_pos as usize,
                                        val.get_bit((bit_pos - low) as usize),
                                    );
                                }
                                // §10.4.2 partial NBA into an existing queue
                // entry: union this range into the pending mask (#1872 P1
                // item 5) so the commit writes both sets of bits.
                nba_mask_union_range(
                    &mut self.nba_fast[i],
                    self.signal_widths[eid],
                    low as i64,
                    high_eff as i64,
                );
                            } else {
                                // Compare FIRST (no clone): flop reloads usually match, and
                                // the unconditional clone of a wide signal (1 byte/bit Vec)
                                // was a top allocator cost on c910. Clone + merge only from
                                // the first differing bit.
                                let mut first_diff = None;
                                {
                                    let src = &self.signal_table[eid];
                                    for bit_pos in low..=high_eff {
                                        if src.get_bit(bit_pos as usize)
                                            != val.get_bit((bit_pos - low) as usize)
                                        {
                                            first_diff = Some(bit_pos);
                                            break;
                                        }
                                    }
                                }
                                if let Some(start) = first_diff {
                                    let mut new_val = self.signal_table[eid].clone();
                                    for bit_pos in start..=high_eff {
                                        new_val.set_bit(
                                            bit_pos as usize,
                                            val.get_bit((bit_pos - low) as usize),
                                        );
                                    }
                                    // §10.4.2 partial NBA: commit only the
                                    // written bits against the live vector.
                                    let nba_mask =
                                        nba_range_mask(sig_w, low as i64, high_eff as i64);
                                    self.nba_fast_index.insert(eid, self.nba_fast.len());
                                    self.nba_fast.push(NbaFast {
                                        block_index: 0,
                                        signal_id: eid,
                                        value: new_val,
                                        mask: Some(nba_mask),
                                    });
                                } else {
                                    // §10.4.2: the NBA is the last assignment in
                                    // the time step, so even a bit-range NBA must
                                    // be queued (commit-time elision drops a
                                    // genuine no-op) — a same-region blocking
                                    // write to those bits must be overridden.
                                    let mut new_val = self.signal_table[eid].clone();
                                    for bit_pos in low..=high_eff {
                                        new_val.set_bit(
                                            bit_pos as usize,
                                            val.get_bit((bit_pos - low) as usize),
                                        );
                                    }
                                    let nba_mask =
                                        nba_range_mask(sig_w, low as i64, high_eff as i64);
                                    self.nba_fast_index.insert(eid, self.nba_fast.len());
                                    self.nba_fast.push(NbaFast {
                                        block_index: 0,
                                        signal_id: eid,
                                        value: new_val,
                                        mask: Some(nba_mask),
                                    });
                                }
                            }
                        }
                    }
                }
                Insn::BlockingAssignArrayRange(b_blocking_assign_array_range) => {let (array_name, idx_reg, hi_reg, lo_reg, val_reg) = (&b_blocking_assign_array_range.array, &b_blocking_assign_array_range.index_reg, &b_blocking_assign_array_range.hi_reg, &b_blocking_assign_array_range.lo_reg, &b_blocking_assign_array_range.value_reg);
                    // §11.5.1: an x/z index selects no element: discarded.
                    let Some(idx) = self.vm_regs[*idx_reg as usize].to_index() else {
                        pc += 1;
                        continue;
                    };
                    if let Some(eid) = resolve_bytecode_array_elem(
                        array_name,
                        idx,
                        &self.array_first_id,
                        &self.signal_name_to_id,
                    ) {
                        let (Some(hi), Some(lo)) = (
                            self.vm_regs[*hi_reg as usize].to_index().and_then(|i| u32::try_from(i).ok()),
                            self.vm_regs[*lo_reg as usize].to_index().and_then(|i| u32::try_from(i).ok()),
                        ) else {
                            pc += 1;
                            continue;
                        };
                        let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
                        let w = high - low + 1;
                        let val = self.vm_regs[*val_reg as usize].resize(w);
                        if is_packed_id(eid) {
                            // Blocking splice into a packed cell — immediate,
                            // like assign_value's packed path; the per-signal
                            // indexing below would panic on the arena id.
                            let cell_w = self.packed.width(eid);
                            if oob_write_discard(high as i64, low as i64, cell_w) {
                                pc += 1;
                                continue;
                            }
                            let high_eff = high.min(cell_w.saturating_sub(1));
                            if self.packed.is_wide(eid) {
                                let mut cur = self.packed.read(eid);
                                for bit_pos in low..=high_eff {
                                    cur.set_bit(
                                        bit_pos as usize,
                                        val.get_bit((bit_pos - low) as usize),
                                    );
                                }
                                self.packed_store_value(eid, &cur);
                            } else {
                                let (mut cv, mut cx, _) = self.packed.raw(eid);
                                let (sv, sx) = val.raw_bits_fast();
                                cv = splice_bits(cv, sv, low, high_eff);
                                cx = splice_bits(cx, sx, low, high_eff);
                                self.packed_store(eid, cv, cx);
                            }
                            // Advance past the store: `continue` without it
                            // re-executed this instruction forever (the C906
                            // testbench's memory-image loop never finished
                            // with XEZIM_PACKED_MEM=1).
                            pc += 1;
                            continue;
                        }
                        let sig_w = self.signal_widths[eid];
                        let high_eff = high.min(sig_w.saturating_sub(1));
                        if oob_write_discard(high as i64, low as i64, sig_w) {
                            pc += 1;
                            continue;
                        }
                        // §10.6.2: a forced element keeps its forced value. The
                        // partial store below writes the table directly, past
                        // `write_sig!`, so check here as `BlockingAssignRange`
                        // does (one branch when nothing is forced), and store
                        // into the other bits of an element forced only in
                        // part as it does. A packed cell's own store keeps its
                        // force.
                        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&eid)
                        {
                            if self.partly_forced_variable(eid) {
                                self.store_partly_forced(eid, low as usize, &val);
                            }
                            pc += 1;
                            continue;
                        }

                        if low == 0 && high_eff + 1 >= sig_w {
                            let mut v = val.resize_for_assign(sig_w);
                            v.is_signed = self.signal_signed[eid];
                            if self.signal_table[eid] != v {
                                write_sig!(self, eid, v);
                                if !self.dirty_signals[eid] {
                                    self.dirty_signals[eid] = true;
                                    self.dirty_list.push(eid);
                                }
                                self.dirty_any = true;
                                self.table_modified = true;
                            }
                        } else {
                            let mut changed = false;
                            for bit_pos in low..=high_eff {
                                let src_bit = val.get_bit((bit_pos - low) as usize);
                                if self.signal_table[eid].get_bit(bit_pos as usize) != src_bit {
                                    self.signal_table[eid].set_bit(bit_pos as usize, src_bit);
                                    self.sync_mirror(eid);
                                    changed = true;
                                }
                            }
                            if changed {
                                self.signal_table[eid].is_signed = self.signal_signed[eid];
                                if !self.dirty_signals[eid] {
                                    self.dirty_signals[eid] = true;
                                    self.dirty_list.push(eid);
                                }
                                self.dirty_any = true;
                                self.table_modified = true;
                                self.after_signal_write(eid);
                            }
                        }
                    }
                }
                Insn::Move(d, s) => {
                    let d = *d as usize;
                    let s = *s as usize;
                    if d != s {
                        // An inline source is four scalars — read them out and
                        // the aliasing problem disappears, so neither
                        // `split_at_mut` nor its two bounds checks are needed.
                        let src = &self.vm_regs[s];
                        let hdr = if src.is_real || src.is_fill {
                            None
                        } else {
                            src.inline_bits()
                                .map(|(v, x)| (v, x, src.width, src.is_signed))
                        };
                        match hdr {
                            Some((v, x, w, sg)) => vm_store(&mut self.vm_regs[d], v, x, w, sg),
                            None => {
                                // Split-borrow so we can copy_from in place without cloning.
                                let (lo, hi) = if d < s {
                                    let (a, b) = self.vm_regs.split_at_mut(s);
                                    (&mut a[d], &b[0])
                                } else {
                                    let (a, b) = self.vm_regs.split_at_mut(d);
                                    (&mut b[0], &a[s])
                                };
                                lo.copy_from(hi);
                            }
                        }
                    }
                }
                Insn::SetSigned(reg) => {
                    self.vm_regs[*reg as usize].is_signed = true;
                }
                Insn::ClearSigned(reg) => {
                    self.vm_regs[*reg as usize].is_signed = false;
                }
                Insn::DropXz(reg) => drop_xz(&mut self.vm_regs[*reg as usize]),
                Insn::RealToInt(reg) => real_to_int_reg(&mut self.vm_regs[*reg as usize]),
                Insn::Pow(d, l, r) => {
                    self.vm_regs[*d as usize] =
                        self.vm_regs[*l as usize].power(&self.vm_regs[*r as usize]);
                }
                Insn::CovHit(c) => self.cov_count(*c),
                Insn::Nop => {}
            }
            pc += 1;
        }
        self.prof_insns_executed += local_count;
    }

    /// `Insn::StoreDynElem`: the interpreter's store of `op.lvalue` with the
    /// index register as its index (§7.5, §7.10). A member store inside the
    /// collection writes the element with the member's bits replaced, read
    /// as `load_dyn_elem` reads it — what the interpreter does for a member
    /// of a packed element (§7.2.1); outside it the interpreter's own member
    /// store decides.
    pub(super) fn store_dyn_elem(
        &mut self,
        op: &super::bytecode::DynStoreOp,
        idx_reg: super::bytecode::RegId,
        val_reg: super::bytecode::RegId,
    ) {
        let idx = self.vm_regs[idx_reg as usize].clone();
        let mut val = self.vm_regs[val_reg as usize].clone();
        let mut lvalue = &op.lvalue;
        if let Some(m) = &op.member {
            let inside = !idx.has_xz()
                && idx.to_i64().is_some_and(|i| {
                    i >= 0
                        && *self.spec_static_coll_key(&m.elem.name) == *m.elem.name
                        && (i as u64) < self.get_queue_size(&m.elem.name)
                });
            if inside {
                let mut elem = self.load_dyn_elem(&m.elem, idx_reg);
                if elem.width != m.elem.ctx_width {
                    elem = elem.resize(m.elem.ctx_width);
                }
                let piece = val.resize_for_assign(m.width);
                elem.copy_bits_from(m.offset as usize, &piece, 0, m.width as usize);
                val = elem;
            } else {
                lvalue = &m.lvalue;
            }
        }
        let saved = std::mem::replace(&mut self.vm_store_index, idx);
        self.assign_value(lvalue, &val);
        self.vm_store_index = saved;
    }

    /// `Insn::LoadDynElem`: element `idx_reg` of a design-scope dynamic array
    /// or queue, read as the interpreter reads it (§7.5, §7.10, §7.4.6). An
    /// index inside both the live size and the placeholder element cells
    /// reads its cell, as the interpreter's own first lookup does; anything
    /// else (an x index, past `size()`, past the cells) takes that same
    /// interpreter read.
    #[inline]
    pub(super) fn load_dyn_elem(
        &mut self,
        op: &super::bytecode::DynElemOp,
        idx_reg: super::bytecode::RegId,
    ) -> Value {
        let ir = &self.vm_regs[idx_reg as usize];
        if let Some((first, lo, hi)) = op.cells
            && !ir.has_xz()
            && let (Some(i), Some(ix)) = (ir.to_i64(), ir.to_index())
            && i >= 0
            && ix >= lo
            && ix <= hi
            && *self.spec_static_coll_key(&op.name) == *op.name
        {
            let size = match self.sig_get(&*op.size_key) {
                Some(v) => v.to_u64().unwrap_or(0),
                None => self.get_queue_size(&op.name),
            };
            // `get_queue_size`'s clamp of a garbage size.
            let size = if size > 1 << 26 { 0 } else { size };
            let eid = first + (ix - lo) as usize;
            if (i as u64) < size && !is_packed_id(eid) {
                let mut v = self.signal_table[eid].clone();
                if self.signal_signed[eid] {
                    v.is_signed = true;
                }
                return v;
            }
        }
        let idx_val = self.vm_regs[idx_reg as usize].clone();
        let store = self.spec_static_coll_key(&op.name).into_owned();
        self.coll_elem_read(&op.name, &store, idx_val, op.ctx_width)
    }
}

impl Simulator {
    fn vm_collection_store(&mut self, handle: usize, member: &str) -> Option<String> {
        if let Some(path) = member.strip_prefix("\0super:")
            && let Some((parent, n)) = path.rsplit_once('.')
        {
            if let Some(key) = self.shadowed_prop_key_in(parent, handle, n) {
                return Some(Self::handle_member_key(handle, &key));
            }
            return self.handle_collection_name(handle, n);
        }
        if member.contains('.') && handle != 0 {
            let name = format!("{handle}#{member}");
            return self.ensure_struct_member_coll(&name).then_some(name);
        }
        self.handle_collection_name(handle, member)
    }
}

impl Simulator {
    fn vm_fixed_cell_name(
        &self,
        key: &str,
        prefix: &[super::bytecode::RegId],
        last: super::bytecode::RegId,
    ) -> Option<String> {
        use std::fmt::Write as _;
        let mut out = key.to_owned();
        for r in prefix.iter().copied().chain(std::iter::once(last)) {
            let i = self.vm_regs[r as usize].to_index()?;
            write!(&mut out, "[{i}]").ok()?;
        }
        if let Some(bounds) = self.foreach_dims(key)
            && bounds.len() == prefix.len() + 1
            && prefix
                .iter()
                .copied()
                .chain(std::iter::once(last))
                .zip(bounds)
                .all(|(r, (a, b))| {
                    self.vm_regs[r as usize]
                        .to_index()
                        .is_some_and(|i| i >= a.min(b) && i <= a.max(b))
                })
        {
            return Some(out);
        }
        self.widths.contains_key(&out).then_some(out)
    }
}

impl Simulator {
    fn vm_push_row(&mut self, store: &str, indexed: bool, args: Vec<Value>) {
        use super::aggregate_assignments::PushedRow;
        if indexed {
            let Some(key) = self.assoc_key_from_val(store, &args[0]) else {
                return;
            };
            let row = Self::name_with_key(store, &key.to_canon_string());
            if !self.ensure_row(&row) {
                return;
            }
            let i = self.get_queue_size(&row);
            if self.queue_max_size_for(&row).is_some_and(|n| i >= n as u64) {
                return;
            }
            let val = self.fit_queue_push_elem(&row, args[1].clone());
            self.sig_insert(format!("{row}[{i}]"), val);
            self.set_queue_size(&row, i + 1);
            self.assoc_mark_compound(store, key, row.clone());
            self.touch_queue(&row);
        } else {
            let i = self.get_queue_size(store);
            if self
                .queue_max_size_for(store)
                .is_some_and(|n| i >= n as u64)
            {
                return;
            }
            self.set_queue_size(store, i + 1);
            self.store_pushed_row(&format!("{store}[{i}]"), PushedRow::Elements(args));
        }
        self.touch_queue(store);
        self.settle_after_proc_write();
    }
}
