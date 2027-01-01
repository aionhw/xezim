//! Frame arrays in compiled free functions (§6.21, §7.4, §7.5, §13.5).
//!
//! A function body that the free-function tier compiles may keep its
//! dynamic and two-dimensional array locals, and its array formals, in
//! frame-array slots of the activation (`Insn::FrameArray`) instead of the
//! interpreter's by-name storage. The admitted uses are element reads and
//! writes at full depth (`a[i]`, `a[i][j]`), `new[n]` of a dynamic
//! dimension (`a = new[n]`, `a[i] = new[n]`) and `size()` (`a.size()`,
//! `a[i].size()`). Any other use of such a name fails the compile, so the
//! body keeps running on the interpreter exactly as before.

use super::*;
use crate::ast::types::UnpackedDimension as UD;

/// A frame array of the body being compiled.
#[derive(Debug, Clone)]
pub(crate) struct FrameArrayVar {
    pub shape: FrameArrayShape,
    /// The element kind: `Real` or `Int`.
    pub elem: LocalKind,
    /// The element width (64 for a real).
    pub width: u32,
    pub signed: Option<bool>,
}

impl FrameArrayVar {
    fn depth(&self) -> usize {
        if self.shape.inner.is_some() { 2 } else { 1 }
    }

    fn is_real(&self) -> bool {
        matches!(self.elem, LocalKind::Real)
    }
}

/// Largest fixed dimension kept in a frame array.
const MAX_FIXED_LEN: i64 = 1 << 20;

