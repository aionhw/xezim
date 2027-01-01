//! Frame arrays: the automatic unpacked arrays of a compiled function
//! activation (§6.21, §7.4, §7.5, §13.5).
//!
//! A compiled free-function body keeps each array local and each array
//! formal it can lower in a slot of `Simulator::frame_arrays`, a plain
//! vector of element values owned by the activation. Element reads and
//! writes, `new[n]` and `size()` then cost a vector access instead of a
//! by-name store lookup per element. A formal is copied in from the
//! storage the argument binder filled when the activation starts and,
//! for an `output`, `inout` or `ref` formal, copied back to it before the
//! interpreter's epilogue writes it to the actual (§13.5.1, §13.5.2).

use super::*;
use crate::compiler::bytecode::{FrameArrayDim, FrameArrayOp, FrameArrayShape, RegId};

/// The elements of one frame array: one dimension, or rows of a second.
#[derive(Debug, Clone)]
pub(crate) enum FrameArr {
    One(Vec<Value>),
    Two(Vec<Vec<Value>>),
}

impl Default for FrameArr {
    fn default() -> Self {
        FrameArr::One(Vec::new())
    }
}

/// An index register's value as a signed position: `None` for an index
/// with x or z bits, or one that does not fit (§7.4.6, §7.5).
#[inline]
pub(crate) fn frame_arr_index(v: &Value) -> Option<i64> {
    if v.is_real {
        return None;
    }
    if v.has_xz() {
        return None;
    }
    if v.is_signed {
        v.to_i64()
    } else {
        v.to_u64().and_then(|u| i64::try_from(u).ok())
    }
}

/// Offset of `idx` in a dimension holding `n` elements now: `idx - lo` for
/// a fixed dimension, `idx` for a dynamic one; `None` outside it.
#[inline]
fn dim_offset(dim: &FrameArrayDim, n: usize, idx: i64) -> Option<usize> {
    let off = if dim.is_dynamic() {
        idx
    } else {
        idx.checked_sub(dim.lo)?
    };
    if off < 0 {
        return None;
    }
    let off = off as usize;
    (off < n).then_some(off)
}

/// The value a frame array of `shape` holds when declared (§6.8, §7.4,
/// §7.5): every element of a fixed dimension at its default, a dynamic
/// dimension empty.
pub(crate) fn frame_arr_initial(shape: &FrameArrayShape) -> FrameArr {
    let row = |d: &FrameArrayDim| -> Vec<Value> { vec![shape.default.clone(); d.len as usize] };
    match &shape.inner {
        None => FrameArr::One(row(&shape.outer)),
        Some(inner) => FrameArr::Two(vec![row(inner); shape.outer.len as usize]),
    }
}

