//! §7.2.2, §7.6: scalar leaves of class struct properties.
use super::*;

pub(super) struct Leaf<'a> {
    name: String,
    index: Option<&'a Expression>,
    storage: CellStorage,
    field: String,
    pub width: u32,
    signed: bool,
    receiver: Option<&'a Expression>,
}

impl BytecodeCompiler<'_> {
    fn struct_object<'a>(
        &self,
        e: &'a Expression,
    ) -> Option<(String, Option<&'a Expression>, StructShape)> {
        if !self.method_mode || !self.inlining_stack.is_empty() {
            return None;
        }
        let (e, index) = match &e.kind {
            ExprKind::Index { expr, index } => (&**expr, Some(&**index)),
            _ => (e, None),
        };
        let mut e = e;
        let mut outer = Vec::new();
        while let ExprKind::Index { expr, index } = &e.kind {
            outer.push(self.eval_const_bound(index)?);
            e = expr;
        }
        let name = match &e.kind {
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.root.is_none()
                    && !h.module_scoped
                    && h.path[0].selects.is_empty() =>
            {
                let n = &h.path[0].name.name;
                if self.local_var_regs.contains_key(n)
                    || self.local_coll_names.contains(n)
                    || self.method_frame_formal_names.contains(n)
                    || self.local_var_array.contains_key(n)
                {
                    return None;
                }
                n
            }
            ExprKind::MemberAccess(m) if !m.scoped && matches!(m.expr.kind, ExprKind::This) => {
                &m.member.name
            }
            _ => return None,
        };
        let shape = self.bound_shapes.get(name).or_else(|| {
            self.method_admission
                .as_ref()?
                .struct_shapes
                .get(self.method_class.as_ref()?)?
                .get(name)
        })?;
        if index.is_some() == matches!(shape.storage, CellStorage::Object | CellStorage::Static(_))
        {
            return None;
        }
        let mut key = name.clone();
        if let CellStorage::FixedNd(dims) = shape.storage {
            if outer.len() + 1 != dims {
                return None;
            }
            for i in outer.into_iter().rev() {
                key.push_str(&format!("[{i}]"));
            }
        } else if !outer.is_empty() {
            return None;
        }
        Some((key, index, shape.clone()))
    }

    fn scalar_field<'a>(&self, e: &'a Expression) -> Option<Leaf<'a>> {
        if self.scalar_fields.is_empty() || !self.inlining_stack.is_empty() {
            return None;
        }
        let mut base = e;
        let mut suffix = String::new();
        while let ExprKind::Index { expr, index } = &base.kind {
            let i = self.eval_const_bound(index)?;
            suffix = format!("[{i}]{suffix}");
            base = expr;
        }
        let ExprKind::MemberAccess(m) = &base.kind else {
            return None;
        };
        if m.scoped {
            return None;
        }
        let (name, receiver) = if let ExprKind::MemberAccess(prop) = &m.expr.kind {
            if prop.scoped
                || self.method_handle_chain_class(&prop.expr).as_ref() != self.method_class.as_ref()
            {
                return None;
            }
            (prop.member.name.clone(), Some(prop.expr.as_ref()))
        } else {
            (self.loop_collection_name(&m.expr)?.to_owned(), None)
        };
        let field = format!("{}{suffix}", m.member.name);
        let &(width, signed, spread) = self.scalar_fields.get(&(name.clone(), field.clone()))?;
        Some(Leaf {
            name,
            index: None,
            storage: CellStorage::ScalarField(spread),
            field,
            width,
            signed,
            receiver,
        })
    }

    pub(super) fn struct_leaf<'a>(&self, e: &'a Expression) -> Option<Leaf<'a>> {
        if let Some(leaf) = self.scalar_field(e) {
            return Some(leaf);
        }
        if !self.indexed_fields.is_empty()
            && self.inlining_stack.is_empty()
            && let ExprKind::Index { expr, index } = &e.kind
        {
            let mut base = &**expr;
            let mut members = Vec::new();
            while let ExprKind::MemberAccess(m) = &base.kind {
                if m.scoped {
                    return None;
                }
                members.push(m.member.name.as_str());
                base = &m.expr;
            }
            if let ExprKind::Ident(h) = &base.kind
                && h.root.is_none()
                && !h.module_scoped
                && h.path.len() == 1
                && h.path[0].selects.is_empty()
            {
                let name = &h.path[0].name.name;
                if !self.local_var_regs.contains_key(name)
                    && !self.method_frame_formal_names.contains(name)
                    && !self.local_var_array.contains_key(name)
                    && !self.local_array_regs.contains_key(name)
                    && !self.local_coll_names.contains(name)
                {
                    members.push(name);
                    members.reverse();
                    if let Some(&width) = self.indexed_fields.get(&members.join(".")) {
                        return Some(Leaf {
                            name: name.clone(),
                            index: Some(index),
                            storage: CellStorage::IndexedField,
                            field: members[1..].join("."),
                            width,
                            signed: false,
                            receiver: None,
                        });
                    }
                }
            } else if matches!(base.kind, ExprKind::This)
                // §8.7: an explicit `this.` name's the receiver's own stored
                // member, so `this.m[i]` must select its packed element with the
                // same width as the bare `m[i]`. The MemberAccess walk above
                // already collected the field names (e.g. `m`); the base is the
                // receiver, not an identifier, so the bare-name arm never ran
                // and the element collapsed to a single bit.
                && !members.is_empty()
                && let Some(&width) = self.indexed_fields.get(&members.join("."))
            {
                let name = members[0].to_owned();
                return Some(Leaf {
                    name,
                    index: Some(index),
                    storage: CellStorage::IndexedField,
                    field: members[1..].join("."),
                    width,
                    signed: false,
                    receiver: None,
                });
            }
        }
        if self.inlining_stack.is_empty()
            && let ExprKind::Index { expr, index } = &e.kind
            && let ExprKind::MemberAccess(m) = &expr.kind
            && !m.scoped
            && !matches!(m.expr.kind, ExprKind::This)
            && self.method_handle_chain_ok(&m.expr)
            && self.method_instance_field_ok(&m.expr, &m.member.name)
            && let Some(cls) = self.method_handle_chain_class(&m.expr)
            && let Some(&width) = self
                .method_admission
                .as_ref()
                .and_then(|facts| facts.instance_indexed_fields.get(&cls))
                .and_then(|fields| fields.get(&m.member.name))
        {
            return Some(Leaf {
                name: m.member.name.clone(),
                index: Some(index),
                storage: CellStorage::IndexedField,
                field: String::new(),
                width,
                signed: false,
                receiver: Some(&m.expr),
            });
        }
        let (base, idx) = match &e.kind {
            ExprKind::Index { expr, index } if matches!(expr.kind, ExprKind::MemberAccess(_)) => {
                (&**expr, Some(self.eval_const_bound(index)?))
            }
            _ => (e, None),
        };
        let ExprKind::MemberAccess(m) = &base.kind else {
            return None;
        };
        if m.scoped {
            return None;
        }
        let mut base = &*m.expr;
        let mut field = if let Some(i) = idx {
            format!("{}[{i}]", m.member.name)
        } else {
            m.member.name.clone()
        };
        while let ExprKind::MemberAccess(inner) = &base.kind {
            if matches!(inner.expr.kind, ExprKind::This) {
                break;
            }
            if inner.scoped {
                return None;
            }
            field = format!("{}.{}", inner.member.name, field);
            base = &inner.expr;
        }
        let (name, index, shape) = self.struct_object(base)?;
        let (_, width, signed) = shape.fields.iter().find(|f| f.0 == field)?;
        Some(Leaf {
            name,
            index,
            storage: shape.storage,
            field,
            width: *width,
            signed: *signed,
            receiver: None,
        })
    }

    fn emit_cell(
        &mut self,
        leaf: Leaf<'_>,
        receiver_reg: Option<RegId>,
        index: Option<RegId>,
        src: Option<RegId>,
    ) -> Option<RegId> {
        let receiver = match receiver_reg {
            Some(r) => r,
            None => self.method_this_reg?,
        };
        let reg = src.unwrap_or_else(|| self.alloc_reg());
        let (r0, r1) = if src.is_some() {
            (receiver, reg)
        } else {
            (reg, receiver)
        };
        let mut data = ClassMemberData::boxed(
            r0,
            r1,
            ClassMemberRef::struct_cell(leaf.name, leaf.width, leaf.signed),
        );
        data.cell = Some(Box::new(StructCell {
            storage: leaf.storage,
            member: leaf.field,
            index,
        }));
        self.emit(if src.is_some() {
            Insn::StoreClassMember(data)
        } else {
            Insn::LoadClassMember(data)
        });
        Some(reg)
    }

    pub(super) fn compile_struct_leaf(
        &mut self,
        leaf: Leaf<'_>,
        src: Option<RegId>,
    ) -> Option<RegId> {
        let receiver_reg = match leaf.receiver {
            Some(recv) => Some(
                self.method_member_handle_reg(recv)
                    .or_else(|| self.compile_expr(recv, 0))?,
            ),
            None => None,
        };
        let index = match leaf.index {
            Some(e) => Some(self.compile_expr(e, 0)?),
            None => None,
        };
        self.emit_cell(leaf, receiver_reg, index, src)
    }

    pub(super) fn compile_struct_assignment(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<bool> {
        let start = self.insns.len();
        let reg = self.next_reg;
        let result = (|| {
            if let Some(leaf) = self.struct_leaf(lhs) {
                let val = self.compile_expr(rhs, leaf.width)?;
                self.compile_struct_leaf(leaf, Some(val))?;
                return Some(());
            }
            if let ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } = &rhs.kind
            {
                self.struct_object(lhs)?;
                self.struct_object(then_expr)?;
                self.struct_object(else_expr)?;
                // Only branch on a two-state local or its bit select.
                let mut cond = &**condition;
                while let ExprKind::Paren(inner) = &cond.kind {
                    cond = inner;
                }
                let bit = if let ExprKind::Index { expr, index } = &cond.kind {
                    cond = expr;
                    Some(self.eval_const_bound(index)?)
                } else {
                    None
                };
                let ExprKind::Ident(h) = &cond.kind else {
                    return None;
                };
                let (reg, _) = self.local_var_reg_of(h)?;
                let LocalKind::Int {
                    two_state: true,
                    width,
                    ..
                } = self.local_kinds.get(&reg)?
                else {
                    return None;
                };
                if bit.is_some_and(|i| i < 0 || i as u64 >= *width as u64) {
                    return None;
                }
                let test = self.compile_expr(condition, 0)?;
                let branch = self.insns.len();
                self.emit(Insn::BranchIfFalse(test, 0));
                self.compile_struct_assignment(lhs, then_expr)?;
                let end = self.insns.len();
                self.emit(Insn::Jump(0));
                self.insns[branch] = Insn::BranchIfFalse(test, self.insns.len() as u32);
                self.compile_struct_assignment(lhs, else_expr)?;
                self.insns[end] = Insn::Jump(self.insns.len() as u32);
                return Some(());
            }
            let peer = if let ExprKind::MemberAccess(m) = &lhs.kind
                && !m.scoped
                && !matches!(m.expr.kind, ExprKind::This)
                && self.method_handle_chain_class(&m.expr).as_ref() == self.method_class.as_ref()
            {
                Some(m)
            } else {
                None
            };
            let (dn, di, ds) = if let Some(m) = peer {
                let name = &m.member.name;
                let shape = self
                    .method_admission
                    .as_ref()?
                    .struct_shapes
                    .get(self.method_class.as_ref()?)?
                    .get(name)?;
                if !matches!(shape.storage, CellStorage::Object) {
                    return None;
                }
                (name.clone(), None, shape.clone())
            } else {
                self.struct_object(lhs)?
            };
            let values = if matches!(rhs.kind, ExprKind::Call(_)) {
                self.struct_builder(rhs, &dn, &ds)
                    .or_else(|| self.struct_values(rhs, &ds))?
            } else {
                self.struct_values(rhs, &ds)?
            };
            let di = match di {
                Some(e) => Some(self.compile_expr(e, 0)?),
                None => None,
            };
            let peer_reg = match peer {
                Some(m) => Some(self.method_member_handle_reg(&m.expr)?),
                None => None,
            };
            for ((field, width, signed), val) in ds.fields.into_iter().zip(values) {
                self.emit_cell(
                    Leaf {
                        name: dn.clone(),
                        index: None,
                        storage: if peer.is_some() {
                            CellStorage::ScalarField(true)
                        } else {
                            ds.storage.clone()
                        },
                        field,
                        width,
                        signed,
                        receiver: None,
                    },
                    peer_reg,
                    di,
                    Some(val),
                )?;
            }
            Some(())
        })();
        if result.is_none() {
            self.truncate_insns(start);
            self.next_reg = reg;
        }
        result.map(|_| true)
    }
}

