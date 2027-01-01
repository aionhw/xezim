//! §25.9: compiled reads through virtual interface bindings.
use super::*;

pub(super) struct VifReadPlan<'e> {
    owner: Option<&'e Expression>,
    property: &'e str,
    leaf: String,
    static_class: Option<String>,
    element: Option<&'e Expression>,
    memory: Option<&'e Expression>,
    access: VifAccess,
    pub width: u32,
    pub signed: bool,
}

fn simple_index(e: &Expression) -> bool {
    matches!(e.kind, ExprKind::Number(_)) || simple_name(e).is_some()
}

fn simple_name(e: &Expression) -> Option<&str> {
    if let ExprKind::Ident(h) = &e.kind
        && h.root.is_none()
        && h.path.len() == 1
        && h.path[0].selects.is_empty()
    {
        Some(&h.path[0].name.name)
    } else {
        None
    }
}

fn flat_dotted_name(e: &Expression) -> Option<String> {
    match &e.kind {
        ExprKind::Ident(h) if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) => {
            Some(
                h.path
                    .iter()
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            )
        }
        ExprKind::MemberAccess(m) if !m.scoped => {
            let mut base = flat_dotted_name(&m.expr)?;
            base.push('.');
            base.push_str(&m.member.name);
            Some(base)
        }
        _ => None,
    }
}