impl Simulator {
    /// Executes one `Insn::FrameArray` operation of the running block.
    pub(super) fn exec_frame_array(&mut self, op: &FrameArrayOp) {
        match op {
            FrameArrayOp::Init(shape) => {
                let init = frame_arr_initial(shape);
                if let Some(slot) = self.frame_arrays.get_mut(shape.slot as usize) {
                    *slot = init;
                }
            }
            FrameArrayOp::Load { dest, i, j, shape } => {
                let v = self.frame_arr_read(shape, *i, *j);
                self.vm_regs[*dest as usize] = v;
            }
            FrameArrayOp::Store { i, j, value, shape } => {
                let iv = frame_arr_index(&self.vm_regs[*i as usize]);
                let jv = j.map(|j| frame_arr_index(&self.vm_regs[j as usize]));
                let val = self.vm_regs[*value as usize].clone();
                let Some(arr) = self.frame_arrays.get_mut(shape.slot as usize) else {
                    return;
                };
                // §7.4.6, §7.5: a write to an invalid index is ignored.
                let Some(iv) = iv else { return };
                match (arr, jv) {
                    (FrameArr::One(v), None) => {
                        if let Some(o) = dim_offset(&shape.outer, v.len(), iv) {
                            v[o] = val;
                        }
                    }
                    (FrameArr::Two(rows), Some(Some(jv))) => {
                        if let Some(o) = dim_offset(&shape.outer, rows.len(), iv) {
                            let row = &mut rows[o];
                            let inner = shape.inner.as_ref().expect("two-dimensional shape");
                            if let Some(k) = dim_offset(inner, row.len(), jv) {
                                row[k] = val;
                            }
                        }
                    }
                    _ => {}
                }
            }
            FrameArrayOp::New { size, row, shape } => {
                let nv = self.vm_regs[*size as usize].clone();
                let Some(n) = self.frame_arr_new_size(&nv, &shape.name) else {
                    return;
                };
                let rv = row.map(|r| frame_arr_index(&self.vm_regs[r as usize]));
                let Some(arr) = self.frame_arrays.get_mut(shape.slot as usize) else {
                    return;
                };
                match (arr, rv, &shape.inner) {
                    // `a = new[n]` on a one-dimensional dynamic array.
                    (FrameArr::One(v), None, None) => {
                        *v = vec![shape.default.clone(); n];
                    }
                    // `a = new[n]` on a dynamic array of rows: every row
                    // starts at the row type's initial value.
                    (FrameArr::Two(rows), None, Some(inner)) => {
                        *rows = vec![vec![shape.default.clone(); inner.len as usize]; n];
                    }
                    // `a[r] = new[n]` on a dynamic row.
                    (FrameArr::Two(rows), Some(Some(r)), Some(_)) => {
                        if let Some(o) = dim_offset(&shape.outer, rows.len(), r) {
                            rows[o] = vec![shape.default.clone(); n];
                        }
                    }
                    _ => {}
                }
            }
            FrameArrayOp::Size { dest, row, shape } => {
                let rv = row.map(|r| frame_arr_index(&self.vm_regs[r as usize]));
                let n = match (self.frame_arrays.get(shape.slot as usize), rv) {
                    (Some(FrameArr::One(v)), None) => v.len(),
                    (Some(FrameArr::Two(rows)), None) => rows.len(),
                    (Some(FrameArr::Two(rows)), Some(Some(r))) => {
                        dim_offset(&shape.outer, rows.len(), r).map_or(0, |o| rows[o].len())
                    }
                    _ => 0,
                };
                let mut v = Value::from_u64(n as u64 & 0xFFFF_FFFF, 32);
                v.is_signed = true;
                self.vm_regs[*dest as usize] = v;
            }
        }
    }

    /// Element `[i]` or `[i][j]` of a frame array, or the element default
    /// for an index outside it (§7.4.6, §7.5).
    #[inline]
    fn frame_arr_read(&self, shape: &FrameArrayShape, i: RegId, j: Option<RegId>) -> Value {
        let elem = (|| {
            let iv = frame_arr_index(&self.vm_regs[i as usize])?;
            match (self.frame_arrays.get(shape.slot as usize)?, j) {
                (FrameArr::One(v), None) => {
                    dim_offset(&shape.outer, v.len(), iv).map(|o| v[o].clone())
                }
                (FrameArr::Two(rows), Some(j)) => {
                    let jv = frame_arr_index(&self.vm_regs[j as usize])?;
                    let row = &rows[dim_offset(&shape.outer, rows.len(), iv)?];
                    let k = dim_offset(shape.inner.as_ref()?, row.len(), jv)?;
                    Some(row[k].clone())
                }
                _ => None,
            }
        })();
        elem.unwrap_or_else(|| shape.default.clone())
    }