impl BytecodeCompiler<'_> {
    pub(super) fn bare_struct_collection(&self, e: &Expression) -> Option<(String, StructShape)> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if !self.inlining_stack.is_empty()
            || h.root.is_some()
            || h.module_scoped
            || h.path.len() != 1
            || !h.path[0].selects.is_empty()
        {
            return None;
        }
        let n = &h.path[0].name.name;
        if self.local_var_regs.contains_key(n)
            || self.local_coll_names.contains(n)
            || self.method_frame_formal_names.contains(n)
            || self.local_var_array.contains_key(n)
        {
            return None;
        }
        let shape = self
            .method_admission
            .as_ref()?
            .struct_shapes
            .get(self.method_class.as_ref()?)?
            .get(n)?;
        Some((n.clone(), shape.clone()))
    }
    fn struct_values(&mut self, rhs: &Expression, ds: &StructShape) -> Option<Vec<RegId>> {
        use crate::ast::expr::AssignmentPatternItem as Item;
        if let ExprKind::AssignmentPattern(items) = &rhs.kind {
            if items.len() != ds.fields.len() {
                return None;
            }
            let mut vals = vec![None; items.len()];
            for (i, it) in items.iter().enumerate() {
                let (pos, e) = match it {
                    Item::Ordered(e) => (i, e),
                    Item::Named(n, e) => (ds.fields.iter().position(|f| f.0 == n.ident.name)?, e),
                    _ => return None,
                };
                let (name, w, _) = &ds.fields[pos];
                if vals[pos].is_some() || name.contains(['.', '[']) || Self::expr_has_write(e) {
                    return None;
                }
                vals[pos] = Some(self.compile_expr(e, *w)?);
            }
            return vals.into_iter().collect();
        }
        if let ExprKind::Call(c) = &rhs.kind
            && c.args.is_empty()
            && let Some((recv, "pop_front")) = Self::coll_call_receiver(&c.func)
            && let Some((name, ss)) = self.bare_struct_collection(&recv)
            && matches!(ss.storage, CellStorage::Sequence)
            && ss.fields == ds.fields
            && self
                .classes?
                .get(self.method_class.as_ref()?)?
                .queue_properties
                .contains_key(&name)
        {
            let index = self.alloc_reg();
            self.emit(Insn::LoadConst(index, Box::new(Value::zero(32))));
            let mut values = Vec::new();
            for (field, width, signed) in ss.fields {
                values.push(self.emit_cell(
                    Leaf {
                        name: name.clone(),
                        index: None,
                        storage: CellStorage::Sequence,
                        field,
                        width,
                        signed,
                        receiver: None,
                    },
                    None,
                    Some(index),
                    None,
                )?);
            }
            self.compile_coll_method_call(&recv, "pop_front", &[])?;
            return Some(values);
        }
        let (sn, si, ss) = self.struct_object(rhs)?;
        if ds.fields != ss.fields {
            return None;
        }
        let si = match si {
            Some(e) => Some(self.compile_expr(e, 0)?),
            None => None,
        };
        // Capture all values before any write, including aliased copies.
        let mut values = Vec::new();
        for (field, width, signed) in ss.fields {
            values.push(self.emit_cell(
                Leaf {
                    name: sn.clone(),
                    index: None,
                    storage: ss.storage.clone(),
                    field,
                    width,
                    signed,
                    receiver: None,
                },
                None,
                si,
                None,
            )?);
        }

        Some(values)
    }
    pub(super) fn compile_struct_push(&mut self, recv: &Expression, arg: &Expression) -> bool {
        let start = self.insns.len();
        let reg = self.next_reg;
        let ok = (|| {
            let (name, shape) = self.bare_struct_collection(recv)?;
            if !matches!(shape.storage, CellStorage::Sequence) {
                return None;
            }
            let h = self.method_this_reg?;
            let vals = self.struct_values(arg, &shape)?;
            let idx = self.alloc_reg();
            self.emit(Insn::AppendStruct(
                h,
                idx,
                Box::new(Name(name.as_str().into())),
            ));
            for ((field, width, signed), v) in shape.fields.into_iter().zip(vals) {
                self.emit_cell(
                    Leaf {
                        name: name.clone(),
                        index: None,
                        storage: CellStorage::Sequence,
                        field,
                        width,
                        signed,
                        receiver: None,
                    },
                    None,
                    Some(idx),
                    Some(v),
                )?;
            }
            Some(())
        })()
        .is_some();
        if !ok {
            self.truncate_insns(start);
            self.next_reg = reg;
        }
        ok
    }
}