impl BytecodeCompiler<'_> {
    pub(super) fn vif_read_plan<'e>(
        &self,
        base: &'e Expression,
        leaf: &str,
    ) -> Option<VifReadPlan<'e>> {
        self.vif_plan(base, leaf, None, false, None)
    }

    pub(super) fn vif_expr_plan<'e>(&self, e: &'e Expression) -> Option<VifReadPlan<'e>> {
        match &e.kind {
            ExprKind::MemberAccess(m) if !m.scoped => self
                .vif_read_plan(&m.expr, &m.member.name)
                .or_else(|| self.vif_read_plan(e, "")),
            ExprKind::Index { expr, index } if simple_index(index) => {
                let ExprKind::MemberAccess(m) = &expr.kind else {
                    return None;
                };
                self.vif_plan(&m.expr, &m.member.name, Some(index), false, None)
            }
            ExprKind::Call(c) if c.args.is_empty() => {
                let ExprKind::MemberAccess(m) = &c.func.kind else {
                    return None;
                };
                self.vif_plan(&m.expr, &m.member.name, None, true, None)
            }
            _ => None,
        }
    }

    fn vif_plan<'e>(
        &self,
        base: &'e Expression,
        leaf: &str,
        memory: Option<&'e Expression>,
        call: bool,
        field: Option<&str>,
    ) -> Option<VifReadPlan<'e>> {
        let facts = self.method_admission.as_ref()?;
        if facts.vif_instances.is_empty() || !self.inlining_stack.is_empty() {
            return None;
        }
        let mut element = None;
        let mut static_class = None;
        let (owner, property, iface) = match &base.kind {
            ExprKind::MemberAccess(a) if a.scoped => {
                let class = simple_name(&a.expr)?;
                let cd = self.classes?.get(class)?;
                let prop = a.member.name.as_str();
                if !cd.static_properties.contains(prop)
                    || !cd.param_defaults.is_empty()
                    || !cd.type_param_names.is_empty()
                {
                    return None;
                }
                static_class = Some(class.to_owned());
                (None, prop, &cd.virtual_iface_properties.get(prop)?.0)
            }
            ExprKind::MemberAccess(a) => {
                let prop = a.member.name.as_str();
                let iface = self
                    .method_handle_chain_class(&a.expr)
                    .and_then(|cls| facts.vif_types.get(&cls)?.get(prop));
                let Some(iface) = iface else {
                    if field.is_none() && memory.is_none() && !call {
                        return self.vif_plan(&a.expr, prop, None, false, Some(leaf));
                    }
                    return None;
                };
                if !self.method_handle_chain_ok(&a.expr) {
                    return None;
                }
                // An unresolved binding falls back to the original expression.
                // Keep side-effecting indices out of that second evaluation.
                let mut root = &*a.expr;
                while let ExprKind::MemberAccess(link) = &root.kind {
                    root = &link.expr;
                }
                match &root.kind {
                    ExprKind::This | ExprKind::Ident(_) => {}
                    ExprKind::Index { expr, index }
                        if simple_index(index) && simple_name(expr).is_some() => {}
                    _ => return None,
                }
                (Some(&*a.expr), prop, iface)
            }
            _ => {
                let prop = match &base.kind {
                    ExprKind::Index { expr, index } if simple_index(index) => {
                        element = Some(&**index);
                        simple_name(expr)?
                    }
                    _ => simple_name(base)?,
                };
                if let Some(iface) = self.vif_registers.get(prop) {
                    (None, prop, iface)
                } else {
                    if self.local_var_regs.contains_key(prop)
                        || self.local_const_vars.contains_key(prop)
                    {
                        return None;
                    }
                    let class = self.method_class.as_ref()?;
                    let iface = if element.is_some() {
                        let cd = self.classes?.get(class)?;
                        if !cd.array_properties.contains_key(prop)
                            || cd.static_properties.contains(prop)
                        {
                            return None;
                        }
                        &cd.virtual_iface_properties.get(prop)?.0
                    } else {
                        facts.vif_types.get(class)?.get(prop)?
                    };
                    (None, prop, iface)
                }
            }
        };
        if leaf.is_empty() {
            return Some(VifReadPlan {
                owner,
                property,
                leaf: String::new(),
                static_class,
                element,
                memory,
                access: VifAccess::Token,
                width: 32,
                signed: false,
            });
        }
        let mut shape = None;
        let mut access = VifAccess::Signal;
        for path in facts.vif_instances.get(iface)? {
            let name = cat_dot(path, leaf);
            let next = if call {
                let fd = self.vif_functions?.get(&name)?;
                if !fd.ports.is_empty() {
                    return None;
                }
                access = VifAccess::Function;
                (
                    self.decl_width(&fd.return_type),
                    self.decl_signedness(&fd.return_type, Some(&name))?,
                    0,
                    3u8,
                )
            } else if memory.is_some() {
                if let Some(&(lo, _, w)) = self.arrays.get(&name) {
                    let id = *self.signal_name_to_id.get(&format!("{name}[{lo}]")[..])?;
                    access = VifAccess::Memory(0);
                    (w, self.signal_signed[id], 0, 4u8)
                } else if let Some(&id) = self.signal_name_to_id.get(name.as_str()) {
                    if self.signal_real.is_some_and(|r| r[id])
                        || self.string_signals.is_some_and(|s| s.contains(&name))
                    {
                        return None;
                    }
                    let dim = *self
                        .packed_full_dims
                        .and_then(|d| d.get(name.as_str()))?
                        .first()?;
                    let ew = self
                        .packed_elem_widths
                        .and_then(|m| self.packed_shape_at(m, &name).copied())
                        .unwrap_or(1);
                    access = VifAccess::PackedElem(0, ew, dim);
                    (ew, false, 0, 5u8)
                } else {
                    return None;
                }
            } else if let Some(&id) = self.signal_name_to_id.get(name.as_str()) {
                if self.signal_real.is_some_and(|r| r[id])
                    || self.string_signals.is_some_and(|s| s.contains(&name))
                {
                    return None;
                }
                if let Some(field) = field {
                    let layout = self.packed_struct_layouts?.get(&name)?;
                    if layout.is_mixed {
                        return None;
                    }
                    let f = layout.get(field)?;
                    access = VifAccess::Packed(f.offset, f.width);
                    (f.width, false, f.offset, 1u8)
                } else {
                    (self.signal_widths[id], self.signal_signed[id], 0, 0u8)
                }
            } else if let Some(sig_name) = field.filter(|f| !f.is_empty())
                && let Some(cd) = self.clocking_blocks.and_then(|cbs| cbs.get(name.as_str()))
                && cd.clock_signal.is_some()
            {
                // §14.13, §25.9: `vif.cb.sig` reads the clocking block's
                // hidden sample mirror signal (`__xz_cbsample.<cb>.<sig>`).
                let csig = cd
                    .signals
                    .iter()
                    .find(|s| s.name.name == sig_name)
                    .or_else(|| {
                        cd.signals
                            .iter()
                            .find(|s| s.name.name.rsplit('.').next() == Some(sig_name))
                    })?;
                if !matches!(
                    csig.direction,
                    crate::ast::types::PortDirection::Input
                        | crate::ast::types::PortDirection::Inout
                ) {
                    return None;
                }
                let sample = format!(
                    "{}{}.{}",
                    crate::compiler::simulator::CB_SAMPLE_PREFIX,
                    name,
                    csig.name.name
                );
                let sample_id = *self.signal_name_to_id.get(sample.as_str())?;
                let net_name = match csig.bound_to.as_ref() {
                    None => csig.name.name.clone(),
                    Some(e) => flat_dotted_name(e)?,
                };
                let net_id = *self.signal_name_to_id.get(net_name.as_str())?;
                if self.signal_real.is_some_and(|r| r[net_id])
                    || self.string_signals.is_some_and(|s| s.contains(&net_name))
                {
                    return None;
                }
                access = VifAccess::Clocking(sig_name.to_owned());
                (self.signal_widths[sample_id], self.signal_signed[net_id], 0, 2u8)
            } else {
                return None;
            };
            if shape.replace(next).is_some_and(|old| old != next) {
                return None;
            }
        }
        let (width, signed, _, _) = shape?;
        Some(VifReadPlan {
            owner,
            property,
            leaf: leaf.to_owned(),
            static_class,
            element,
            memory,
            access,
            width,
            signed,
        })
    }

    /// §25.9: copy the binding itself, including null. A handle's numeric
    /// heap slot alone does not describe the virtual interface.
    pub(super) fn compile_vif_copy(&mut self, lhs: &Expression, rhs: &Expression) -> Option<bool> {
        let property = simple_name(lhs)?;
        if self.local_var_regs.contains_key(property)
            || self.local_const_vars.contains_key(property)
            || !matches!(rhs.kind, ExprKind::MemberAccess(_))
        {
            return None;
        }
        let class = self.method_class.as_ref()?;
        self.method_admission
            .as_ref()?
            .vif_types
            .get(class)?
            .get(property)?;
        let cd = self.classes?.get(class)?;
        let (_, modport) = cd.virtual_iface_properties.get(property)?;
        let mut plan = self.vif_read_plan(rhs, "")?;
        if !matches!(plan.access, VifAccess::Token) || plan.owner.is_none() {
            return None;
        }
        plan.access = VifAccess::CopyTo {
            receiver: self.method_this_reg?,
            property: property.to_owned(),
            modport: modport.clone(),
        };
        Some(self.compile_vif_read(rhs, plan, 0).is_some())
    }

    pub(super) fn compile_vif_store(&mut self, lhs: &Expression, src: RegId) -> Option<bool> {
        let (base, part) = match &lhs.kind {
            ExprKind::MemberAccess(_) => (lhs, None),
            ExprKind::RangeSelect(r) if r.kind == RangeKind::Constant => {
                let hi = u32::try_from(self.eval_const_bound(&r.left)?).ok()?;
                let lo = u32::try_from(self.eval_const_bound(&r.right)?).ok()?;
                if hi < lo {
                    return None;
                }
                (&*r.expr, Some((hi, lo)))
            }
            _ => return None,
        };
        let mut plan = self.vif_expr_plan(base)?;
        if !matches!(plan.access, VifAccess::Signal) || part.is_some_and(|(hi, _)| hi >= plan.width)
        {
            return None;
        }
        plan.access = VifAccess::Store(src, part);
        Some(self.compile_vif_read(lhs, plan, 0).is_some())
    }

    pub(super) fn compile_vif_read(
        &mut self,
        expr: &Expression,
        plan: VifReadPlan<'_>,
        width: u32,
    ) -> Option<RegId> {
        let scan = self.fb_scan_with(|s| s.expr(expr));
        let locals = self.fb_carry(&scan).ok()?;
        let owner = match plan.owner {
            None => self.method_this_reg?,
            Some(o) => self
                .method_member_handle_reg(o)
                .or_else(|| self.compile_expr(o, 0))?,
        };
        let source = if plan.owner.is_none()
            && plan.static_class.is_none()
            && self.vif_registers.contains_key(plan.property)
        {
            VifSource::Register(self.local_var_regs.get(plan.property)?.0)
        } else if let Some(class) = plan.static_class {
            VifSource::Static(class)
        } else if let Some(index) = plan.element {
            VifSource::Element(self.compile_expr(index, 0)?)
        } else {
            VifSource::Instance
        };
        let access = if let Some(index) = plan.memory {
            match plan.access {
                VifAccess::PackedElem(_, ew, dim) => {
                    VifAccess::PackedElem(self.compile_expr(index, 0)?, ew, dim)
                }
                _ => VifAccess::Memory(self.compile_expr(index, 0)?),
            }
        } else {
            plan.access
        };
        let dest = self.alloc_reg();
        self.emit(Insn::LoadVifSignal(Box::new(VifSignalRead {
            dest,
            owner,
            property: plan.property.to_owned(),
            leaf: plan.leaf,
            source,
            access,
            cached: Default::default(),
            expr: Arc::new(expr.clone()),
            locals,
            width,
        })));
        Some(dest)
    }
}