    /// The element count of `new[n]`, or `None` (with the interpreter's
    /// diagnostic) for a size that is x/z, negative or too large (§7.5.1).
    fn frame_arr_new_size(&mut self, nv: &Value, name: &str) -> Option<usize> {
        const MAX_DYN_ARRAY_SIZE: u64 = 1 << 28;
        let nv = if nv.is_real {
            // §6.12.2: a real size converts to an integer.
            let f = nv.to_f64().round();
            let mut v = Value::from_u64(f.abs() as u64, 64);
            if f < 0.0 {
                v = Value::from_u64((f as i64) as u64, 64);
            }
            v.is_signed = true;
            v
        } else {
            nv.clone()
        };
        if nv.has_xz() {
            self.emit_severity_text(
                "Error",
                &format!("Invalid X/Z size in new[] for '{}'", name),
            );
            return None;
        }
        if nv.is_signed && nv.to_i64().is_some_and(|i| i < 0) {
            self.emit_severity_text("Error", &format!("Negative size in new[] for '{}'", name));
            return None;
        }
        let Some(n) = nv.to_u64() else {
            self.emit_severity_text(
                "Error",
                &format!(
                    "Invalid negative or out-of-range size in new[] for '{}'",
                    name
                ),
            );
            return None;
        };
        if n > MAX_DYN_ARRAY_SIZE {
            self.emit_severity_text(
                "Error",
                &format!(
                    "Dynamic array size {} in new[] for '{}' exceeds limit",
                    n, name
                ),
            );
            return None;
        }
        Some(n as usize)
    }

    /// May the unpacked formal `port` of the free function planned under
    /// `cname` be a frame array? One or two dimensions, each dynamic or
    /// of constant size, over a `real` or plain integral element; the
    /// compiler settles the rest and declines the whole body otherwise.
    pub(super) fn frame_array_formal_ok(
        &self,
        cname: &str,
        port: &crate::ast::decl::FunctionPort,
    ) -> bool {
        use crate::ast::types::{DataType as DT, RealType, UnpackedDimension as UD};
        if !cname.starts_with("__free_fn__")
            || port.dimensions.is_empty()
            || port.dimensions.len() > 2
        {
            return false;
        }
        if !port
            .dimensions
            .iter()
            .all(|d| matches!(d, UD::Unsized(_) | UD::Range { .. } | UD::Expression { .. }))
        {
            return false;
        }
        if self
            .named_type_unpacked_dims(&port.data_type)
            .is_some_and(|dims| !dims.is_empty())
        {
            return false;
        }
        match Self::resolve_type_ref(&port.data_type, &self.module.typedef_types) {
            DT::Real { kind, .. } => !matches!(kind, RealType::ShortReal),
            DT::IntegerAtom { .. } => true,
            DT::IntegerVector { dimensions, .. } => dimensions.len() <= 1,
            _ => false,
        }
    }

    /// The frame arrays of an activation about to run a block that uses
    /// `shapes`: each frame-array formal read from the storage the argument
    /// binder filled (an `output` formal starts at its initial value,
    /// §13.5.2), every other slot empty until its declaration runs. `None`
    /// when two written formals share one actual, which a pair of copies
    /// could not alias (§13.5.2).
    pub(super) fn frame_arrays_enter(
        &mut self,
        shapes: &[Option<FrameArrayShape>],
        formals: &[(usize, PortDirection)],
        ports: &[crate::ast::decl::FunctionPort],
    ) -> Option<(Vec<FrameArr>, Vec<Option<FrameArr>>)> {
        let mut fa: Vec<FrameArr> = vec![FrameArr::default(); shapes.len()];
        // The entry values of the `inout` and `ref` formals: only what the
        // body changed is written back.
        let mut entry: Vec<Option<FrameArr>> = vec![None; shapes.len()];
        let mut written: Vec<String> = Vec::new();
        for (k, &(pi, dir)) in formals.iter().enumerate() {
            let Some(Some(shape)) = shapes.get(k) else {
                continue;
            };
            let name = ports.get(pi)?.name.name.as_str();
            if dir != PortDirection::Input {
                let key = self.frame_arr_key(name);
                if written.contains(&key) {
                    return None;
                }
                written.push(key);
            }
            fa[k] = if dir == PortDirection::Output {
                frame_arr_initial(shape)
            } else {
                self.frame_arr_copy_in(name, shape)
            };
            if matches!(dir, PortDirection::Inout | PortDirection::Ref) {
                entry[k] = Some(fa[k].clone());
            }
        }
        Some((fa, entry))
    }