impl BytecodeCompiler<'_> {
    // §7.2.2: the flattened key is relative to the current receiver.
    pub(super) fn member_sequence(&self, e: &Expression) -> Option<(String, u32)> {
        if !self.method_mode || self.member_sequences.is_empty() || !self.inlining_stack.is_empty()
        {
            return None;
        }
        let mut e = e;
        let mut fields = Vec::new();
        while let ExprKind::MemberAccess(m) = &e.kind {
            if m.scoped {
                return None;
            }
            fields.push(m.member.name.as_str());
            e = &m.expr;
        }
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.root.is_some()
            || h.module_scoped
            || h.path.is_empty()
            || h.path.iter().any(|s| s.scoped || !s.selects.is_empty())
        {
            return None;
        }
        let n = &h.path[0].name.name;
        if self.local_var_regs.contains_key(n)
            || self.method_frame_formal_names.contains(n)
            || self.local_coll_names.contains(n)
            || self.local_array_regs.contains_key(n)
            || self.local_var_array.contains_key(n)
        {
            return None;
        }
        fields.extend(h.path.iter().rev().map(|s| s.name.name.as_str()));
        fields.reverse();
        let key = fields.join(".");
        let w = *self.member_sequences.get(&key)?;
        Some((key, w))
    }
}

impl BytecodeCompiler<'_> {
    // §7.2.2 and §11.4.5: equality compares all corresponding leaves,
    // preserving an unknown result until a definite mismatch wins.
    pub(super) fn compare_structs(&mut self, l: &Expression, r: &Expression) -> Option<RegId> {
        let (_, None, shape) = self.struct_object(l)? else {
            return None;
        };
        let (_, None, other) = self.struct_object(r)? else {
            return None;
        };
        if shape.fields != other.fields || shape.fields.iter().any(|(_, w, _)| *w == 0) {
            return None;
        }
        let a = self.struct_values(l, &shape)?;
        let b = self.struct_values(r, &shape)?;
        let mut result = None;
        for (x, y) in a.into_iter().zip(b) {
            let v = self.alloc_reg();
            self.emit(Insn::Eq(v, x, y));
            result = Some(if let Some(prev) = result {
                let d = self.alloc_reg();
                self.emit(Insn::BitAnd(d, prev, v));
                d
            } else {
                v
            });
        }
        result
    }
}

