//! Class-scope constant arrays and nonparameterized static array initializers.

use super::*;

pub(super) struct ClassArrayLayout {
    pub(super) lo: i64,
    pub(super) hi: i64,
    pub(super) width: u32,
    signed: bool,
    two_state: bool,
    string: bool,
    real: bool,
    pub(super) descending: bool,
    data_type: DataType,
}

impl ClassArrayLayout {
    pub(super) fn default_value(&self) -> Value {
        let mut value = if self.string {
            Value::from_string("")
        } else if self.real {
            Value::from_f64(0.0)
        } else if self.two_state {
            Value::zero(self.width)
        } else {
            Value::new(self.width)
        };
        value.is_signed = self.signed;
        value
    }

    fn indices(&self) -> Vec<i64> {
        if self.descending {
            (self.lo..=self.hi).rev().collect()
        } else {
            (self.lo..=self.hi).collect()
        }
    }
}

impl Simulator {
    /// §8.25: retain a value-parameter pattern in an object's specialization
    /// signature, including literal sizes, signs, keys and replication.
    pub(super) fn class_array_arg_fragment(&self, expr: &Expression) -> Option<String> {
        match &expr.peel_typed_pattern().kind {
            ExprKind::AssignmentPattern(items) => {
                let parts: Option<Vec<String>> = items
                    .iter()
                    .map(|item| {
                        let value = self.class_array_arg_fragment(item.expr())?;
                        Some(match item {
                            AssignmentPatternItem::Ordered(Expression {
                                kind: ExprKind::Replication(data),
                                ..
                            }) => {
                                let parts: Option<Vec<_>> = data
                                    .exprs
                                    .iter()
                                    .map(|e| self.class_array_arg_fragment(e))
                                    .collect();
                                format!(
                                    "{}{{{}}}",
                                    self.class_array_arg_fragment(&data.count)?,
                                    parts?.join(",")
                                )
                            }
                            AssignmentPatternItem::Ordered(_) => value,
                            AssignmentPatternItem::Default(_) => format!("default:{}", value),
                            AssignmentPatternItem::Named(name, _) => {
                                format!("{}:{}", name.name, value)
                            }
                            AssignmentPatternItem::Keyed(key, _) => {
                                format!("{}:{}", self.class_array_arg_fragment(key)?, value)
                            }
                            AssignmentPatternItem::Typed(dt, _) => format!(
                                "{}:{}",
                                super::elaborate::data_type_to_spec_fragment(dt)?,
                                value
                            ),
                        })
                    })
                    .collect();
                Some(format!("'{{{}}}", parts?.join(",")))
            }
            ExprKind::Number(bx_number) => match &**bx_number {
                NumberLiteral::Integer {
                    size,
                    signed,
                    base,
                    value,
                    ..
                } => {
                    if size.is_none() && matches!(base, NumberBase::Decimal) {
                        return Some(value.clone());
                    }
                    let radix = match base {
                        NumberBase::Binary => 'b',
                        NumberBase::Octal => 'o',
                        NumberBase::Decimal => 'd',
                        NumberBase::Hex => 'h',
                    };
                    Some(format!(
                        "{}'{}{}{}",
                        size.map(|s| s.to_string()).unwrap_or_default(),
                        if *signed { "s" } else { "" },
                        radix,
                        value
                    ))
                }
                NumberLiteral::UnbasedUnsized(bit) => Some(format!("'{}", bit)),
                _ => None,
            },
            ExprKind::Paren(inner) => Some(format!("({})", self.class_array_arg_fragment(inner)?)),
            ExprKind::Unary { op, operand } => {
                let op = match op {
                    UnaryOp::Plus => "+",
                    UnaryOp::Minus => "-",
                    UnaryOp::LogNot => "!",
                    UnaryOp::BitNot => "~",
                    UnaryOp::BitAnd => "&",
                    UnaryOp::BitNand => "~&",
                    UnaryOp::BitOr => "|",
                    UnaryOp::BitNor => "~|",
                    UnaryOp::BitXor => "^",
                    UnaryOp::BitXnor => "~^",
                    _ => return None,
                };
                Some(format!(
                    "({}{})",
                    op,
                    self.class_array_arg_fragment(operand)?
                ))
            }
            ExprKind::Binary { op, left, right } => {
                let op = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    BinaryOp::Div => "/",
                    BinaryOp::Mod => "%",
                    BinaryOp::Power => "**",
                    BinaryOp::Eq => "==",
                    BinaryOp::Neq => "!=",
                    BinaryOp::CaseEq => "===",
                    BinaryOp::CaseNeq => "!==",
                    BinaryOp::WildcardEq => "==?",
                    BinaryOp::WildcardNeq => "!=?",
                    BinaryOp::LogAnd => "&&",
                    BinaryOp::LogOr => "||",
                    BinaryOp::Lt => "<",
                    BinaryOp::Leq => "<=",
                    BinaryOp::Gt => ">",
                    BinaryOp::Geq => ">=",
                    BinaryOp::BitAnd => "&",
                    BinaryOp::BitOr => "|",
                    BinaryOp::BitXor => "^",
                    BinaryOp::BitXnor => "~^",
                    BinaryOp::ShiftLeft => "<<",
                    BinaryOp::ShiftRight => ">>",
                    BinaryOp::ArithShiftLeft => "<<<",
                    BinaryOp::ArithShiftRight => ">>>",
                    _ => return None,
                };
                Some(format!(
                    "({}{}{})",
                    self.class_array_arg_fragment(left)?,
                    op,
                    self.class_array_arg_fragment(right)?
                ))
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => Some(format!(
                "({}?{}:{})",
                self.class_array_arg_fragment(condition)?,
                self.class_array_arg_fragment(then_expr)?,
                self.class_array_arg_fragment(else_expr)?
            )),
            ExprKind::Concatenation(parts) => {
                let parts: Option<Vec<_>> = parts
                    .iter()
                    .map(|e| self.class_array_arg_fragment(e))
                    .collect();
                Some(format!("{{{}}}", parts?.join(",")))
            }
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                let parts: Option<Vec<_>> = exprs
                    .iter()
                    .map(|e| self.class_array_arg_fragment(e))
                    .collect();
                Some(format!(
                    "{{{}{{{}}}}}",
                    self.class_array_arg_fragment(count)?,
                    parts?.join(",")
                ))
            }
            _ => self.expr_to_spec_fragment(expr),
        }
    }

    /// §8.25/§6.20.2 (issue #423): the element a `base[index]` read selects
    /// when `base` names a class-scope ARRAY constant — a header VALUE
    /// parameter declared with unpacked dimensions (`C#(..)::TBL[i]`), a
    /// class-body `localparam` array (`C#(..)::LP[i]`, bare `LP[i]` inside
    /// a static method of the specialization), or a STATIC array property
    /// (`pkg::Cls::ARR[i]`, bare `ARR[i]` in a static method). None when
    /// the base names nothing of the sort, so ordinary indexed reads pay
    /// only a flatten plus a prefix probe.
    pub(super) fn class_param_array_element(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<Value> {
        // Peel a `C#(args)` wrapper off the base first: the Index arm runs
        // before the base's own Specialization handling, which would
        // evaluate the base as a scalar and restore `current_spec`.
        let stripped;
        let (spec, base) = if Self::expr_has_specialization(base) {
            let saved = self.current_spec.clone();
            let sp = self.resolve_call_spec_params(Self::extract_call_spec(base), &saved);
            if let Some((ref b, ref s)) = sp {
                self.ensure_spec_statics(b, s);
            }
            stripped = Self::strip_spec_shape(base);
            (sp, &stripped)
        } else {
            (None, base)
        };
        let segs = Self::flatten_member_path(base)?;
        let n = segs.len();
        if n == 0 {
            return None;
        }
        let leaf = segs[n - 1].clone();
        // The class the prefix denotes — longest class part first, so a
        // nested `outer::inner::LP` prefers the scoped key while a
        // package-qualified `pkg::Cls::LP` falls through to `Cls`.
        let mut start: Option<(String, Option<String>)> = None;
        if n >= 2 {
            for k in 0..n - 1 {
                if let Some(r) = self.resolve_class_scope_prefix(&segs[k..n - 1].join("::")) {
                    start = Some(r);
                    break;
                }
            }
        }
        if start.is_none() && n == 1 {
            // Bare `LP[i]`: the enclosing specialization (a static method
            // of the specialization set it) or class context names the
            // scope. Locals and formals shadow class members; class members
            // in turn shadow a same-named module array or signal.
            if self.dyn_name_lookup(&leaf).is_some()
                || self.local_stack.last().is_some_and(|f| {
                    f.contains_key(&leaf) || f.contains_key(&format!("\u{1}array_formal:{leaf}"))
                })
            {
                return None;
            }
            if let Some(cls) = self.plain_constant_scope(&leaf) {
                start = Some((cls.to_string(), None));
            } else if let Some((b, s)) = self.current_spec.clone() {
                start = Some((b, Some(s)));
            } else if let Some(cls) = self.class_context_stack.last().cloned().flatten() {
                start = Some((cls, None));
            }
        }
        let (start_class, resolved_sig) = start?;
        // §8.25: a typedef carries its specialization too. Keep the receiver
        // even for a default/nonparameterized derived class, so an inherited
        // constant follows its extends bindings rather than the base defaults.
        // A package qualification and its bare class spelling describe
        // one specialization. Normalize the extracted base before following
        // inheritance; serialized aliases do not share Arc identity.
        let spec = spec.map(|(base, sig)| {
            if start_class
                .rsplit_once("::")
                .is_some_and(|(_, leaf)| leaf == base)
            {
                (start_class.clone(), sig)
            } else {
                (base, sig)
            }
        });
        let spec = spec
            .or_else(|| resolved_sig.map(|s| (start_class.clone(), s)))
            .or_else(|| self.current_spec.clone().filter(|(b, _)| *b == start_class))
            .or_else(|| {
                Some((
                    start_class.clone(),
                    self.canonicalize_spec_sig(&start_class, ""),
                ))
            });
        // Walk the chain for the DECLARING class.
        let mut cur: Option<String> = Some(start_class);
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            // A class-scope ARRAY constant is an `array_properties` entry
            // that is either a const PROPERTY (the localparam-array
            // registration) or a header parameter (`param_order`) — an
            // ordinary instance array property is neither, and a static
            // fixed array property lives in `static_fixed_arrays` instead.
            let (param_arr, static_fixed, extends) = {
                let Some(cd) = self.module.classes.get(&cn) else {
                    return None;
                };
                (
                    (cd.array_properties.contains_key(&leaf)
                        || self.class_param_typedef_unpacked_bounds(cd, &leaf).is_some())
                        && (cd.param_order.iter().any(|p| *p == leaf)
                            || (cd.properties.get(&leaf).is_some_and(|s| s.is_const)
                                && !cd.property_order.contains(&leaf))),
                    cd.static_fixed_arrays.iter().any(|(nm, ..)| *nm == leaf),
                    cd.extends.clone(),
                )
            };
            if param_arr {
                let key = self.materialize_class_param_array(&cn, &leaf, spec.as_ref())?;
                let iv = self.eval_expr(index);
                let arr = self.class_param_arrays.get(&key)?;
                let (lo, hi) = (arr.lo, arr.hi);
                return match iv.to_i64().filter(|_| !iv.has_xz()) {
                    Some(i) if i >= lo && i <= hi => arr.elems.get((i - lo) as usize).cloned(),
                    _ => Some(arr.default.clone()),
                };
            }
            if static_fixed {
                // The 2-segment `Cls::S[i]` shape is read by the
                // static-fixed arm in the Index evaluator; this covers the
                // package-qualified and bare-in-method spellings, from the
                // same per-element cells.
                if let Some((ref sb, ref ss)) = spec
                    && self.class_is_parameterized(&cn)
                {
                    self.ensure_spec_statics(sb, ss);
                }
                let key = self.static_fixed_key_in_spec(&cn, &leaf, spec.as_ref())?;
                let ew = self.array_bounds_opt(&key).map(|t| t.2)?;
                let iv = self.eval_expr(index);
                return match iv.to_i64().filter(|_| !iv.has_xz()) {
                    Some(i) => Some(
                        self.get_signal_value_by_name(&format!("{}[{}]", key, i))
                            .unwrap_or_else(|| Value::new(ew.max(1))),
                    ),
                    None => Some(Value::new(ew.max(1))),
                };
            }
            // §8.14: a nearer field hides an inherited constant of the same
            // name. Leave that field to the normal instance read path.
            if self.module.classes.get(&cn).is_some_and(|cd| {
                cd.properties.contains_key(&leaf)
                    || cd.queue_properties.contains_key(&leaf)
                    || cd.assoc_properties.contains_key(&leaf)
            }) {
                return None;
            }
            cur = extends;
        }
        None
    }

    /// §6.20.2 / §8.25: resolve bounds and element types in the declaring
    /// specialization, rather than retaining its elaboration-time defaults.
    pub(super) fn class_array_layout(&mut self, class: &str, leaf: &str) -> Option<ClassArrayLayout> {
        use crate::ast::types::UnpackedDimension as UD;
        let cd = self.module.classes.get(class)?.clone();
        let mut typedef_desc = false;
        let (mut lo, mut hi, fallback_width) =
            cd.array_properties.get(leaf).copied().or_else(|| {
                cd.static_fixed_arrays
                    .iter()
                    .find(|(n, ..)| n == leaf)
                    .map(|&(_, l, h, w)| (l, h, w))
            }).or_else(|| {
                let (l, h, w, d) = self.class_param_typedef_unpacked_bounds(&cd, leaf)?;
                typedef_desc = d;
                Some((l, h, w))
            })?;
        let mut param_overrides: HashMap<String, Value> = HashMap::default();
        for (name, _) in cd.param_defaults.iter() {
            if !cd.array_properties.contains_key(name)
                && let Some(v) = self.resolve_value_param_in_current(name)
            {
                param_overrides.insert(name.clone(), v);
            }
        }
        let mut descending = typedef_desc
            || cd
                .array_prop_decl_dims
                .get(leaf)
                .and_then(|d| d.first())
                .is_some_and(|&(l, r)| l > r);
        if let Some(dim) = cd.param_sized_props.get(leaf).and_then(|d| d.first()) {
            let bounds = match dim {
                UD::Range { left, right, .. } => {
                    let l = self.eval_expr(left);
                    let r = self.eval_expr(right);
                    if l.has_xz() || r.has_xz() {
                        None
                    } else {
                        l.to_i64().zip(r.to_i64())
                    }
                }
                UD::Expression { expr, .. } => {
                    let n = self.eval_expr(expr);
                    n.to_i64()
                        .filter(|&v| v > 0 && !n.has_xz())
                        .map(|n| (0, n - 1))
                }
                // The parser also represents the constant size [N] as a
                // type-keyed dimension. It is still a fixed constant array.
                UD::Associative {
                    data_type: Some(dt),
                    ..
                } => {
                    if let DataType::TypeReference { name, .. } = dt.as_ref() {
                        let scoped = name.qualified();
                        let value = if name.has_scope() {
                            param_overrides
                                .get(&scoped)
                                .or_else(|| self.module.parameters.get(&scoped))
                                .cloned()
                        } else {
                            self.resolve_value_param_in_current(&name.name.name).or_else(|| {
                                param_overrides
                                    .get(&name.name.name)
                                    .or_else(|| self.module.parameters.get(&name.name.name))
                                    .cloned()
                            })
                        };
                        value
                            .filter(|v| !v.has_xz())
                            .and_then(|v| v.to_i64())
                            .filter(|&n| n > 0)
                            .map(|n| (0, n - 1))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some((l, r)) = bounds {
                lo = l.min(r);
                hi = l.max(r);
                descending = l > r;
            }
        }
        let dt = self.class_prop_decl_type(&cd, leaf)?.clone();
        let dt = self
            .bind_type_params_in(&dt, &|n| self.resolve_type_param_binding(n))
            .unwrap_or(dt);
        let resolved = self.resolve_dt(&dt);
        let env = super::elaborate::ParamEnv::Overlay {
            base: &self.module.parameters,
            top: &param_overrides,
        };
        let width = super::elaborate::resolve_type_width_env(
            &resolved,
            Some(&env),
            Some(&self.module.typedefs),
        );
        Some(ClassArrayLayout {
            lo,
            hi,
            width: if width > 0 {
                width
            } else {
                fallback_width.max(1)
            },
            signed: self.type_is_signed_concrete(&dt),
            two_state: super::elaborate::is_type_two_state_resolved(
                &dt,
                &self.module.typedef_types,
            ),
            string: matches!(
                resolved,
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::String,
                    ..
                }
            ),
            real: matches!(resolved, DataType::Real { .. }),
            descending,
            data_type: resolved,
        })
    }

    /// §10.9.1 / §10.8: pattern elements are assigned in the context of the
    /// declared element type, including its width, signing and state domain.
    fn class_array_element_value(&mut self, expr: &Expression, layout: &ClassArrayLayout) -> Value {
        let value = if layout.string || layout.real {
            self.eval_expr(expr)
        } else {
            self.eval_expr_ctx(expr, layout.width)
        };
        self.fit_class_array_element(value, layout)
    }

    fn fit_class_array_element(&self, value: Value, layout: &ClassArrayLayout) -> Value {
        if layout.string {
            return value;
        }
        if layout.real {
            return Value::from_f64(value.to_f64());
        }
        let mut value = self.fit_pattern_item_value(value, layout.width);
        if layout.two_state {
            value = value.to_two_state();
        }
        value.is_signed = layout.signed;
        value
    }

    pub(super) fn materialize_class_param_array(
        &mut self,
        class: &str,
        leaf: &str,
        spec: Option<&(String, String)>,
    ) -> Option<String> {
        let signature = match spec {
            Some((base, sig)) => {
                let sig = self.canonicalize_spec_sig(base, sig);
                if base == class {
                    sig
                } else {
                    self.ancestor_spec(base, &sig, class)?
                }
            }
            None => self.canonicalize_spec_sig(class, ""),
        };
        let key = format!("{}#{}::{}", class, signature, leaf);
        if self.class_param_arrays.contains_key(&key) {
            return Some(key);
        }
        let cd = self.module.classes.get(class)?.clone();
        let explicit = cd
            .param_order
            .iter()
            .position(|p| p == leaf)
            .and_then(|p| Self::spec_arg_at(&signature, p))
            .filter(|f| f.trim() != leaf)
            .and_then(Self::parse_spec_arg_expr);
        let init = explicit
            .or_else(|| cd.property_inits.get(leaf).cloned())
            .or_else(|| {
                cd.param_defaults
                    .iter()
                    .find(|(n, _)| n == leaf)
                    .and_then(|(_, e)| e.clone())
            })?;
        let saved_spec = self.current_spec.replace((class.to_string(), signature));
        self.class_context_stack.push(Some(class.to_string()));
        self.this_stack.push(None);
        // §6.20.2: a constant is evaluated in its declaration's scope. The
        // caller's locals/formals must neither change nor poison this cache.
        let frame = self.take_pooled_frame();
        self.push_local_frame(frame);
        let saved_dyn = std::mem::take(&mut self.local_dyn);
        let saved_formal = std::mem::take(&mut self.formal_dyn);
        let built = self.build_class_param_array(class, leaf, &init, &key);
        self.local_dyn = saved_dyn;
        self.formal_dyn = saved_formal;
        self.pop_local_frame();
        self.this_stack.pop();
        self.class_context_stack.pop();
        self.current_spec = saved_spec;
        built.map(|_| key)
    }

    pub(super) fn class_param_typedef_unpacked_bounds(
        &self,
        cd: &super::elaborate::ElaboratedClass,
        leaf: &str,
    ) -> Option<(i64, i64, u32, bool)> {
        use crate::ast::types::UnpackedDimension as UD;
        let DataType::TypeReference { name, .. } = cd.property_types.get(leaf)? else {
            return None;
        };
        let dims = self
            .module
            .typedef_unpacked_dims
            .get(&name.qualified())
            .or_else(|| self.module.typedef_unpacked_dims.get(&name.name.name))?;
        let (lo, hi, desc) = match dims.first()? {
            UD::Expression { expr, .. } => {
                let n = super::elaborate::const_eval_i64_with_params(
                    expr,
                    Some(&self.module.parameters),
                )?;
                (0, n - 1, false)
            }
            UD::Range { left, right, .. } => {
                let l = super::elaborate::const_eval_i64_with_params(
                    left,
                    Some(&self.module.parameters),
                )?;
                let r = super::elaborate::const_eval_i64_with_params(
                    right,
                    Some(&self.module.parameters),
                )?;
                (l.min(r), l.max(r), l > r)
            }
            _ => return None,
        };
        let resolved = self.resolve_dt(cd.property_types.get(leaf)?);
        let ew = super::elaborate::resolve_type_width(
            &resolved,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        )
        .max(1);
        Some((lo, hi, ew, desc))
    }

    fn build_class_param_array(
        &mut self,
        class: &str,
        leaf: &str,
        init: &Expression,
        key: &str,
    ) -> Option<()> {
        let layout = self.class_array_layout(class, leaf)?;
        let count = usize::try_from(layout.hi.checked_sub(layout.lo)?.checked_add(1)?).ok()?;
        let default = layout.default_value();
        // Seed before evaluating element expressions so a malformed cyclic
        // declaration cannot recursively materialize itself without a bound.
        self.class_param_arrays.insert(
            key.to_string(),
            ClassParamArray {
                lo: layout.lo,
                hi: layout.hi,
                descending: layout.descending,
                default: default.clone(),
                elems: vec![default; count],
            },
        );
        match &init.peel_typed_pattern().kind {
            ExprKind::AssignmentPattern(items) => {
                for (index, value) in self.class_array_pattern_values(items, &layout) {
                    self.class_param_arrays.get_mut(key)?.elems[(index - layout.lo) as usize] =
                        value;
                }
                Some(())
            }
            ExprKind::Concatenation(exprs) => {
                for (pos, expr) in exprs.iter().take(count).enumerate() {
                    let index = if layout.descending {
                        layout.hi - pos as i64
                    } else {
                        layout.lo + pos as i64
                    };
                    let value = self.class_array_element_value(expr, &layout);
                    self.class_param_arrays.get_mut(key)?.elems[(index - layout.lo) as usize] =
                        value;
                }
                Some(())
            }
            _ => None,
        }
    }

    /// §8.25: object-qualified and bare method reads of a parameter array
    /// use the same specialization's immutable values as class-qualified reads.
    pub(super) fn initialize_class_constant_array(
        &mut self,
        handle: usize,
        class: &str,
        leaf: &str,
    ) -> bool {
        let Some(cd) = self.module.classes.get(class) else {
            return false;
        };
        if (!cd.array_properties.contains_key(leaf)
            && self.class_param_typedef_unpacked_bounds(cd, leaf).is_none())
            || !(cd.param_order.iter().any(|name| name == leaf)
                || (cd.properties.get(leaf).is_some_and(|s| s.is_const)
                    && !cd.property_order.iter().any(|p| p == leaf)))
            || self
                .class_prop_struct(handle, leaf)
                .is_some_and(|s| Self::spreads_member_wise(&s))
        {
            return false;
        }
        let Some(inst) = self.heap.get(handle).and_then(|i| i.as_ref()) else {
            return false;
        };
        let spec = inst.spec().cloned().unwrap_or_else(|| {
            (
                inst.class_name.to_string(),
                self.canonicalize_spec_sig(&inst.class_name, ""),
            )
        });
        let Some(key) = self.materialize_class_param_array(class, leaf, Some(&spec)) else {
            return false;
        };
        let Some(arr) = self.class_param_arrays.get(&key) else {
            return false;
        };
        let (lo, hi, width, descending, elems) = (
            arr.lo,
            arr.hi,
            arr.default.width,
            arr.descending,
            arr.elems.clone(),
        );
        let scoped = format!("{}#{}", handle, leaf);
        class_metadata!(self.module.arrays, insert(scoped.clone(), (lo, hi, width)));
        if descending {
            class_metadata!(self.module.descending_arrays, insert(scoped.clone()));
        } else {
            class_metadata!(self.module.descending_arrays, remove(&scoped));
        }
        self.widths.insert(scoped.clone(), width);
        for (offset, value) in elems.into_iter().enumerate() {
            let name = format!("{}[{}]", scoped, lo + offset as i64);
            self.widths.insert(name.clone(), width);
            self.sig_insert(name, value);
        }
        true
    }

    /// §6.11.1, §8.25: `(signed, two_state)` of the declared element type of
    /// the static class array `member` of `cd`, when that type is integral
    /// (an integer atom or vector, an enum or a packed struct), including a
    /// type parameter bound to one in the active specialization. None for
    /// any other element type (string, real, handle, unpacked aggregate) or
    /// a member that is no static array. `spec` replaces the active
    /// specialization when given.
    pub(super) fn static_array_integral_elem(
        &self,
        cd: &super::elaborate::ElaboratedClass,
        member: &str,
        spec: Option<(String, String)>,
    ) -> Option<(bool, bool)> {
        if !cd.static_nd_arrays.contains_key(member)
            && !cd.static_fixed_arrays.iter().any(|(n, ..)| n == member)
        {
            return None;
        }
        let dt = cd.property_types.get(member)?;
        let tds = &self.module.typedef_types;
        let integral = |dt: &DataType| match dt {
            DataType::IntegerVector { .. } | DataType::IntegerAtom { .. } | DataType::Enum(_) => {
                true
            }
            DataType::Struct(su) => su.packed,
            _ => false,
        };
        let resolved = super::elaborate::resolve_typedef_chain(dt, tds);
        if integral(resolved) {
            return Some((
                super::elaborate::is_type_signed_resolved(dt, tds),
                super::elaborate::is_type_two_state_resolved(dt, tds),
            ));
        }
        // §8.25: an element typed by a type parameter (`static T S[2][2]`)
        // takes the binding of the active specialization.
        let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            ..
        } = resolved
        else {
            return None;
        };
        if name.has_scope() || !dimensions.is_empty() || !type_args.is_empty() {
            return None;
        }
        let bound = match spec {
            Some(_) => self.resolve_type_param_with(&name.name.name, &spec),
            None => self.resolve_type_param_binding(&name.name.name),
        }?;
        if let Some(bdt) = tds.get(bound.as_str())
            && !integral(super::elaborate::resolve_typedef_chain(bdt, tds))
        {
            return None;
        }
        Some((
            self.concrete_type_signed(&bound)?,
            self.concrete_type_two_state(&bound),
        ))
    }

    /// The class that declares the static class array store `key` (`Cls::S`,
    /// or a specialization's `Cls#sig::S`), and the member's name.
    fn static_array_store_class<'k>(
        &self,
        key: &'k str,
    ) -> Option<(&super::elaborate::ElaboratedClass, &'k str)> {
        let (cls, member) = key.rsplit_once("::")?;
        let cd = self
            .module
            .classes
            .get(cls)
            .or_else(|| self.module.classes.get(cls.split('#').next()?))?;
        Some((cd, member))
    }

    /// §8.9: is `key` the store of a whole static class array, of one or more
    /// dimensions (`Cls::S`, `Cls#sig::S`)?
    pub(super) fn is_static_class_array(&self, key: &str) -> bool {
        self.static_array_store_class(key)
            .is_some_and(|(cd, m)| cd.static_fixed_arrays.iter().any(|(n, ..)| n == m))
    }

    /// §7.4.5, §8.9: the declared `(left, right)` bounds of each dimension of
    /// the static class array store `key`.
    pub(super) fn static_class_array_dims(&self, key: &str) -> Option<Vec<(i64, i64)>> {
        let shape = self.foreach_dims(key)?;
        Some(match self.unpacked_decl_dims_opt(key) {
            Some(d) if d.len() == shape.len() => d.to_vec(),
            _ => shape,
        })
    }

    /// §8.25: the element type of the static class array store `key`, with
    /// the type parameters and the width of its specialization.
    pub(super) fn static_class_array_elem_type(&self, key: &str) -> Option<DataType> {
        let (cd, member) = self.static_array_store_class(key)?;
        let dt = self.class_prop_decl_type(cd, member)?.clone();
        let spec = self.static_array_store_spec(key);
        let dt = self
            .bind_type_params_in(&dt, &|n| self.resolve_type_param_with(n, &spec))
            .unwrap_or(dt);
        let dt = self.resolve_dt(&dt);
        Some(self.array_store_elem_type(key, dt))
    }

    /// §8.25: `dt`, the declared element type of the class array store `key`,
    /// at the element width of the store: `logic [W-1:0]` names a parameter
    /// of the class, whose value is the specialization's.
    pub(super) fn array_store_elem_type(&self, key: &str, mut dt: DataType) -> DataType {
        let Some(width) = self
            .array_bounds_opt(key)
            .map(|(_, _, w)| w)
            .or_else(|| self.array_2d_opt(key).map(|(_, _, w)| w))
            .or_else(|| self.array_nd_opt(key).map(|(_, w)| w))
            .filter(|&w| w > 0)
        else {
            return dt;
        };
        let declared = super::elaborate::resolve_type_width(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        if declared != width
            && let DataType::IntegerVector { dimensions, .. } = &mut dt
        {
            use crate::ast::types::PackedDimension;
            let bound =
                |v: u32| Box::new(Self::int_lit_expr(i64::from(v), crate::ast::Span::dummy()));
            let range = |w: u32| PackedDimension::Range {
                left: bound(w - 1),
                right: bound(0),
                span: crate::ast::Span::dummy(),
            };
            // §7.4.1: in `logic [3:0][W-1:0]` the parameter sizes one
            // dimension, and the others keep their literal ranges.
            let literal = |d: &PackedDimension| {
                let PackedDimension::Range { left, right, .. } = d else {
                    return None;
                };
                let l = crate::elaborate::const_eval_i64_with_params(left, None)?;
                let r = crate::elaborate::const_eval_i64_with_params(right, None)?;
                u32::try_from(l.abs_diff(r).checked_add(1)?).ok()
            };
            let sizes: Vec<Option<u32>> = dimensions.iter().map(literal).collect();
            let known = sizes
                .iter()
                .flatten()
                .try_fold(1u32, |n, &d| n.checked_mul(d));
            match (sizes.iter().filter(|d| d.is_none()).count(), known) {
                (1, Some(n)) if width % n == 0 => {
                    for (dim, size) in dimensions.iter_mut().zip(&sizes) {
                        if size.is_none() {
                            *dim = range(width / n);
                        }
                    }
                }
                _ => *dimensions = vec![range(width)],
            }
        }
        dt
    }

    /// §8.25: the specialization that the static class array store `key`
    /// (`Cls#sig::S`) belongs to.
    pub(super) fn static_array_store_spec(&self, key: &str) -> Option<(String, String)> {
        let (head, _) = key.rsplit_once("::")?;
        let (base, sig) = head.split_once('#')?;
        // §23.9: a class of one of several module instances adds `@inst`.
        let sig = match sig.rsplit_once('@') {
            Some((sig, _)) if self.any_multi_modclass() => sig,
            _ => sig,
        };
        Some((base.to_string(), sig.to_string()))
    }

    /// §8.9, §10.7, §6.11.1: a value stored into the element cell `elem` of
    /// the static class array store `key` (`Cls::S`), fitted to the declared
    /// element type: its width, its signedness and, for a two-state type,
    /// x/z bits as 0 (§6.12.2: a real rounds). The cells of these shared
    /// stores live in the dynamic signal map, where no typed slot fits them,
    /// so `S[1][0] = -3` of a `byte` element held a 32-bit signed value and
    /// `S[1][0] + u` sign-extended it in an unsigned expression (§11.8.1).
    /// None for any other store or a non-integral element type.
    pub(super) fn fit_static_class_array_elem(
        &self,
        key: &str,
        elem: &str,
        val: &Value,
    ) -> Option<Value> {
        if !key.contains("::") {
            return None;
        }
        let (cd, member) = self.static_array_store_class(key)?;
        let spec = self.static_array_store_spec(key);
        let (signed, two_state) = self.static_array_integral_elem(cd, member, spec)?;
        let w = self.widths.get(elem).copied().filter(|&w| w > 0)?;
        let mut fitted = if val.is_real {
            Self::real_to_int(val.to_f64(), w)
        } else if val.width != w || val.is_fill {
            val.resize_for_assign(w)
        } else {
            val.clone()
        };
        if two_state {
            fitted = fitted.to_two_state();
        }
        fitted.is_signed = signed;
        Some(fitted)
    }

    /// §6.8, §6.11.1: the default cell of the static class array `prop` of
    /// `class` (§8.9): x for a four-state element, 0 for a two-state one, at
    /// `width`, signed when the declared integral element type is.
    pub(super) fn static_class_array_default(&self, class: &str, prop: &str, width: u32) -> Value {
        let cd = self.module.classes.get(class);
        let kind = cd.and_then(|cd| self.static_array_integral_elem(cd, prop, None));
        let two_state = match kind {
            Some((_, ts)) => ts,
            None => cd
                .and_then(|c| c.property_types.get(prop))
                .is_some_and(|dt| {
                    super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
                }),
        };
        let mut v = if two_state {
            Value::zero(width)
        } else {
            Value::all_x(width)
        };
        v.is_signed = kind.is_some_and(|(signed, _)| signed);
        v
    }

    /// §8.9 / §10.9.1: fixed static arrays share their initialized cells;
    /// patterns use the same keys, directions and conversions as constants.
    /// §7.4.5, §8.9: does `class`'s static `prop` get a multi-dimensional
    /// store of elements? Not for an unpacked struct element: its members
    /// keep their own cells (`C::s[i][j].m`), which the member paths read and
    /// write.
    pub(super) fn static_nd_store_applies(&self, class: &str, prop: &str) -> bool {
        let Some(cd) = self.module.classes.get(class) else {
            return false;
        };
        cd.static_nd_arrays.contains_key(prop)
            && !cd
                .property_types
                .get(prop)
                .is_some_and(|dt| self.unpacked_struct_of(dt).is_some())
    }

    /// §7.4.5, §8.9: one shared store for a multi-dimensional static array
    /// (`static int S[2][2]`) under `key`: a 2-D or N-D shape with a cell per
    /// element (`C::S[1][0]`), each at its type's default (§6.8: x for a
    /// four-state element, 0 for a two-state one).
    pub(super) fn register_static_nd_store(
        &mut self,
        class: &str,
        prop: &str,
        key: &str,
        shape: &[(i64, i64)],
        width: u32,
    ) {
        let default = self.static_class_array_default(class, prop, width);
        // §7.2.1: a packed-struct element's members select from the element
        // cell by the struct layout, keyed like a module array's.
        let fields = self
            .module
            .classes
            .get(class)
            .and_then(|c| c.property_types.get(prop))
            .and_then(|dt| {
                super::elaborate::packed_struct_field_layout(
                    dt,
                    &self.module.parameters,
                    &self.module.typedefs,
                    &self.module.typedef_types,
                )
            })
            .filter(|f| !f.is_empty());
        if let Some(fields) = fields {
            class_metadata!(
                self.module.packed_struct_fields,
                insert(key.to_string(), fields)
            );
        }
        if shape.len() == 2 {
            class_metadata!(
                self.module.arrays_2d,
                insert(key.to_string(), (shape[0], shape[1], width))
            );
        } else {
            class_metadata!(
                self.module.arrays_nd,
                insert(key.to_string(), (shape.to_vec(), width))
            );
        }
        self.register_static_decl_dims(class, prop, key, shape);
        let total: i64 = shape.iter().map(|&(lo, hi)| (hi - lo + 1).max(0)).product();
        if total <= 0 || total > 65536 {
            return;
        }
        let mut idx: Vec<i64> = shape.iter().map(|d| d.0).collect();
        'fill: loop {
            let mut elem = key.to_string();
            for v in &idx {
                elem.push('[');
                Self::push_i64(&mut elem, *v);
                elem.push(']');
            }
            self.widths.insert(elem.clone(), width);
            if !self.signals.contains_key(&elem) {
                self.signals.insert(elem, default.clone());
            }
            let mut k = shape.len();
            loop {
                if k == 0 {
                    break 'fill;
                }
                k -= 1;
                idx[k] += 1;
                if idx[k] <= shape[k].1 {
                    break;
                }
                idx[k] = shape[k].0;
            }
        }
    }

    /// §7.6, §8.9: record the declared bounds of the static array `prop` of
    /// `class`, stored at `key` with the bounds `shape`: a copy, a pattern
    /// and `%p` pair the elements from the left bounds. Bounds that name a
    /// constant of the class are the active specialization's (§8.25).
    pub(super) fn register_static_decl_dims(
        &mut self,
        class: &str,
        prop: &str,
        key: &str,
        shape: &[(i64, i64)],
    ) {
        let Some(cd) = self.module.classes.get(class) else {
            return;
        };
        let recorded = cd.array_prop_decl_dims.get(prop).cloned();
        let evaluated = cd.param_sized_props.get(prop).cloned().and_then(|dims| {
            self.class_context_stack.push(Some(class.to_string()));
            self.this_stack.push(None);
            let bounds = self.eval_static_nd_bounds(&dims);
            self.this_stack.pop();
            self.class_context_stack.pop();
            bounds
        });
        let fits = |d: &Vec<(i64, i64)>| {
            d.len() == shape.len()
                && d.iter()
                    .zip(shape)
                    .all(|(&(l, r), &(lo, hi))| (l.min(r), l.max(r)) == (lo, hi))
        };
        let Some(dims) = evaluated
            .filter(fits)
            .or(recorded.filter(fits))
            .filter(|d| d.iter().any(|&(l, r)| l > r))
        else {
            return;
        };
        if dims[0].0 > dims[0].1 {
            class_metadata!(self.module.descending_arrays, insert(key.to_string()));
        }
        class_metadata!(
            self.module.unpacked_decl_dims,
            insert(key.to_string(), dims)
        );
    }

    /// §8.25: the declared (left, right) bounds of a static array whose bounds
    /// name class parameters, evaluated in the active specialization. None
    /// when a bound is not a known constant or a size is not positive.
    pub(super) fn eval_static_nd_bounds(
        &mut self,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::UnpackedDimension as UD;
        dims.iter()
            .map(|d| match d {
                UD::Range { left, right, .. } => {
                    let l = self.eval_expr(left);
                    let r = self.eval_expr(right);
                    if l.has_xz() || r.has_xz() {
                        return None;
                    }
                    Some((l.to_i64()?, r.to_i64()?))
                }
                UD::Expression { expr, .. } => {
                    let n = self.eval_expr(expr);
                    if n.has_xz() {
                        return None;
                    }
                    n.to_i64().filter(|&v| v > 0).map(|n| (0, n - 1))
                }
                _ => None,
            })
            .collect()
    }

    /// §10.9.1: a nested positional pattern initializing a multi-dimensional
    /// static array stores each leaf in its element cell, from the left
    /// bound of every dimension.
    pub(super) fn store_static_nd_init(
        &mut self,
        key: &str,
        init: &Expression,
        shape: &[(i64, i64)],
        width: u32,
    ) {
        let bounds = self
            .unpacked_decl_dims_of(key)
            .filter(|d| d.len() == shape.len())
            .unwrap_or_else(|| shape.to_vec());
        self.store_static_nd_items(key, init, &bounds, width);
    }

    /// `store_static_nd_init` for the elements of `key`, whose remaining
    /// dimensions have the declared (left, right) `bounds`.
    fn store_static_nd_items(
        &mut self,
        key: &str,
        init: &Expression,
        bounds: &[(i64, i64)],
        width: u32,
    ) {
        let init = Self::unparen(init.peel_typed_pattern());
        let Some((&(left, right), rest)) = bounds.split_first() else {
            // §10.7: the element keeps its own sign, not the item's.
            let signed = self.signals.get(key).is_some_and(|v| v.is_signed);
            let mut v = self.eval_expr(init).resize(width);
            if !v.is_real {
                v.is_signed = signed;
            }
            self.signals.insert(key.to_string(), v);
            return;
        };
        let ExprKind::AssignmentPattern(items) = &init.kind else {
            return;
        };
        let ordered: Vec<&Expression> = items
            .iter()
            .filter_map(|it| match it {
                AssignmentPatternItem::Ordered(e) => Some(e),
                _ => None,
            })
            .collect();
        if ordered.len() != items.len() || ordered.len() as i64 != (left - right).abs() + 1 {
            return;
        }
        let step = if left > right { -1 } else { 1 };
        for (k, e) in ordered.into_iter().enumerate() {
            let mut elem = key.to_string();
            elem.push('[');
            Self::push_i64(&mut elem, left + step * k as i64);
            elem.push(']');
            self.store_static_nd_items(&elem, e, rest, width);
        }
    }

    pub(super) fn initialize_class_fixed_array(
        &mut self,
        class: &str,
        leaf: &str,
        init: &Expression,
    ) {
        let signature = self.canonicalize_spec_sig(class, "");
        let saved_spec = self.current_spec.replace((class.to_string(), signature));
        self.class_context_stack.push(Some(class.to_string()));
        self.this_stack.push(None);
        if let Some(layout) = self.class_array_layout(class, leaf) {
            self.store_class_fixed_array_init(&format!("{class}::{leaf}"), init, &layout);
        }
        self.this_stack.pop();
        self.class_context_stack.pop();
        self.current_spec = saved_spec;
    }

    /// §10.9.1 and §10.10: both pattern and unpacked concatenation
    /// initializers store elements in declared order, starting at the left bound.
    pub(super) fn store_class_fixed_array_init(
        &mut self,
        key: &str,
        init: &Expression,
        layout: &ClassArrayLayout,
    ) {
        let init = Self::unparen(init.peel_typed_pattern());
        // §7.2: an unpacked struct element is read member by member.
        if let ExprKind::AssignmentPattern(items) = &init.kind
            && self.is_member_wise_type(&layout.data_type)
        {
            let indices = layout.indices();
            let elements = self.pattern_elems_for_type(items, &indices, &layout.data_type);
            for (index, expr) in indices.into_iter().zip(elements) {
                if let Some(expr) = expr {
                    self.assign_pattern_or_leaf(
                        &format!("{key}[{index}]"),
                        &layout.data_type,
                        expr,
                    );
                }
            }
            return;
        }
        let values = if let ExprKind::AssignmentPattern(items) = &init.kind {
            self.class_array_pattern_values(items, layout)
        } else {
            let values = match &init.kind {
                ExprKind::Concatenation(items) => {
                    self.unpacked_concat_operand_values(items.iter().collect(), true, None)
                }
                _ => {
                    let Some(values) = self.unpacked_item_values(init) else {
                        return;
                    };
                    values
                }
            };
            let indices = layout.indices();
            if values.len() != indices.len() {
                return;
            }
            indices
                .into_iter()
                .zip(values.into_iter().map(|v| self.fit_class_array_element(v, layout)))
                .collect()
        };
        for (index, value) in values {
            self.sig_insert(format!("{key}[{index}]"), value);
        }
    }

    pub(super) fn class_array_pattern_values(
        &mut self,
        items: &[AssignmentPatternItem],
        layout: &ClassArrayLayout,
    ) -> Vec<(i64, Value)> {
        let indices = layout.indices();
        let elements = self.pattern_elems_for_type(items, &indices, &layout.data_type);
        indices
            .into_iter()
            .zip(elements)
            .filter_map(|(index, expr)| {
                expr.map(|expr| (index, self.class_array_element_value(expr, layout)))
            })
            .collect()
    }

    /// Parse a specialization-argument fragment into an `Expression` by
    /// wrapping it in a scratch `localparam` declaration (the same trick
    /// `param_default_fragment` uses). Needed for assignment-pattern
    /// arguments (`#(4, '{9, 8, 7, 6})`) whose element expressions the
    /// scalar fragment evaluator cannot spell.
    pub(super) fn parse_spec_arg_expr(text: &str) -> Option<Expression> {
        use crate::ast::decl::{ModuleItem, ParameterKind};
        let src = format!(
            "module __xezim_spec_arg; localparam int __xezim_v [1] = {};\nendmodule\n",
            text
        );
        let tokens = crate::lexer::Lexer::new(&src).tokenize();
        let mut parser = sv_parser::parse::Parser::new(tokens);
        let parsed = parser.parse_source_text();
        if parser
            .diagnostics()
            .iter()
            .any(|d| d.severity == sv_parser::diagnostics::Severity::Error)
        {
            return None;
        }
        let crate::ast::Description::Module(m) = parsed.descriptions.into_iter().next()? else {
            return None;
        };
        m.items.into_iter().find_map(|it| match it {
            ModuleItem::LocalparamDeclaration(pd) => match pd.kind {
                ParameterKind::Data { assignments, .. } => {
                    assignments.into_iter().next().and_then(|a| a.init)
                }
                _ => None,
            },
            _ => None,
        })
    }
}