    /// Copy the written frame-array formals of a finished activation back
    /// to the binder's storage, through the interpreter's own assignments.
    pub(super) fn frame_arrays_exit(
        &mut self,
        fa: Vec<FrameArr>,
        entry: Vec<Option<FrameArr>>,
        shapes: &[Option<FrameArrayShape>],
        formals: &[(usize, PortDirection)],
        ports: &[crate::ast::decl::FunctionPort],
    ) {
        for (k, &(pi, dir)) in formals.iter().enumerate() {
            if dir == PortDirection::Input {
                continue;
            }
            let (Some(Some(shape)), Some(arr), Some(port)) =
                (shapes.get(k), fa.get(k), ports.get(pi))
            else {
                continue;
            };
            self.frame_arr_copy_out(
                &port.name.name,
                shape,
                arr,
                entry.get(k).and_then(|e| e.as_ref()),
            );
        }
    }

    /// The storage key of the collection formal `name` in this activation.
    fn frame_arr_key(&self, name: &str) -> String {
        self.dyn_name_lookup(name)
            .map(str::to_string)
            .unwrap_or_else(|| name.to_string())
    }

    /// The indices of one dimension holding `n` elements now.
    fn frame_arr_indices(dim: &FrameArrayDim, n: usize) -> std::ops::Range<i64> {
        if dim.is_dynamic() {
            0..n as i64
        } else {
            dim.lo..dim.lo + dim.len as i64
        }
    }

    /// Read the formal `name` into a frame array of `shape`, element by
    /// element as the interpreted body would read it.
    fn frame_arr_copy_in(&mut self, name: &str, shape: &FrameArrayShape) -> FrameArr {
        let key = self.frame_arr_key(name);
        let base = frame_arr_name_expr(name);
        let outer_n = if shape.outer.is_dynamic() {
            self.get_queue_size(&key) as usize
        } else {
            shape.outer.len as usize
        };
        match &shape.inner {
            None => {
                let mut v = Vec::with_capacity(outer_n);
                let mut buf = String::with_capacity(key.len() + 8);
                for i in Self::frame_arr_indices(&shape.outer, outer_n) {
                    frame_arr_elem_key(&mut buf, &key, i);
                    let x = self.frame_arr_elem_in(&buf, &base, &[i]);
                    v.push(frame_arr_fit(&shape.default, x));
                }
                FrameArr::One(v)
            }
            Some(inner) => {
                let mut rows = Vec::with_capacity(outer_n);
                for (r, i) in Self::frame_arr_indices(&shape.outer, outer_n).enumerate() {
                    let row_key = if shape.outer.is_dynamic() {
                        format!("{key}[{r}]")
                    } else {
                        format!("{key}[{i}]")
                    };
                    let inner_n = if inner.is_dynamic() {
                        self.get_queue_size(&row_key) as usize
                    } else {
                        inner.len as usize
                    };
                    let mut row = Vec::with_capacity(inner_n);
                    let mut buf = String::with_capacity(row_key.len() + 8);
                    for j in Self::frame_arr_indices(inner, inner_n) {
                        frame_arr_elem_key(&mut buf, &row_key, j);
                        let x = self.frame_arr_elem_in(&buf, &base, &[i, j]);
                        row.push(frame_arr_fit(&shape.default, x));
                    }
                    rows.push(row);
                }
                FrameArr::Two(rows)
            }
        }
    }

    /// One element of a bound formal: the value stored under `elem_key`, as
    /// the argument binder stored it, else the interpreter's read of
    /// `base[idx..]`.
    fn frame_arr_elem_in(&mut self, elem_key: &str, base: &Expression, idx: &[i64]) -> Value {
        if let Some(v) = self.get_signal_value_by_name(elem_key) {
            return v;
        }
        let mut e = base.clone();
        for &i in idx {
            e = frame_arr_index_expr(e, i);
        }
        self.eval_expr(&e)
    }