impl<'a> BytecodeCompiler<'a> {
    // §8.6, §13.4: only a directly declared nonvirtual function with
    // an automatic body and no dynamic overrides can be projected here.
    fn property_function(&self, func: &Expression) -> Option<&'a FunctionDeclaration> {
        use crate::ast::{decl::ClassMethodKind, types::Lifetime};
        let name = Self::plain_loop_ident(func)?;
        let cd = self.classes?.get(self.method_class.as_ref()?)?;
        if cd.extends.is_some()
            || !cd.param_order.is_empty()
            || !self.inlining_stack.is_empty()
            || self.names_local(name)
        {
            return None;
        }
        let m = cd.methods.get(name)?;
        let ClassMethodKind::Function(f) = &m.kind else {
            return None;
        };
        if !m.qualifiers.is_empty() || matches!(f.lifetime, Some(Lifetime::Static)) {
            return None;
        }
        Some(f)
    }

    fn property_selection<'b>(e: &'b Expression, base: &str) -> Option<&'b str> {
        match &e.kind {
            ExprKind::MemberAccess(m)
                if !m.scoped && Self::plain_loop_ident(&m.expr) == Some(base) =>
            {
                Some(&m.member.name)
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path[0].name.name == base
                    && h.path.iter().all(|p| p.selects.is_empty()) =>
            {
                Some(&h.path[1].name.name)
            }
            _ => None,
        }
    }

    fn plain_struct_type(&self, dt: &crate::ast::types::DataType, name: &str) -> bool {
        let Some(cd) = self
            .classes
            .and_then(|m| m.get(self.method_class.as_ref()?))
        else {
            return false;
        };
        let Some(prop) = cd.property_types.get(name) else {
            return false;
        };
        matches!((dt,prop),(crate::ast::types::DataType::TypeReference{name:a,..},crate::ast::types::DataType::TypeReference{name:b,..}) if a.qualified()==b.qualified())
    }

    fn signed_int_type(dt: &crate::ast::types::DataType) -> bool {
        use crate::ast::types::{DataType, IntegerAtomType, Signing};
        matches!(
            dt,
            DataType::IntegerAtom {
                kind: IntegerAtomType::Int,
                signing: None | Some(Signing::Signed),
                ..
            }
        )
    }

    // A field read from a struct argument or from the value returned by
    // a one-return getter can be lowered directly to its backing cell.
    pub(super) fn property_projection(&mut self, e: &Expression) -> Option<RegId> {
        let (object, field, dt, scalar_result) = match &e.kind {
            ExprKind::MemberAccess(m) if !m.scoped => {
                let ExprKind::Call(c) = &m.expr.kind else {
                    return None;
                };
                let f = self.property_function(&c.func)?;
                if !c.args.is_empty() || !f.ports.is_empty() || f.items.len() != 1 {
                    return None;
                }
                let StatementKind::Return(Some(ret)) = &f.items[0].kind else {
                    return None;
                };
                (ret, m.member.name.as_str(), &f.return_type, false)
            }
            ExprKind::Call(c) => {
                let f = self.property_function(&c.func)?;
                let [port] = f.ports.as_slice() else {
                    return None;
                };
                let [arg] = c.args.as_slice() else {
                    return None;
                };
                if f.items.len() != 1
                    || !Self::signed_int_type(&f.return_type)
                    || !port.dimensions.is_empty()
                    || port.direction != crate::ast::types::PortDirection::Input
                {
                    return None;
                }
                let StatementKind::Return(Some(ret)) = &f.items[0].kind else {
                    return None;
                };
                (
                    arg,
                    Self::property_selection(ret, &port.name.name)?,
                    &port.data_type,
                    true,
                )
            }
            _ => return None,
        };
        let (name, None, shape) = self.struct_object(object)? else {
            return None;
        };
        if !self.plain_struct_type(dt, &name) || !matches!(shape.storage, CellStorage::Object) {
            return None;
        }
        let (_, width, signed) = shape.fields.iter().find(|(n, ..)| n == field)?;
        if scalar_result && (*width != 32 || !signed) {
            return None;
        }
        self.emit_cell(
            Leaf {
                name,
                index: None,
                storage: shape.storage,
                field: field.to_string(),
                width: *width,
                signed: *signed,
                receiver: None,
            },
            None,
            None,
            None,
        )
    }

    // §13.4: a straight-line struct builder. Evaluate the scalar input
    // once and stage every result field before touching the destination.
    fn struct_builder(
        &mut self,
        rhs: &Expression,
        name: &str,
        shape: &StructShape,
    ) -> Option<Vec<RegId>> {
        use crate::ast::types::{Lifetime, PortDirection};
        let ExprKind::Call(c) = &rhs.kind else {
            return None;
        };
        let f = self.property_function(&c.func)?;
        let [port] = f.ports.as_slice() else {
            return None;
        };
        let [arg] = c.args.as_slice() else {
            return None;
        };
        if !self.plain_struct_type(&f.return_type, name)
            || f.items.len() != shape.fields.len() + 2
            || !Self::signed_int_type(&port.data_type)
            || port.direction != PortDirection::Input
            || !port.dimensions.is_empty()
        {
            return None;
        }
        let StatementKind::VarDecl {
            data_type,
            declarators,
            lifetime,
        } = &f.items[0].kind
        else {
            return None;
        };
        let [d] = declarators.as_slice() else {
            return None;
        };
        if !self.plain_struct_type(data_type, name)
            || matches!(lifetime, Some(Lifetime::Static))
            || d.init.is_some()
            || !d.dimensions.is_empty()
        {
            return None;
        }
        let StatementKind::Return(Some(ret)) = &f.items.last()?.kind else {
            return None;
        };
        if Self::plain_loop_ident(ret) != Some(d.name.name.as_str()) {
            return None;
        }
        fn scalar(e: &Expression, param: &str) -> bool {
            match &e.kind {
                ExprKind::Number(_) => true,
                ExprKind::Ident(h) => {
                    h.root.is_none()
                        && h.path.len() == 1
                        && h.path[0].selects.is_empty()
                        && h.path[0].name.name == param
                }
                ExprKind::Binary {
                    op: BinaryOp::Add | BinaryOp::Sub,
                    left,
                    right,
                } => scalar(left, param) && scalar(right, param),
                _ => false,
            }
        }
        let mut exprs = vec![None; shape.fields.len()];
        for stmt in f.items.iter().skip(1).take(shape.fields.len()) {
            let StatementKind::BlockingAssign { lvalue, rvalue } = &stmt.kind else {
                return None;
            };
            let field = Self::property_selection(lvalue, &d.name.name)?;
            let i = shape
                .fields
                .iter()
                .position(|(n, w, s)| n == field && *w == 32 && *s)?;
            if exprs[i].replace(rvalue).is_some() || !scalar(rvalue, &port.name.name) {
                return None;
            }
        }
        let src = self.compile_expr(arg, 32)?;
        let slot = self.alloc_reg();
        self.emit(Insn::Move(slot, src));
        self.emit(Insn::Resize(slot, 32));
        self.emit(Insn::SetSigned(slot));
        self.local_kinds.insert(
            slot,
            LocalKind::Int {
                width: 32,
                signed: true,
                two_state: true,
            },
        );
        self.drop_xz_new_two_state_local(slot);
        let key = port.name.name.clone();
        let saved = self.local_var_regs.insert(key.clone(), (slot, 32));
        let values = exprs
            .into_iter()
            .map(|e| self.compile_expr(e?, 32))
            .collect();
        if let Some(old) = saved {
            self.local_var_regs.insert(key, old);
        } else {
            self.local_var_regs.remove(&key);
        }
        values
    }
}