impl BytecodeCompiler<'_> {
    /// The frame-array shape of a declaration with unpacked `dims` of
    /// element type `dt`, or `None` when it has another shape: more than
    /// two dimensions, a queue or associative dimension, a dimension that
    /// does not fold, or an element that is not a plain integral or `real`
    /// scalar.
    pub(super) fn frame_array_decl(
        &mut self,
        dt: &crate::ast::types::DataType,
        dims: &[UD],
        name: &str,
    ) -> Option<FrameArrayVar> {
        if dims.is_empty() || dims.len() > 2 {
            return None;
        }
        if self.decl_is_shortreal(dt, None) {
            return None;
        }
        let elem = self.local_kind_of(dt, None)?;
        let (width, signed, default) = match elem {
            LocalKind::Real => (64, None, Value::from_f64(0.0)),
            LocalKind::Int {
                width,
                signed,
                two_state,
            } => {
                if width == 0 || width != self.decl_width(dt) {
                    return None;
                }
                let mut v = if two_state {
                    Value::zero(width)
                } else {
                    Value::new(width)
                };
                v.is_signed = signed;
                (width, Some(signed), v)
            }
            _ => return None,
        };
        let mut dim = |d: &UD| -> Option<FrameArrayDim> {
            match d {
                UD::Unsized(_) => Some(FrameArrayDim { lo: 0, len: 0 }),
                UD::Range { left, right, .. } => {
                    let l = self.fold_select_i64(left)?;
                    let r = self.fold_select_i64(right)?;
                    let len = (l - r).abs().checked_add(1)?;
                    (len <= MAX_FIXED_LEN).then(|| FrameArrayDim {
                        lo: l.min(r),
                        len: len as u32,
                    })
                }
                UD::Expression { expr, .. } => {
                    let n = self.fold_select_i64(expr)?;
                    (n > 0 && n <= MAX_FIXED_LEN).then(|| FrameArrayDim {
                        lo: 0,
                        len: n as u32,
                    })
                }
                _ => None,
            }
        };
        let outer = dim(&dims[0])?;
        let inner = match dims.get(1) {
            Some(d) => Some(dim(d)?),
            None => None,
        };
        let slot = self.frame_array_slots;
        self.frame_array_slots = slot.checked_add(1)?;
        self.frame_array_names.insert(name.to_string());
        Some(FrameArrayVar {
            shape: FrameArrayShape {
                slot,
                outer,
                inner,
                default,
                name: name.into(),
            },
            elem,
            width,
            signed,
        })
    }

    /// `(array, indices)` when `e` names a frame array, possibly selected:
    /// the selects in source order, or `None` for a shape other than plain
    /// element selects (a part-select, a member).
    pub(super) fn frame_array_root<'e>(
        &self,
        e: &'e Expression,
    ) -> Option<(&FrameArrayVar, Option<Vec<&'e Expression>>)> {
        let mut cur = e;
        let mut rev: Vec<&'e Expression> = Vec::new();
        let mut plain = true;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    rev.push(index);
                    cur = expr;
                }
                ExprKind::RangeSelect(rs) => {
                    plain = false;
                    cur = &rs.expr;
                }
                ExprKind::Paren(x) => cur = x,
                ExprKind::Ident(h) => {
                    if h.root.is_some() || h.module_scoped || h.path.len() != 1 {
                        return None;
                    }
                    let seg = &h.path[0];
                    let var = self.frame_array_vars.get(seg.name.name.as_str())?;
                    let mut idx: Vec<&'e Expression> = seg.selects.iter().collect();
                    idx.extend(rev.into_iter().rev());
                    return Some((var, plain.then_some(idx)));
                }
                _ => return None,
            }
        }
    }

    /// The frame array whose element `e` reads at full depth.
    pub(super) fn frame_array_elem(&self, e: &Expression) -> Option<&FrameArrayVar> {
        if self.frame_array_vars.is_empty() {
            return None;
        }
        match self.frame_array_root(e)? {
            (var, Some(idx)) if idx.len() == var.depth() => Some(var),
            _ => None,
        }
    }

    /// Does `e` name a frame array (whole, selected or not)?
    pub(super) fn names_frame_array(&self, e: &Expression) -> bool {
        !self.frame_array_vars.is_empty() && self.frame_array_root(e).is_some()
    }

    /// Element read `a[i]` / `a[i][j]` of a frame array; any other read of
    /// one (the whole array, a row, a part-select) fails the compile.
    pub(super) fn compile_frame_array_read(&mut self, e: &Expression) -> Option<RegId> {
        let (var, idx) = self.frame_array_root(e)?;
        let var = var.clone();
        let Some(idx) = idx.filter(|idx| idx.len() == var.depth()) else {
            self.bail("frame_array_shape");
            return None;
        };
        let i = self.compile_expr(idx[0], 0)?;
        let j = match idx.get(1) {
            Some(x) => Some(self.compile_expr(x, 0)?),
            None => None,
        };
        let dest = self.alloc_reg();
        self.emit(Insn::FrameArray(Box::new(FrameArrayOp::Load {
            dest,
            i,
            j,
            shape: var.shape.clone(),
        })));
        if var.is_real() {
            self.local_kinds.insert(dest, LocalKind::Real);
        }
        Some(dest)
    }

    /// `a.size()` or `a[i].size()` of a frame array. `None` when `func` is
    /// no size call on one; `Some(None)` when the call fails the compile.
    pub(super) fn compile_frame_array_size(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<Option<RegId>> {
        if self.frame_array_vars.is_empty() {
            return None;
        }
        let (recv, method) = Self::coll_call_receiver(func)?;
        let recv = recv.into_owned();
        let (var, idx) = self.frame_array_root(&recv)?;
        let var = var.clone();
        let idx: Option<Vec<Expression>> = idx.map(|v| v.into_iter().cloned().collect());
        let row = match (method, args.len(), idx.as_deref()) {
            ("size", 0, Some([])) => None,
            ("size", 0, Some([i])) if var.depth() == 2 => {
                let Some(r) = self.compile_expr(i, 0) else {
                    return Some(None);
                };
                Some(r)
            }
            _ => {
                self.bail("frame_array_method");
                return Some(None);
            }
        };
        let dest = self.alloc_reg();
        self.emit(Insn::FrameArray(Box::new(FrameArrayOp::Size {
            dest,
            row,
            shape: var.shape.clone(),
        })));
        Some(Some(dest))
    }

    /// Is `func(args)` a size call on a frame array (an `int`, §7.5.2)?
    pub(super) fn is_frame_array_size_call(&self, func: &Expression) -> bool {
        if self.frame_array_vars.is_empty() {
            return false;
        }
        Self::coll_call_receiver(func)
            .is_some_and(|(recv, m)| m == "size" && self.frame_array_root(&recv).is_some())
    }

    /// A blocking assignment whose target names a frame array: an element
    /// store, or `new[n]` of a dynamic dimension. `None` when the target
    /// names none; `Some(false)` when the assignment fails the compile.
    pub(super) fn compile_frame_array_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<bool> {
        if self.frame_array_vars.is_empty() {
            return None;
        }
        let (var, idx) = self.frame_array_root(lvalue)?;
        let var = var.clone();
        let Some(idx) = idx else {
            self.bail("frame_array_target");
            return Some(false);
        };
        let idx: Vec<Expression> = idx.into_iter().cloned().collect();
        // §7.5.1: `new[n]` (without an initializer) of a dynamic dimension.
        if let Some(size) = Self::frame_array_new_size(rvalue) {
            let row = match idx.as_slice() {
                [] if var.shape.outer.is_dynamic() => None,
                [r] if var.shape.inner.is_some_and(|d| d.is_dynamic()) => {
                    let Some(r) = self.compile_expr(r, 0) else {
                        return Some(false);
                    };
                    Some(r)
                }
                _ => {
                    self.bail("frame_array_new");
                    return Some(false);
                }
            };
            let Some(size) = self.compile_expr(size, 0) else {
                return Some(false);
            };
            self.emit(Insn::FrameArray(Box::new(FrameArrayOp::New {
                size,
                row,
                shape: var.shape.clone(),
            })));
            return Some(true);
        }
        if idx.len() != var.depth() {
            self.bail("frame_array_target");
            return Some(false);
        }
        // §10.7: the element type converts the value. An integral element
        // from a real value keeps the interpreter's conversion.
        if !var.is_real() && self.value_may_be_real(rvalue) {
            self.bail("frame_array_real_to_int");
            return Some(false);
        }
        let ctx = if var.is_real() { 0 } else { var.width };
        let Some(v) = self.compile_expr(rvalue, ctx) else {
            return Some(false);
        };
        let Some(i) = self.compile_expr(&idx[0], 0) else {
            return Some(false);
        };
        let j = match idx.get(1) {
            Some(x) => match self.compile_expr(x, 0) {
                Some(r) => Some(r),
                None => return Some(false),
            },
            None => None,
        };
        let value = self.alloc_reg();
        self.emit(Insn::Move(value, v));
        if var.is_real() {
            self.emit_to_real(value);
        } else {
            self.emit(Insn::Resize(value, var.width));
            self.local_kinds.insert(value, var.elem);
            self.emit_local_fit(value);
            self.emit_elem_sign(value, var.signed);
        }
        self.emit(Insn::FrameArray(Box::new(FrameArrayOp::Store {
            i,
            j,
            value,
            shape: var.shape.clone(),
        })));
        Some(true)
    }

    /// The size of a `new[n]` right-hand side without an initializer.
    fn frame_array_new_size(rvalue: &Expression) -> Option<&Expression> {
        let ExprKind::Call(call) = &rvalue.kind else {
            return None;
        };
        let is_new = matches!(&call.func.kind,
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1
                && h.path[0].name.name == "new" && h.path[0].selects.is_empty());
        (is_new && call.args.len() == 1).then(|| &call.args[0])
    }

    /// A local array declaration: a frame array when frame arrays are on,
    /// the declaration has a dynamic dimension or two dimensions, and no
    /// initializer. `None` leaves the declaration to the other paths.
    pub(super) fn compile_frame_array_decl(
        &mut self,
        data_type: &crate::ast::types::DataType,
        lifetime: &Option<crate::ast::types::Lifetime>,
        decl: &crate::ast::stmt::VarDeclarator,
    ) -> Option<bool> {
        if !self.allow_frame_arrays || decl.dimensions.is_empty() || decl.init.is_some() {
            return None;
        }
        if matches!(lifetime, Some(crate::ast::types::Lifetime::Static)) {
            return None;
        }
        let any_dynamic = decl.dimensions.iter().any(|d| matches!(d, UD::Unsized(_)));
        if !any_dynamic && decl.dimensions.len() < 2 {
            return None;
        }
        let name = decl.name.name.as_str();
        if self.local_var_regs.contains_key(name) || self.local_array_regs.contains_key(name) {
            return None;
        }
        let var = self.frame_array_decl(data_type, &decl.dimensions, name)?;
        self.emit(Insn::FrameArray(Box::new(FrameArrayOp::Init(
            var.shape.clone(),
        ))));
        self.frame_array_vars.insert(name.to_string(), var);
        Some(true)
    }

    /// Bind the plan's array formals as frame arrays (the runtime fills
    /// them at entry). False when one has a shape frame arrays do not take.
    pub(super) fn bind_frame_array_formals(&mut self) -> bool {
        for name in std::mem::take(&mut self.frame_array_formals) {
            let Some(port) = self
                .method_formal_types
                .and_then(|ports| ports.iter().find(|p| p.name.name == name))
            else {
                self.bail("frame_array_formal");
                return false;
            };
            let (dt, dims) = (port.data_type.clone(), port.dimensions.clone());
            self.local_var_regs.remove(&name);
            let Some(var) = self.frame_array_decl(&dt, &dims, &name) else {
                self.bail("frame_array_formal");
                return false;
            };
            self.frame_array_vars.insert(name, var);
        }
        true
    }

    /// Can the compiled block run with its frame arrays? A call that hands
    /// a local collection to its callee by name (`ref_locals`) cannot name
    /// one. With a `ref` frame-array formal (`ref_formal`) the block works
    /// on a copy of the actual until it returns (§13.5.2), so nothing it
    /// runs may reach the actual another way: no design variable access,
    /// no interpreted part, and calls only to functions whose result
    /// depends on their arguments alone.
    pub(crate) fn frame_array_block_ok(&self, block: &CompiledBlock, ref_formal: bool) -> bool {
        if self.frame_array_names.is_empty() {
            return true;
        }
        for insn in &block.instructions {
            if let Insn::CallFreeFunction(d) = insn {
                if d.ref_locals
                    .iter()
                    .any(|(_, n)| self.frame_array_names.contains(n))
                {
                    return false;
                }
                if ref_formal {
                    let name: &str = &d.func.0;
                    let pure = d.scope.is_none()
                        && self
                            .functions
                            .and_then(|f| f.get(name))
                            .is_some_and(|fd| self.fn_is_pure_in(fd, name));
                    if !pure {
                        return false;
                    }
                }
                continue;
            }
            if ref_formal
                && (insn.carries_sig_id()
                    || matches!(
                        insn,
                        Insn::StmtFallback(..)
                            | Insn::EvalExprFallback(..)
                            | Insn::InitLocalColl(..)
                            | Insn::CallMethod(..)
                            | Insn::CallScopedMethod(..)
                            | Insn::CallStaticScoped(..)
                            | Insn::CallCollMethod(..)
                            | Insn::ConstructObject(..)
                            | Insn::LoadClassMember(..)
                            | Insn::StoreClassMember(..)
                            | Insn::LoadClassStatic(..)
                            | Insn::StoreClassStatic(..)
                            | Insn::LoadCollElem(..)
                            | Insn::StoreCollElem(..)
                            | Insn::LoadArrayElem(..)
                            | Insn::NbaAssignArray(..)
                            | Insn::BlockingAssignArray(..)
                            | Insn::NbaAssignArrayRange(..)
                            | Insn::BlockingAssignArrayRange(..)
                            | Insn::LoadDynElem(..)
                            | Insn::StoreDynElem(..)
                            | Insn::QueuePop(..)
                            | Insn::LoadVifSignal(..)
                            | Insn::LoadProcessLocal(..)
                    ))
            {
                return false;
            }
        }
        true
    }

    /// `var = f(args)` for an unpacked-struct variable of the body kept in
    /// leaf locals (`struct_leaf_vars`). None when `lvalue` names none;
    /// `Some(false)` when the assignment fails the compile.
    pub(super) fn compile_struct_var_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<bool> {
        if self.struct_leaf_vars.is_empty() {
            return None;
        }
        let ExprKind::Ident(h) = &lvalue.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let leaves = self
            .struct_leaf_vars
            .iter()
            .find(|(n, _)| *n == h.path[0].name.name)?
            .1
            .clone();
        let ExprKind::Call(call) = &rvalue.kind else {
            self.bail("struct_var_assign_shape");
            return Some(false);
        };
        Some(self.compile_struct_call_into(&call.func, &call.args, &leaves))
    }

    /// Inline the struct-returning call `func(args)` once and store each of
    /// its members into the leaf local of the same member (§7.2, §10.7).
    pub(super) fn compile_struct_call_into(
        &mut self,
        func: &Expression,
        args: &[Expression],
        leaves: &[(String, String, LocalKind)],
    ) -> bool {
        let Some(outputs) = self.compile_struct_call_multi(func, args) else {
            self.bail("struct_call_inline");
            return false;
        };
        if outputs.len() != leaves.len() {
            self.bail("struct_call_members");
            return false;
        }
        let mut moves = Vec::with_capacity(leaves.len());
        for (m, local, kind) in leaves {
            let Some((_, reg, is_real, _)) = outputs.iter().find(|(om, ..)| om == m) else {
                self.bail("struct_call_members");
                return false;
            };
            let Some(&(dest, _)) = self.local_var_regs.get(local.as_str()) else {
                self.bail("struct_call_members");
                return false;
            };
            moves.push((dest, *reg, *is_real, *kind));
        }
        // Every member is computed before any leaf is written.
        for (dest, reg, is_real, kind) in moves {
            self.emit(Insn::Move(dest, reg));
            match kind {
                LocalKind::Real => {
                    if !is_real {
                        self.emit_to_real(dest);
                    }
                }
                LocalKind::Int { width, .. } => {
                    if is_real {
                        self.emit(Insn::RealToInt(dest));
                    }
                    self.emit(Insn::Resize(dest, width));
                    self.emit_local_fit(dest);
                }
                _ => {}
            }
        }
        true
    }
}