    /// Write a frame array back to the formal `name`: `new[n]` where a
    /// dynamic dimension's size changed, then every element, each as the
    /// interpreted body would assign it (an element whose value did not
    /// change is not written again).
    fn frame_arr_copy_out(
        &mut self,
        name: &str,
        shape: &FrameArrayShape,
        arr: &FrameArr,
        entry: Option<&FrameArr>,
    ) {
        // The storage still holds the entry value: write only the elements
        // that differ from it (an unchanged array writes nothing).
        let same = |a: Option<&Value>, b: &Value| {
            a.is_some_and(|a| {
                if shape.default.is_real {
                    a.is_real && b.is_real && a.to_f64().to_bits() == b.to_f64().to_bits()
                } else {
                    a == b
                }
            })
        };
        let entry_one = |o: usize| match entry {
            Some(FrameArr::One(v)) => v.get(o),
            _ => None,
        };
        let entry_two = |r: usize, c: usize| match entry {
            Some(FrameArr::Two(rows)) => rows.get(r).and_then(|row| row.get(c)),
            _ => None,
        };
        let key = self.frame_arr_key(name);
        let base = frame_arr_name_expr(name);
        let outer_len = match arr {
            FrameArr::One(v) => v.len(),
            FrameArr::Two(rows) => rows.len(),
        };
        let mut renewed = false;
        if shape.outer.is_dynamic() && self.get_queue_size(&key) as usize != outer_len {
            self.exec_statement(&frame_arr_new_stmt(base.clone(), outer_len));
            renewed = true;
        }
        match arr {
            FrameArr::One(v) => {
                for (o, i) in Self::frame_arr_indices(&shape.outer, v.len()).enumerate() {
                    if !renewed && same(entry_one(o), &v[o]) {
                        continue;
                    }
                    let e = frame_arr_index_expr(base.clone(), i);
                    self.assign_value(&e, &v[o]);
                }
            }
            FrameArr::Two(rows) => {
                let inner = shape.inner.as_ref().expect("two-dimensional shape");
                for (r, i) in Self::frame_arr_indices(&shape.outer, rows.len()).enumerate() {
                    let row_e = frame_arr_index_expr(base.clone(), i);
                    let row = &rows[r];
                    let mut row_renewed = renewed;
                    if inner.is_dynamic() {
                        let row_key = if shape.outer.is_dynamic() {
                            format!("{key}[{r}]")
                        } else {
                            format!("{key}[{i}]")
                        };
                        if row_renewed || self.get_queue_size(&row_key) as usize != row.len() {
                            self.exec_statement(&frame_arr_new_stmt(row_e.clone(), row.len()));
                            row_renewed = true;
                        }
                    }
                    for (c, j) in Self::frame_arr_indices(inner, row.len()).enumerate() {
                        if !row_renewed && same(entry_two(r, c), &row[c]) {
                            continue;
                        }
                        let e = frame_arr_index_expr(row_e.clone(), j);
                        self.assign_value(&e, &row[c]);
                    }
                }
            }
        }
    }

    /// The input array formals of `fd` that bind to the actual's storage
    /// instead of a copy: a compiled run with frame arrays copies each into
    /// its frame array at entry, and the body never assigns it, so an alias
    /// and a copy read the same elements (§13.5.1).
    pub(super) fn frame_array_alias_ports(
        &self,
        fd: &crate::ast::decl::FunctionDeclaration,
    ) -> Option<std::rc::Rc<[usize]>> {
        if self.frame_array_input_alias.is_empty() {
            return None;
        }
        self.frame_array_input_alias
            .get(fd.name.name.name.as_str())?
            .iter()
            .find(|(at, _)| *at == fd.span.start as usize)
            .map(|(_, p)| p.clone())
    }

    /// May argument `i` of a call bind as an alias (see
    /// `frame_array_alias_ports`)? Its actual must name a dynamic array, and
    /// no other actual may have an effect that could change it before the
    /// body copies it in.
    pub(super) fn frame_array_alias_actual_ok(
        &mut self,
        args: &[Expression],
        i: usize,
        port: &crate::ast::decl::FunctionPort,
    ) -> bool {
        let Some(actual) = args.get(i) else {
            return false;
        };
        let ExprKind::Ident(h) = &Self::unparen(actual).kind else {
            return false;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return false;
        }
        if !args.iter().all(frame_arr_effect_free) {
            return false;
        }
        let Some(key) = self.queue_actual_storage_in(actual, false) else {
            return false;
        };
        // The actual's elements must be the formal's own type: an alias
        // reads them without the binder's conversion.
        let Some(elem) = self.p_elem_type_ref(&key) else {
            return false;
        };
        let fdt = &port.data_type;
        let same_type = self.dt_is_real(fdt) == self.dt_is_real(&elem)
            && (self.dt_is_real(fdt)
                || (super::elaborate::resolve_type_width(
                    fdt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                ) == super::elaborate::resolve_type_width(
                    &elem,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                ) && super::elaborate::is_type_signed(fdt)
                    == super::elaborate::is_type_signed(&elem)));
        if !same_type {
            return false;
        }
        if self.has_dynamic_array(&key) {
            return true;
        }
        // §7.6: a fixed actual whose indices run 0 up to N-1 is the
        // dynamic formal's elements in order, which a one-dimensional
        // formal can alias.
        port.dimensions.len() == 1
            && !self.is_descending_array(&key)
            && self.array_2d_opt(&key).is_none()
            && self.array_bounds_opt(&key).is_some_and(|(lo, _, _)| lo == 0)
    }

    /// Record the alias-bindable input formals of a free function that has
    /// just run compiled with frame arrays (`frame_array_alias_ports`).
    pub(super) fn record_frame_array_aliases(
        &mut self,
        fd: &crate::ast::decl::FunctionDeclaration,
        formals: &[(usize, PortDirection)],
    ) {
        use crate::ast::types::UnpackedDimension as UD;
        let name = fd.name.name.name.as_str();
        let at = fd.span.start as usize;
        if self
            .frame_array_input_alias
            .get(name)
            .is_some_and(|v| v.iter().any(|(a, _)| *a == at))
        {
            return;
        }
        let ports: Vec<usize> = formals
            .iter()
            .filter(|&&(pi, dir)| {
                let p = &fd.ports[pi];
                dir == PortDirection::Input
                    && matches!(p.dimensions.first(), Some(UD::Unsized(_)))
                    && !fd
                        .items
                        .iter()
                        .any(|st| frame_arr_stmt_assigns(st, &p.name.name))
            })
            .map(|&(pi, _)| pi)
            .collect();
        self.frame_array_input_alias
            .entry(name.to_string())
            .or_default()
            .push((at, ports.into()));
    }
}

/// `v` converted to the element type whose default is `default` (§10.7).
fn frame_arr_fit(default: &Value, v: Value) -> Value {
    if default.is_real {
        if v.is_real {
            v
        } else {
            Value::from_f64(v.to_f64())
        }
    } else {
        let mut v = if v.width == default.width && !v.is_real {
            v
        } else {
            v.resize_for_assign(default.width)
        };
        v.is_signed = default.is_signed;
        if !default.has_xz() {
            v.drop_xz_in_place();
        }
        v
    }
}

/// `buf = "{key}[{i}]"`, reusing the buffer.
fn frame_arr_elem_key(buf: &mut String, key: &str, i: i64) {
    use std::fmt::Write;
    buf.clear();
    buf.push_str(key);
    let _ = write!(buf, "[{i}]");
}

fn frame_arr_name_expr(name: &str) -> Expression {
    Simulator::frame_name_expr(name)
}

fn frame_arr_number(v: i64) -> Expression {
    use crate::ast::expr::{NumberBase, NumberLiteral, UnaryOp};
    let span = crate::ast::Span::dummy();
    let lit = Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: None,
            signed: true,
            base: NumberBase::Decimal,
            value: v.unsigned_abs().to_string(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })),
        span,
    );
    if v < 0 {
        Expression::new(
            ExprKind::Unary {
                op: UnaryOp::Minus,
                operand: Box::new(lit),
            },
            span,
        )
    } else {
        lit
    }
}

fn frame_arr_index_expr(base: Expression, i: i64) -> Expression {
    let span = crate::ast::Span::dummy();
    Expression::new(
        ExprKind::Index {
            expr: Box::new(base),
            index: Box::new(frame_arr_number(i)),
        },
        span,
    )
}

/// `target = new[n];`
fn frame_arr_new_stmt(target: Expression, n: usize) -> crate::ast::stmt::Statement {
    use crate::ast::stmt::{Statement, StatementKind};
    let span = crate::ast::Span::dummy();
    let new_e = Simulator::frame_name_expr("new");
    let call = Expression::new(
        ExprKind::Call(Box::new(crate::ast::expr::CallData {
            func: Box::new(new_e),
            args: vec![frame_arr_number(n as i64)],
        })),
        span,
    );
    Statement::new(
        StatementKind::BlockingAssign {
            lvalue: target,
            rvalue: call,
        },
        span,
    )
}

/// Can evaluating `e` change a variable? Conservative: a call, an
/// assignment or an increment can.
fn frame_arr_effect_free(e: &Expression) -> bool {
    use crate::ast::expr::UnaryOp;
    match &e.kind {
        ExprKind::Number(_) | ExprKind::StringLiteral(_) | ExprKind::Null => true,
        // §20.3, §20.8: time reads and math functions change nothing.
        ExprKind::SystemCall(sc) => {
            matches!(
                sc.name.as_str(),
                "$realtime"
                    | "$time"
                    | "$stime"
                    | "$sqrt"
                    | "$exp"
                    | "$ln"
                    | "$log10"
                    | "$pow"
                    | "$floor"
                    | "$ceil"
                    | "$abs"
                    | "$rtoi"
                    | "$itor"
                    | "$realtobits"
                    | "$bitstoreal"
                    | "$signed"
                    | "$unsigned"
            ) && sc.args.iter().all(frame_arr_effect_free)
        }
        ExprKind::Ident(h) => h
            .path
            .iter()
            .all(|s| s.selects.iter().all(frame_arr_effect_free)),
        ExprKind::Paren(x) => frame_arr_effect_free(x),
        ExprKind::Index { expr, index } => {
            frame_arr_effect_free(expr) && frame_arr_effect_free(index)
        }
        ExprKind::MemberAccess(m) => frame_arr_effect_free(&m.expr),
        ExprKind::Unary { op, operand } => {
            !matches!(
                op,
                UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr
            ) && frame_arr_effect_free(operand)
        }
        ExprKind::Binary { left, right, .. } => {
            frame_arr_effect_free(left) && frame_arr_effect_free(right)
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            frame_arr_effect_free(condition)
                && frame_arr_effect_free(then_expr)
                && frame_arr_effect_free(else_expr)
        }
        _ => false,
    }
}

/// Does `st`, or a statement nested in it, assign to `name` or a select of
/// it?
fn frame_arr_stmt_assigns(st: &crate::ast::stmt::Statement, name: &str) -> bool {
    use crate::ast::stmt::StatementKind as K;
    fn root_is(e: &Expression, name: &str) -> bool {
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => cur = expr,
                ExprKind::RangeSelect(rs) => cur = &rs.expr,
                ExprKind::Paren(x) => cur = x,
                ExprKind::Ident(h) => return h.path.first().is_some_and(|s| s.name.name == name),
                _ => return false,
            }
        }
    }
    match &st.kind {
        K::BlockingAssign { lvalue, .. } | K::NonblockingAssign { lvalue, .. } => {
            root_is(lvalue, name)
        }
        _ => Simulator::sub_stmts(st)
            .into_iter()
            .any(|s| frame_arr_stmt_assigns(s, name)),
    }
}
