//! Simulator class specialization.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// §8.25 / §8.15: one step up from a specialization LEVEL, as
/// `spec_level_hop` finds it. A level is the `(origin, sig)` pair an entry
/// name does not fully encode, so a walk of it must distinguish a chain that
/// ended unmatched from one it cannot read.
pub(super) enum SpecHop {
    /// The base level, with this level's arguments substituted into it.
    Level(String, String),
    /// The class declares no base: the chain is complete and unmatched.
    Root,
    /// A hop this pass cannot spell, so the relation is not known.
    Unknown,
}

impl Simulator {
    /// §8.25 / A.4.1.1: a class specialization written inside an `extends`
    /// argument with named parameter assignments (`base #(.REQ(REQ))` in
    /// `extends wrap #(.BASE(base #(.REQ(REQ))))`), spelled by POSITION in
    /// that class's `param_order`, the way `place_named_extends_args` places
    /// the outer list: an argument projected out of the binding (`BASE#[i]`)
    /// is read by position, and read `.REQ(REQ)` as the first argument. A
    /// slot the list does not name takes the class's default, folded against
    /// the slots before it; a trailing one is left off. Nested lists are
    /// placed first. `None` when there is nothing to place, or a default
    /// cannot be spelled here (the text is then kept as written).
    pub(super) fn positional_spec_text(&self, frag: &str) -> Option<String> {
        let f = frag.trim();
        let open = f.find("#(")?;
        let inner = f[open + 2..].strip_suffix(')')?;
        let head = f[..open].trim();
        let mut args: Vec<String> = Self::split_spec_args(inner)
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        let mut changed = false;
        for a in args.iter_mut() {
            let (name, value) = match Self::named_spec_arg(a) {
                Some((n, v)) => (Some(n.to_string()), v.to_string()),
                None => (None, a.clone()),
            };
            if let Some(placed) = self.positional_spec_text(&value) {
                *a = match name {
                    Some(n) => format!(".{}({})", n, placed),
                    None => placed,
                };
                changed = true;
            }
        }
        // A.4.1.1: a list is all-named or all-ordered.
        if args.is_empty() || !args.iter().all(|a| Self::named_spec_arg(a).is_some()) {
            return changed.then(|| format!("{}#({})", head, args.join(",")));
        }
        let cd = self.module.classes.get(head)?;
        let order = &cd.param_order;
        let mut slots: Vec<Option<String>> = vec![None; order.len()];
        for a in &args {
            let (n, v) = Self::named_spec_arg(a)?;
            let i = order.iter().position(|p| p == n)?;
            slots[i] = (!v.is_empty()).then(|| v.to_string());
        }
        let used = slots.iter().rposition(|s| s.is_some()).map_or(0, |i| i + 1);
        let mut placed: Vec<String> = Vec::with_capacity(used);
        for (i, slot) in slots.into_iter().take(used).enumerate() {
            let v = match slot {
                Some(v) => v,
                None => self.param_default_fragment(cd, i, &placed)?,
            };
            placed.push(v);
        }
        Some(format!("{}#({})", head, placed.join(",")))
    }

    /// `positional_spec_text` over each `extends` argument of `cname`.
    pub(super) fn place_nested_named_spec_args(&mut self, cname: &str) {
        let Some(cd) = self.module.classes.get(cname) else {
            return;
        };
        if !cd.extends_type_args.iter().any(|a| a.contains("#(")) {
            return;
        }
        let texts: Vec<Option<String>> = cd
            .extends_type_args
            .iter()
            .map(|a| self.positional_spec_text(a))
            .collect();
        if texts.iter().all(Option::is_none) {
            return;
        }
        if let Some(cd) = self
            .module
            .classes
            .get_mut(cname)
            .map(std::sync::Arc::make_mut)
        {
            for (a, t) in std::sync::Arc::make_mut(&mut cd.extends_type_args).iter_mut().zip(texts) {
                if let Some(t) = t {
                    *a = t;
                }
            }
        }
    }

    /// §6.20.2, §8.25 (#1799, #1800): fold constant integer expressions
    /// (`-5`, `2 + 3`, `-(2 + 3)`, `.N(-5)`, `$clog2(8)`, `int'(5)`) and
    /// preserve based/signed literals (`'h10`, `8'shFB`) in a class's
    /// `extends` arguments before `place_named_extends_args`.
    pub(super) fn fold_constant_extends_args(&mut self, cname: &str) {
        let Some(cd) = self.module.classes.get(cname) else {
            return;
        };
        if cd.extends_type_args.is_empty()
            || cd.extends_type_args.len() != cd.extends_args.len()
        {
            return;
        }
        fn is_const_extends_expr(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Number(__n)
                    if matches!(
                        &**__n,
                        NumberLiteral::Integer { .. } | NumberLiteral::UnbasedUnsized(_)
                    ) => true,
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => is_const_extends_expr(x),
                ExprKind::Binary { left, right, .. } => {
                    is_const_extends_expr(left) && is_const_extends_expr(right)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    is_const_extends_expr(condition)
                        && is_const_extends_expr(then_expr)
                        && is_const_extends_expr(else_expr)
                }
                ExprKind::SystemCall(bx_system_call)
                    if matches!(
                        bx_system_call.name.as_str(),
                        "$clog2"
                            | "$signed"
                            | "$unsigned"
                            | "$__xz_type_cast"
                            | "$__xz_size_cast"
                            | "$__xz_named_cast"
                    ) =>
                {let (name, args) = (&bx_system_call.name, &bx_system_call.args);
                    let start = if matches!(name.as_str(), "$__xz_type_cast" | "$__xz_named_cast") {
                        1
                    } else {
                        0
                    };
                    args.iter().skip(start).all(is_const_extends_expr)
                }
                _ => false,
            }
        }
        fn expr_has_based_literal(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Number(bx_number) => match &**bx_number {
                    NumberLiteral::Integer {
                        size,
                        signed,
                        base,
                        ..
                    } => !(matches!(base, NumberBase::Decimal) && size.is_none() && *signed),
                    NumberLiteral::UnbasedUnsized(_) => true,
                    _ => false,
                },
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                    expr_has_based_literal(x)
                }
                ExprKind::Binary { left, right, .. } => {
                    expr_has_based_literal(left) || expr_has_based_literal(right)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    expr_has_based_literal(condition)
                        || expr_has_based_literal(then_expr)
                        || expr_has_based_literal(else_expr)
                }
                ExprKind::SystemCall(bx_system_call1) => { let args = &bx_system_call1.args; args.iter().any(expr_has_based_literal) },
                _ => false,
            }
        }
        fn spec_literal_text(e: &Expression) -> Option<String> {
            let ExprKind::Number(__n) = &e.kind else {
                return None;
            };
            let NumberLiteral::Integer {
                size,
                signed,
                base,
                value,
                ..
            } = &**__n
            else {
                return None;
            };
            if matches!(base, NumberBase::Decimal) && size.is_none() && *signed {
                return None;
            }
            let b = match base {
                NumberBase::Binary => 'b',
                NumberBase::Octal => 'o',
                NumberBase::Hex => 'h',
                NumberBase::Decimal => 'd',
            };
            let sz = size.map(|s| s.to_string()).unwrap_or_default();
            let sgn = if *signed { "s" } else { "" };
            Some(format!("{sz}'{sgn}{b}{value}"))
        }
        let base_cd = cd.extends.as_ref().and_then(|b| self.module.classes.get(b));
        let shadowed: Vec<&str> = cd
            .type_param_names
            .iter()
            .chain(cd.param_order.iter())
            .chain(cd.typedef_names.iter())
            .map(String::as_str)
            .collect();
        let mut updates: Vec<(usize, String)> = Vec::new();
        for (i, (text, expr)) in cd
            .extends_type_args
            .iter()
            .zip(cd.extends_args.iter())
            .enumerate()
        {
            let (named_prefix, raw_text) = match Self::named_spec_arg(text) {
                Some((n, v)) => (Some(n), v.trim()),
                None => (None, text.trim()),
            };
            let inner = match &expr.kind {
                ExprKind::NamedArg(bx_named_arg) if bx_named_arg.expr.is_some() => { let Some(x) = bx_named_arg.expr.as_ref() else { unreachable!() }; x.as_ref() },
                _ => expr,
            };
            // §20.6.2: `extends mem #($bits(addr_t))` sizes by the width of
            // a design typedef the class's own names do not hide.
            let bits_folded = self.fold_spec_bits_of_types(inner, &shadowed);
            let inner = &bits_folded;
            // Determine whether the target base parameter is a typed integral
            // parameter: untyped parameters must preserve width/signing of
            // based/sized literals (`extends cpl#(-8'd5)`, `extends cpl#('h10)`).
            let target_typed = match base_cd {
                Some(bcd) => {
                    let pname = match named_prefix {
                        Some(n) => Some(n),
                        None => bcd.param_order.get(i).map(String::as_str),
                    };
                    pname.is_some_and(|p| self.value_param_integral_context(&bcd.name, p).is_some())
                }
                None => true,
            };
            let already_plain_dec = {
                let b = raw_text.as_bytes();
                let d = b.strip_prefix(b"-").unwrap_or(b);
                !d.is_empty() && d.iter().all(u8::is_ascii_digit)
            };
            let replacement = if !target_typed && expr_has_based_literal(inner) {
                spec_literal_text(inner)
            } else if !already_plain_dec && is_const_extends_expr(inner) {
                crate::elaborate::const_eval_class_param_i64(inner, None)
                    .map(|v| v.to_string())
                    .or_else(|| spec_literal_text(inner))
            } else {
                None
            };
            if let Some(val_txt) = replacement {
                let new_text = match named_prefix {
                    Some(n) => format!(".{}({})", n, val_txt),
                    None => val_txt,
                };
                if new_text != *text {
                    updates.push((i, new_text));
                }
            }
        }
        if !updates.is_empty()
            && let Some(cd) = self.module.classes.get_mut(cname).map(std::sync::Arc::make_mut)
        {
            for (i, new_text) in updates {
                std::sync::Arc::make_mut(&mut cd.extends_type_args)[i] = new_text;
            }
        }
    }

    /// §8.25.1 (#1844): an `extends` argument naming a type through a class
    /// specialization (`extends holder #(box#(PX)::item_t)`) is spelled with
    /// that specialization's arguments folded (`box#(5)::item_t`), as a
    /// declaration of the same type is (`expr_to_spec_fragment`), so the
    /// base's type parameter binds to that type. An argument that names one
    /// of the class's own parameters is left for each specialization to bind.
    pub(super) fn fold_scoped_type_extends_args(&mut self, cname: &str) {
        let Some(cd) = self.module.classes.get(cname) else {
            return;
        };
        if !cd
            .extends_type_args
            .iter()
            .any(|a| a.contains("#(") && a.contains("::"))
        {
            return;
        }
        let texts: Vec<Option<String>> = cd
            .extends_type_args
            .iter()
            .map(|a| {
                let (name, value) = match Self::named_spec_arg(a) {
                    Some((n, v)) => (Some(n), v),
                    None => (None, a.as_str()),
                };
                let folded = self.fold_scoped_type_text(value, &cd.param_order)?;
                Some(match name {
                    Some(n) => format!(".{}({})", n, folded),
                    None => folded,
                })
            })
            .collect();
        if texts.iter().all(Option::is_none) {
            return;
        }
        if let Some(cd) = self
            .module
            .classes
            .get_mut(cname)
            .map(std::sync::Arc::make_mut)
        {
            for (a, t) in std::sync::Arc::make_mut(&mut cd.extends_type_args).iter_mut().zip(texts) {
                if let Some(t) = t {
                    *a = t;
                }
            }
        }
    }

    /// `C#(args)::m` with `args` resolved in the design's scope; None for
    /// any other text or one naming a parameter in `own`.
    pub(super) fn fold_scoped_type_text(&self, text: &str, own: &[String]) -> Option<String> {
        let t = text.trim();
        let close = t.rfind(')')?;
        let member = t[close + 1..].trim_start().strip_prefix("::")?.trim();
        if member.is_empty()
            || !member
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
        let scope = &t[..=close];
        if own
            .iter()
            .any(|p| Self::replace_ident_token(scope, p, "\u{1}") != scope)
        {
            return None;
        }
        let (b, sig) = self.extract_spec_from_string(scope)?;
        let r_sig = Self::split_spec_args(&sig)
            .iter()
            .map(|f| self.resolve_spec_arg(f, &None))
            .collect::<Vec<_>>()
            .join(",");
        let r_sig = self.canonicalize_spec_sig(&b, &r_sig);
        Some(format!("{}#({})::{}", b, r_sig, member))
    }

    /// §8.25 / A.4.1.1: `class d extends base #(.W(X));` names the parameters it
    /// sets. Every walk over `extends_type_args` / `extends_args` reads them
    /// by POSITION in the base's `param_order`, so place each named value at
    /// its parameter's slot once, here: a named list used to bind `.W(X)` to
    /// the base's first parameter. A slot the list does not name keeps the
    /// base's default (§6.20.2), folded against the slots before it; a
    /// trailing one is left off. Both lists come out aligned.
    pub(super) fn place_named_extends_args(&mut self, cname: &str) {
        let Some(cd) = self.module.classes.get(cname) else {
            return;
        };
        if !cd
            .extends_type_args
            .iter()
            .any(|a| Self::named_spec_arg(a).is_some())
        {
            return;
        }
        let Some(pcd) = cd
            .extends
            .as_deref()
            .and_then(|p| self.module.classes.get(p))
        else {
            return;
        };
        // A.4.1.1: a list is all-named or all-ordered.
        if !cd
            .extends_type_args
            .iter()
            .all(|a| Self::named_spec_arg(a).is_some())
        {
            return;
        }
        let order = &pcd.param_order;
        let mut texts: Vec<Option<String>> = vec![None; order.len()];
        for a in cd.extends_type_args.iter() {
            if let Some((n, v)) = Self::named_spec_arg(a) {
                if let Some(i) = order.iter().position(|p| p == n) {
                    texts[i] = Some(v.to_string());
                }
            }
        }
        let mut exprs: Vec<Option<Expression>> = vec![None; order.len()];
        for e in cd.extends_args.iter() {
            if let ExprKind::NamedArg(__z) = &e.kind
            {
                if let Some(x) = __z.expr.as_ref() {
                    if let Some(i) = order.iter().position(|p| *p == __z.name.name) {
                        exprs[i] = Some((**x).clone());
                    }
                }
            }
        }
        let used = texts.iter().rposition(|t| t.is_some()).map_or(0, |i| i + 1);
        let ident = |name: &str| {
            Expression::new(
                ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                    root: None,
                    module_scoped: false,
                    path: vec![crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier {
                            name: name.to_string(),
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
            )
        };
        let mut new_texts: Vec<String> = Vec::with_capacity(used);
        let mut new_exprs: Vec<Expression> = Vec::with_capacity(used);
        for i in 0..used {
            let (t, e) = match (texts[i].take(), exprs[i].take()) {
                (Some(t), e) => {
                    let e = e.unwrap_or_else(|| ident(&t));
                    (t, e)
                }
                (None, _) => {
                    let t = self
                        .param_default_fragment(pcd, i, &new_texts)
                        .unwrap_or_else(|| order[i].clone());
                    let (neg, body) = match t.strip_prefix('-') {
                        Some(b) => (true, b),
                        None => (false, t.as_str()),
                    };
                    let e = match Self::parse_spec_number(body) {
                        Some(n) => {
                            let lit =
                                Expression::new(ExprKind::Number(Box::new(n)), crate::ast::Span::dummy());
                            if neg {
                                Expression::new(
                                    ExprKind::Unary {
                                        op: UnaryOp::Minus,
                                        operand: Box::new(lit),
                                    },
                                    crate::ast::Span::dummy(),
                                )
                            } else {
                                lit
                            }
                        }
                        None => ident(&t),
                    };
                    (t, e)
                }
            };
            new_texts.push(t);
            new_exprs.push(e);
        }
        if let Some(cd) = self
            .module
            .classes
            .get_mut(cname)
            .map(std::sync::Arc::make_mut)
        {
            cd.extends_type_args = std::sync::Arc::new(new_texts);
            cd.extends_args = std::sync::Arc::new(new_exprs);
        }
    }

    /// Whether `name` is a `dep_base` class (its base depends on its
    /// parameters).
    pub(super) fn is_dep_class(&self, name: &str) -> bool {
        if self.dep_names.len() <= 8 {
            self.dep_names.iter().any(|d| d == name)
        } else {
            self.dep_base.contains_key(name)
        }
    }

    /// The class a specialized class entry was made from (`"wrap_c<d>"` ->
    /// `"wrap_c"`); any other name is its own origin.
    pub(super) fn class_origin<'a>(&'a self, name: &'a str) -> &'a str {
        // Every specialized entry's name ends in `>`; anything else is its
        // own origin without a lookup (hot: hierarchy walks call this).
        if self.spec_clone_origin.is_empty() || !name.ends_with('>') {
            return name;
        }
        self.class_origin_slow(name)
    }

    #[cold]
    #[inline(never)]
    pub(super) fn class_origin_slow<'a>(&'a self, name: &'a str) -> &'a str {
        self.spec_clone_origin
            .get(name)
            .map(|s| s.as_str())
            .unwrap_or(name)
    }

    /// A type fragment naming a class (`derived_c`, `pbase#(8)`, or a typedef
    /// of either) as `(class, specialization args)`.
    #[inline(never)]
    /// A type argument naming a typedef of a class specialization
    /// (`my_s` for `typedef sbase #(my_cfg) my_s;`), spelled out as that
    /// specialization (`sbase#(my_cfg)`); any other argument as written.
    pub(super) fn spell_typedef_spec(&self, arg: &str) -> String {
        let a = arg.trim();
        if a.contains('#') || self.module.classes.contains_key(a) {
            return a.to_string();
        }
        match self.resolve_typedef_spec(a) {
            Some((b, sig)) if !sig.trim().is_empty() && self.module.classes.contains_key(&b) => {
                format!("{}#({})", b, sig)
            }
            _ => a.to_string(),
        }
    }

    pub(super) fn type_base_frag_class(&self, frag: &str) -> Option<(String, Vec<String>)> {
        let frag = frag.trim();
        let (b, args) = Self::strip_class_specialization(frag);
        let args: Vec<String> = args
            .map(|a| Self::split_spec_args(&a))
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        if self.module.classes.contains_key(&b) {
            return Some((b, args));
        }
        if !args.is_empty() {
            return None;
        }
        if let Some((rb, rsig)) = self.resolve_typedef_spec(&b) {
            if self.module.classes.contains_key(&rb) {
                let a = Self::split_spec_args(&rsig)
                    .into_iter()
                    .map(|a| a.trim().to_string())
                    .collect();
                return Some((rb, a));
            }
        }
        self.resolve_typeref_class_name_str(&b)
            .filter(|r| self.module.classes.contains_key(r))
            .map(|r| (r, Vec::new()))
    }

    /// The base link `(base class, base args)` of `dep_base` class `cname`
    /// under the specialization fragments `args` (positional; a missing
    /// position takes its declared default, §6.20.2). The base class is an
    /// ORIGIN name; `spec_class_name` maps it to its specialized entry.
    #[inline(never)]
    pub(super) fn spec_base_link(
        &self,
        cname: &str,
        args: &[String],
    ) -> Option<(String, Vec<String>)> {
        let (ext, ext_args) = self.dep_base.get(cname)?;
        let cd = self.module.classes.get(cname)?;
        let order = &cd.param_order;
        let mut bound: Vec<String> = Vec::with_capacity(order.len());
        for i in 0..order.len() {
            let v = match args.get(i).map(|a| a.trim()).filter(|a| !a.is_empty()) {
                Some(a) => a.to_string(),
                None => match self.param_default_fragment(cd, i, &bound) {
                    Some(v) => v,
                    None => break,
                },
            };
            bound.push(v);
        }
        let subst = |s: &str| {
            let mut out = s.trim().to_string();
            for (j, p) in order.iter().enumerate() {
                if let Some(v) = bound.get(j) {
                    out = Self::replace_ident_token(&out, p, v.trim());
                }
            }
            out
        };
        let (b, bargs) = if cd.type_param_names.iter().any(|t| t == ext) {
            let j = order.iter().position(|p| p == ext)?;
            let supplied = args.get(j).is_some_and(|a| !a.trim().is_empty());
            // The declared default keeps its own specialization
            // (`type BASE = uvm_sequence #(uvm_reg_item)`); the textual
            // default fragment drops it.
            let dflt = (!supplied)
                .then(|| self.type_param_default_spec_frag(cd, ext))
                .flatten()
                .map(|d| subst(&d));
            match dflt {
                Some(d) => self.type_base_frag_class(&d)?,
                None => self.type_base_frag_class(bound.get(j)?)?,
            }
        } else {
            let (b, _) = self.type_base_frag_class(ext)?;
            (b, ext_args.iter().map(|a| subst(a)).collect())
        };
        let bargs = if self.class_is_parameterized(&b) && !bargs.is_empty() {
            let canon = self.canonicalize_spec_sig(&b, &bargs.join(","));
            Self::split_spec_args(&canon)
                .into_iter()
                .map(|a| a.trim().to_string())
                .collect()
        } else {
            bargs
        };
        Some((b, bargs))
    }

    /// The type parameter a `dep_base` class extends (`BASE` in `class
    /// wrap_c #(type BASE) extends BASE`); None for one extending a class.
    pub(super) fn dep_type_param(&self, cname: &str) -> Option<String> {
        let (e, _) = self.dep_base.get(cname)?;
        let cd = self.module.classes.get(cname)?;
        cd.type_param_names
            .iter()
            .any(|t| t == e)
            .then(|| e.clone())
    }

    /// The binding of type parameter `p` of `child`, a class on the chain of
    /// an object of leaf entry `leaf` (declared class `origin`) under
    /// construction: from the active specialization for the leaf itself,
    /// else derived up the chain. Only a `BASE#[i]` projection asks.
    #[cold]
    #[inline(never)]
    pub(super) fn child_type_binding(
        &self,
        origin: &str,
        leaf: &crate::compiler::elaborate::ElaboratedClass,
        child: &crate::compiler::elaborate::ElaboratedClass,
        p: &str,
        type_args: Option<&[Expression]>,
    ) -> Option<String> {
        let explicit = type_args.is_some_and(|ta| !ta.is_empty());
        let leaf_sig: Option<String> = if explicit {
            let frags: Vec<String> = type_args
                .unwrap_or_default()
                .iter()
                .filter_map(|e| self.expr_to_spec_fragment(e))
                .collect();
            Some(self.canonicalize_spec_sig(origin, &frags.join(",")))
        } else {
            self.current_spec
                .as_ref()
                .filter(|(b, _)| b == origin)
                .map(|(_, s)| s.clone())
                .or_else(|| {
                    self.class_is_parameterized(origin)
                        .then(|| self.canonicalize_spec_sig(origin, ""))
                })
        };
        let child_sig = if child.name == leaf.name {
            leaf_sig?
        } else {
            match leaf_sig {
                Some(ls) => self.ancestor_spec(origin, &ls, &child.name)?,
                None => self.static_receiver_spec(&leaf.name, &child.name)?.1,
            }
        };
        let j = child.param_order.iter().position(|x| x == p)?;
        Self::spec_arg_at(&child_sig, j)
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .or_else(|| {
                child
                    .type_param_defaults
                    .iter()
                    .find(|(n, _)| n == p)
                    .map(|(_, d)| d.clone())
            })
    }

    /// The `extends` arguments of a class whose base is type parameter `tp`
    /// bound to a specialization of `base`: argument `i` is `tp#[i]`, the
    /// i-th argument of whatever `tp` is bound to (`spec_projection`).
    pub(super) fn base_projection_args(&self, tp: &str, base: &str) -> Vec<String> {
        let n = self
            .module
            .classes
            .get(base)
            .map(|b| b.param_order.len())
            .unwrap_or(0);
        (0..n).map(|i| format!("{}#[{}]", tp, i)).collect()
    }

    /// `P#[i]` in an `extends` argument list: the i-th `#(...)` argument of
    /// the specialization bound to type parameter `P`.
    pub(super) fn spec_projection(frag: &str) -> Option<(&str, usize)> {
        let f = frag.trim();
        if !f.ends_with(']') {
            return None;
        }
        let (p, rest) = f.split_once("#[")?;
        Some((p, rest.strip_suffix(']')?.parse().ok()?))
    }

    /// Argument `i` of specialization `binding` (`pbase#(8)`, 0 -> `8`).
    /// None when the binding does not spell it (its default applies).
    pub(super) fn project_spec_arg(binding: &str, i: usize) -> Option<String> {
        let (_, args) = Self::strip_class_specialization(binding.trim());
        Self::split_spec_args(&args?)
            .get(i)
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
    }

    /// One `extends` argument of a child class carried up a level:
    /// a projection `P#[i]` reads the child's binding of `P` through
    /// `lookup`; a bare name is looked up as a parameter of the child.
    /// None when it is neither (the caller keeps it as written) or the
    /// projected argument is not spelled.
    pub(super) fn carry_extends_arg(
        arg: &str,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Option<String> {
        match Self::spec_projection(arg) {
            Some((p, i)) => lookup(p).and_then(|b| Self::project_spec_arg(&b, i)),
            None => lookup(arg.trim()),
        }
    }

    /// A specialization written as an `extends` argument (`base#(REQ)` in
    /// `class sqr #(type REQ) extends wrap #(.BASE(base #(REQ)))`) with the
    /// child's parameter names inside its `#(...)` replaced by their carried
    /// bindings, in one pass so a binding is never re-substituted (§8.25).
    /// A name written after `.` or `::` is a formal of a named argument
    /// (`base #(.REQ(REQ))`, §23.3.2.2 / §8.25) or a scoped member, not a
    /// reference to the child's parameter, and is kept. Anything else is
    /// returned as written.
    pub(super) fn carry_spec_arg_names(
        arg: &str,
        carried: &std::collections::HashMap<String, String>,
    ) -> String {
        let Some(open) = arg.find("#(") else {
            return arg.to_string();
        };
        let (head, args) = arg.split_at(open);
        let mut out = String::with_capacity(arg.len());
        out.push_str(head);
        let mut ident = String::new();
        // The last non-blank character before the identifier being read.
        let mut before = ' ';
        let flush = |out: &mut String, ident: &mut String, before: char| {
            if !ident.is_empty() {
                let keep = matches!(before, '.' | ':');
                out.push_str(
                    carried
                        .get(ident.as_str())
                        .filter(|_| !keep)
                        .map_or(ident.as_str(), |b| b),
                );
                ident.clear();
            }
        };
        for ch in args.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
                ident.push(ch);
                continue;
            }
            if !ident.is_empty() {
                flush(&mut out, &mut ident, before);
                before = 'a';
            }
            if !ch.is_whitespace() {
                before = ch;
            }
            out.push(ch);
        }
        flush(&mut out, &mut ident, before);
        out
    }

    /// The declared default of type parameter `tp` of `cd` as a fragment
    /// WITH its `#(...)` arguments (`uvm_sequence#(uvm_reg_item)`), when it
    /// is a specialized class type.
    pub(super) fn type_param_default_spec_frag(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        tp: &str,
    ) -> Option<String> {
        let (_, dt) = cd.type_param_default_types.iter().find(|(n, _)| n == tp)?;
        let DataType::TypeReference {
            name, type_args, ..
        } = dt
        else {
            return None;
        };
        if type_args.is_empty() {
            return None;
        }
        let frags: Vec<String> = type_args
            .iter()
            .map(|a| self.expr_to_spec_fragment(a))
            .collect::<Option<Vec<_>>>()?;
        Some(format!("{}#({})", name.name.name, frags.join(",")))
    }

    /// The class entry `new` builds for `dep_base` class `cname`: the one of
    /// the specialization given by `#(...)`, else of the active one when it
    /// is this class's (`typedef wrap_c #(derived_c) wd_t; wd_t w = new;`),
    /// else of the default. None when that is `cname` itself.
    #[cold]
    #[inline(never)]
    pub(super) fn spec_entry_for_new(
        &mut self,
        cname: &str,
        type_args: Option<&[Expression]>,
        computed_spec: Option<&(String, String)>,
    ) -> Option<std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>> {
        let explicit = type_args.is_some_and(|ta| !ta.is_empty());
        let active = self
            .current_spec
            .as_ref()
            .filter(|(b, _)| !explicit && *b == cname);
        let args: Vec<String> = active
            .or(computed_spec)
            .map(|(_, sig)| {
                Self::split_spec_args(sig)
                    .into_iter()
                    .map(|a| a.trim().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let key = self.ensure_spec_class(cname, &args);
        (key != cname)
            .then(|| self.module.classes.get(&key).cloned())
            .flatten()
    }

    /// §8.25/§25.9: the leaf-class properties whose declared type is a bare
    /// TYPE PARAMETER of `base` that specialization `sig` binds to
    /// `virtual <iface>` — as `(prop, (iface, modport))` pairs ready for
    /// `virtual_iface_properties`. The binding is per-specialization, so
    /// this cannot be decided at elaboration; `normalize_spec_ws` strips
    /// the space from `virtual I`, so match the normalized spelling and
    /// recover the interface name from the `virtual` prefix.
    pub(super) fn param_vif_props(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        sig: &str,
    ) -> Vec<(String, (String, Option<String>))> {
        let frags: Vec<String> = Self::split_spec_args(sig)
            .into_iter()
            .map(|s| s.trim().to_string())
            .collect();
        let mut out = Vec::new();
        for (prop, dt) in cd.property_types.iter() {
            if cd.virtual_iface_properties.contains_key(prop) {
                continue;
            }
            let DataType::TypeReference { name, .. } = dt else {
                continue;
            };
            let tn = name.name.name.as_str();
            let Some(idx) = cd.param_order.iter().position(|p| p == tn) else {
                continue;
            };
            let Some(frag) = frags.get(idx) else {
                continue;
            };
            // A class whose name merely starts with "virtual" (`virtual_cfg`)
            // is not one; only a real interface counts.
            if let Some(vif) = self.vif_of_spec_frag(frag) {
                out.push((prop.clone(), vif));
            }
        }
        // An inherited property typed by a base's parameter that this
        // specialization's own parameter is forwarded to (`class d #(type W)
        // extends base #(W)`).
        let binds: HashMap<String, String> = cd
            .type_param_names
            .iter()
            .filter_map(|tp| {
                let i = cd.param_order.iter().position(|p| p == tp)?;
                let f = frags.get(i).filter(|f| !f.is_empty())?;
                Some((tp.clone(), f.clone()))
            })
            .collect();
        if !binds.is_empty() {
            let own: HashSet<String> = out.iter().map(|(p, _)| p.clone()).collect();
            out.extend(
                self.ancestor_param_vif_props(cd, binds)
                    .into_iter()
                    .filter(|(p, _)| !own.contains(p)),
            );
        }
        out
    }

    /// `(iface, modport)` of a specialization fragment spelling a virtual
    /// interface type (`virtual bus_if`, `virtual I#(8).mp`), else `None`.
    fn vif_of_spec_frag(&self, frag: &str) -> Option<(String, Option<String>)> {
        let rest = frag.strip_prefix("virtual")?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let rest = rest.trim();
        let end = rest
            .find(|c: char| c == '#' || c == '.' || c.is_whitespace())
            .unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        if name.is_empty() {
            return None;
        }
        let tail = match tail.rfind(')') {
            Some(close) if tail.starts_with('#') => &tail[close + 1..],
            _ => tail,
        };
        let modport = tail
            .trim()
            .strip_prefix('.')
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());
        Some((name.to_string(), modport))
    }

    /// §8.25/§25.9: the INHERITED properties of `cname` declared by an
    /// ancestor as a bare type parameter (`V vif;` in `class base #(type V =
    /// virtual bus_if)`) that `cname`'s `extends` chain binds to a virtual
    /// interface — by an explicit `extends base #(virtual bus_if)` or the
    /// parameter's default. Unlike [`Self::param_vif_props`] the binding is
    /// fixed by the class declarations, so it holds for every object of
    /// `cname`; a binding through `cname`'s own parameters depends on the
    /// specialization and is left out (see [`Self::param_vif_props`]).
    /// Static properties keep their declaring class's cell and are left out
    /// too.
    fn inherited_param_vif_props(&self, cname: &str) -> Vec<(String, (String, Option<String>))> {
        match self.module.classes.get(cname) {
            Some(cd) => self.ancestor_param_vif_props(cd, HashMap::default()),
            None => Vec::new(),
        }
    }

    /// The walk of [`Self::inherited_param_vif_props`] up from `leaf`, whose
    /// own type parameters are bound as `leaf_binds` (textual fragments).
    fn ancestor_param_vif_props(
        &self,
        leaf: &crate::compiler::elaborate::ElaboratedClass,
        leaf_binds: HashMap<String, String>,
    ) -> Vec<(String, (String, Option<String>))> {
        let mut out = Vec::new();
        let mut child = leaf;
        let mut seen: HashSet<&str> = child
            .properties
            .keys()
            .chain(child.virtual_iface_properties.keys())
            .map(String::as_str)
            .collect();
        let mut visited: Vec<&str> = vec![child.name.as_str()];
        // The textual binding of each of `child`'s type parameters.
        let mut child_binds = leaf_binds;
        while let Some(pn) = child.extends.as_deref() {
            if visited.contains(&pn) {
                break;
            }
            visited.push(pn);
            let Some(parent) = self.module.classes.get(pn) else {
                break;
            };
            let mut binds: HashMap<String, String> = HashMap::default();
            for tp in parent.type_param_names.iter() {
                let frag = parent
                    .param_order
                    .iter()
                    .position(|p| p == tp)
                    .and_then(|i| child.extends_type_args.get(i))
                    .map(|f| f.trim())
                    .filter(|f| !f.is_empty() && *f != "<unknown>");
                let bound = match frag {
                    Some(f) => child_binds.get(f).cloned().or_else(|| {
                        (!child.type_param_names.iter().any(|t| t == f)).then(|| f.to_string())
                    }),
                    None => parent
                        .type_param_default_types
                        .iter()
                        .find(|(n, _)| n == tp)
                        .and_then(|(_, dt)| crate::elaborate::data_type_to_spec_fragment(dt)),
                };
                if let Some(b) = bound {
                    binds.insert(tp.clone(), b);
                }
            }
            for (prop, dt) in parent.property_types.iter() {
                if seen.contains(prop.as_str())
                    || parent.virtual_iface_properties.contains_key(prop)
                    || parent.static_properties.contains(prop)
                {
                    continue;
                }
                let DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    ..
                } = dt
                else {
                    continue;
                };
                if !dimensions.is_empty() || !type_args.is_empty() {
                    continue;
                }
                if let Some(vif) = binds
                    .get(name.name.name.as_str())
                    .and_then(|b| self.vif_of_spec_frag(b))
                {
                    out.push((prop.clone(), vif));
                }
            }
            seen.extend(parent.properties.keys().map(String::as_str));
            child_binds = binds;
            child = parent.as_ref();
        }
        out
    }

    /// Materialize (once per specialization) a class entry for `(base, sig)`
    /// when `sig` binds a type-parameter-typed property of `base` to a
    /// virtual interface: a copy of `base` with those properties registered
    /// in `virtual_iface_properties` (see [`Self::param_vif_props`]), so
    /// every binding, read, call and `== null` test through the property
    /// works exactly like the spelled-out `virtual <iface> vif;`.
    pub(super) fn ensure_param_vif_class(
        &mut self,
        base: &str,
        sig: &str,
    ) -> Option<std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>> {
        if !self.class_is_parameterized(base) {
            return None;
        }
        let name = format!("{}<{}>", base, sig);
        if let Some(hit) = self.module.classes.get(&name) {
            return self
                .spec_clone_origin
                .contains_key(&name)
                .then(|| hit.clone());
        }
        let orig = self.module.classes.get(base)?.clone();
        let adds = self.param_vif_props(&orig, sig);
        if adds.is_empty() {
            return None;
        }
        let mut c = (*orig).clone();
        c.name = name.clone();
        std::sync::Arc::make_mut(&mut c.virtual_iface_properties).extend(adds);
        self.module
            .classes
            .insert(name.clone(), std::sync::Arc::new(c));
        self.spec_clone_origin
            .insert(name.clone(), base.to_string());
        self.class_member_names_cell = std::cell::OnceCell::new();
        self.compiled_method_admission = None;
        self.class_handle_member_types_cache = None;
        self.class_scoped_enum_cache = None;
        self.persisted_method_context_hash = None;
        self.module.classes.get(&name).cloned()
    }

    /// The class entry of specialization `(base, sig)` if one was made, else
    /// `base` itself.
    pub(super) fn spec_entry(&self, base: &str, sig: &str) -> String {
        self.spec_entry_cow(base, sig).into_owned()
    }

    /// `spec_entry` without a copy when `base` is its own entry (hot: the
    /// type-parameter and static-key resolvers call it per lookup).
    pub(super) fn spec_entry_cow<'a>(&self, base: &'a str, sig: &str) -> std::borrow::Cow<'a, str> {
        if self.spec_clone_origin.is_empty() || !self.is_dep_class(base) {
            return std::borrow::Cow::Borrowed(base);
        }
        std::borrow::Cow::Owned(self.spec_entry_slow(base, sig))
    }

    #[cold]
    #[inline(never)]
    pub(super) fn spec_entry_slow(&self, base: &str, sig: &str) -> String {
        let key = format!("{}\0{}", base, sig);
        if let Some(hit) = self.spec_entry_cache.borrow().get(&key) {
            return hit.clone();
        }
        let args: Vec<String> = Self::split_spec_args(sig)
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        let n = self.spec_class_name(base, &args);
        // An entry not made yet may be made later: only a settled answer
        // (the class itself, or an existing entry) is remembered.
        if n == base || self.module.classes.contains_key(&n) {
            self.spec_entry_cache.borrow_mut().insert(key, n.clone());
            n
        } else {
            base.to_string()
        }
    }

    /// §8.25: the class entry for specialization `args` of `cname`. A class
    /// whose base does not depend on its parameters, and a specialization
    /// whose base is the default one's class, is the class itself; any other
    /// is `"<cname><<base entry>>"`, made by `ensure_spec_class`. The base's
    /// own arguments are not part of the entry: they reach the base through
    /// the specialization (`BASE#[i]`, see `spec_projection`).
    pub(super) fn spec_class_name(&self, cname: &str, args: &[String]) -> String {
        self.spec_class_name_depth(cname, args, 0)
    }

    #[inline(never)]
    pub(super) fn spec_class_name_depth(
        &self,
        cname: &str,
        args: &[String],
        depth: usize,
    ) -> String {
        if depth > 32 || !self.dep_base.contains_key(cname) {
            return cname.to_string();
        }
        let Some(link) = self.spec_base_link(cname, args) else {
            return cname.to_string();
        };
        let bkey = self.spec_class_name_depth(&link.0, &link.1, depth + 1);
        if self.dep_default.get(cname) == Some(&bkey) {
            return cname.to_string();
        }
        format!("{}<{}>", cname, bkey)
    }

    /// Make (once) the class entry `spec_class_name(cname, args)` names: a
    /// copy of `cname` whose `extends` is this specialization's base, so
    /// every walk up the hierarchy from an instance of it — construction,
    /// inherited properties and their initializers, method lookup, `super.`,
    /// `$cast` — sees the bound base class.
    pub(super) fn ensure_spec_class(&mut self, cname: &str, args: &[String]) -> String {
        self.ensure_spec_class_depth(cname, args, 0)
    }

    #[inline(never)]
    pub(super) fn ensure_spec_class_depth(
        &mut self,
        cname: &str,
        args: &[String],
        depth: usize,
    ) -> String {
        let name = self.spec_class_name(cname, args);
        if name == cname || self.module.classes.contains_key(&name) || depth > 32 {
            return name;
        }
        let Some((b, bargs)) = self.spec_base_link(cname, args) else {
            return cname.to_string();
        };
        let bkey = self.ensure_spec_class_depth(&b, &bargs, depth + 1);
        let Some(orig) = self.module.classes.get(cname) else {
            return cname.to_string();
        };
        let mut c = (**orig).clone();
        c.name = name.clone();
        c.extends = Some(bkey);
        if let Some(tp) = self.dep_type_param(cname) {
            // A type parameter takes no `#(...)`: any `extends BASE(args)`
            // arguments are the base constructor's (§8.7) and stay.
            c.extends_type_args = std::sync::Arc::new(self.base_projection_args(&tp, &b));
        }
        self.module
            .classes
            .insert(name.clone(), std::sync::Arc::new(c));
        // A newly materialized inheritance chain changes compile-time facts
        // and the design context used by subsequent persistent cache probes.
        self.compiled_method_admission = None;
        self.class_handle_member_types_cache = None;
        self.class_scoped_enum_cache = None;
        self.persisted_method_context_hash = None;
        self.spec_clone_origin
            .insert(name.clone(), cname.to_string());
        name
    }

    /// §8.25 / §8.15: one step up from a specialization LEVEL.
    ///
    /// A level is the `(origin, sig)` pair the entry name does not fully
    /// encode: value arguments live only in the sig, and the origin doubles
    /// as its own default level (`Cn#(Leaf,2)` has entry `Cn`). Walking
    /// `extends` alone therefore confuses "reached the top, unrelated" with
    /// "cannot tell", which is what makes a sibling cast succeed and a legal
    /// upcast fail.
    #[cold]
    #[inline(never)]
    pub(super) fn spec_level_hop(&self, base: &str, sig: &str) -> SpecHop {
        let args: Vec<String> = if sig.trim().is_empty() {
            Vec::new()
        } else {
            Self::split_spec_args(sig)
                .into_iter()
                .map(|a| a.trim().to_string())
                .collect()
        };
        if self.is_dep_class(base) {
            let Some((b, bargs)) = self.spec_base_link(base, &args) else {
                return SpecHop::Unknown;
            };
            let bsig = self.canonicalize_spec_sig(&b, &bargs.join(","));
            if b == base && bsig == sig {
                return SpecHop::Unknown;
            }
            return SpecHop::Level(b, bsig);
        }
        let Some(cd) = self.module.classes.get(base) else {
            return SpecHop::Unknown;
        };
        // A class that declares no base ends the chain: nothing above it can
        // match, so the answer is a definite no rather than an unknown.
        let Some(e) = cd.extends.clone() else {
            return SpecHop::Root;
        };
        let e = self.typedef_unroll(&e);
        let (b, s) = Self::strip_class_specialization(&e);
        if !self.module.classes.contains_key(&b) {
            return SpecHop::Unknown;
        }
        // A subclass of a specialization keeps its arguments in
        // `extends_type_args` (`class Fixed3 extends Cn #(Leaf, 3)`); the
        // entry name of such a base is the origin, so the sig lives there.
        let mut text = if self.is_dep_class(&b) {
            cd.extends_type_args.join(",")
        } else {
            s.clone().unwrap_or_default()
        };
        // The primary source carried no arguments. `extends` may store only the
        // base ENTRY name, leaving the real arguments in `extends_type_args`
        // even when the base is not itself registered as parameter-dependent;
        // an empty text there silently adopts the generic's DEFAULT arguments
        // and reports the wrong level, which rejects a legal upcast
        // (`leaf_c extends wrap_c #(derived_c)` read as `wrap_c #(base_c)`) and
        // accepts an unrelated sibling in its place.
        if text.trim().is_empty() {
            if !cd.extends_type_args.is_empty() {
                text = cd.extends_type_args.join(",");
            } else if let Some(t) = s.as_deref() {
                text = t.to_string();
            }
        }
        let bsig = self.canonicalize_spec_sig(&b, &text);
        if b == base && bsig == sig {
            return SpecHop::Unknown;
        }
        SpecHop::Level(b, bsig)
    }

    /// §8.15 / §8.25: the signature of the LEVEL whose class entry is `entry`,
    /// found by walking the instance's own level chain from `(base, sig)`
    /// (each hop substituting the level's arguments into `extends`).
    ///
    /// A generic class whose base is its own type parameter has as many
    /// entries as specializations: the origin doubles as the default level's
    /// entry (`Cn` for `Cn#(Leaf,2)`) and every level above adds a
    /// `Cn<Cn>`-style entry. Those entries are BELOW the instance's own
    /// class, so the `extends`-chain walks (`ancestor_spec` and friends)
    /// cannot reach them; this walk can. None when `entry` names no level of
    /// the chain.
    pub(super) fn spec_sig_for_entry_in_chain(
        &self,
        base: &str,
        sig: &str,
        entry: &str,
    ) -> Option<String> {
        let mut b = self.class_origin(base).to_string();
        let mut s = self.canonicalize_spec_sig(&b, sig);
        for _ in 0..=32 {
            if self.spec_entry(&b, &s) == entry {
                return Some(s);
            }
            match self.spec_level_hop(&b, &s) {
                SpecHop::Level(nb, ns) => {
                    b = self.class_origin(&nb).to_string();
                    s = ns;
                }
                _ => return None,
            }
        }
        None
    }

    /// §8.25 / §8.15: is the level `(sub, sub_sig)` the level `(sup, sup_sig)`
    /// or a class derived from it?
    ///
    /// `class G #(type T = P) extends T` makes `G#(G#(P))` a DIRECT subclass
    /// of `G#(P)` (IEEE 1800-2023 §8.25, "class D4 #(type P = C#(real))
    /// extends P"), so an upcast between two levels of one generic class is a
    /// plain legal assignment. Entry names cannot answer that: the origin
    /// doubles as its own default level, so `Cn#(Leaf,2)` and `Cn#(Leaf,3)`
    /// share entry `Cn` and only the sig tells them apart. Walk the levels
    /// with each hop's arguments substituted into `extends`
    /// (`spec_level_hop`), comparing sigs at every level.
    ///
    /// `None` means a hop could not be spelled; the caller keeps whatever
    /// permissive behavior it had. `Some(false)` is a proof: the chain was
    /// walked to a class with no base without matching.
    #[cold]
    #[inline(never)]
    pub(super) fn spec_level_is_a(
        &self,
        sub: &str,
        sub_sig: &str,
        sup: &str,
        sup_sig: &str,
    ) -> Option<bool> {
        let sup_origin = self.class_origin(sup).to_string();
        let sup_sig = self.canonicalize_spec_sig(sup, sup_sig);
        let mut base = self.class_origin(sub).to_string();
        let mut sig = self.canonicalize_spec_sig(sub, sub_sig);
        for _ in 0..=32 {
            if base == sup_origin && (sup_sig.is_empty() || sig == sup_sig) {
                return Some(true);
            }
            match self.spec_level_hop(&base, &sig) {
                SpecHop::Level(b, s) => {
                    base = self.class_origin(&b).to_string();
                    sig = s;
                }
                SpecHop::Root => return Some(false),
                SpecHop::Unknown => return None,
            }
        }
        None
    }


    /// §8.25 / §8.3: link every class whose base class depends on its
    /// parameters. `class wrap_c #(type BASE = base_c) extends BASE;` stored
    /// `extends = "BASE"`, which names no class, so every walk up the
    /// hierarchy stopped at `wrap_c` — no base constructor, no inherited
    /// properties or methods, an empty `super.`, a failing upcast. The class
    /// entry takes its DEFAULT specialization's base; a specialization that
    /// binds a base of another class gets its own entry (`ensure_spec_class`),
    /// which `new` constructs and an `extends` clause naming it links to.
    #[inline(never)]
    pub(super) fn link_type_param_bases(&mut self) {
        let mut names: Vec<String> = self.module.classes.keys().cloned().collect();
        names.sort();
        // §6.20.3: a type parameter's default that is itself a specialization
        // (`type BASE = uvm_sequence #(uvm_reg_item)`, `type B = box#(T)`)
        // keeps its arguments. The textual default kept only the class name,
        // so the unspecialized class bound the base's DEFAULT specialization.
        for c in &names {
            let Some(cd) = self.module.classes.get(c) else {
                continue;
            };
            let mut fixed: Vec<(usize, String)> = Vec::new();
            for (i, (tp, frag)) in cd.type_param_defaults.iter().enumerate() {
                if frag.contains('#') {
                    continue;
                }
                let Some(full) = self.type_param_default_spec_frag(cd, tp) else {
                    continue;
                };
                // Arguments naming this class's own parameters stay as
                // written: each specialization substitutes them.
                let (b, args) = Self::strip_class_specialization(&full);
                let args = args.unwrap_or_default();
                let names_param = Self::split_spec_args(&args)
                    .iter()
                    .any(|a| cd.param_order.iter().any(|p| p == a.trim()));
                let full = if names_param || !self.module.classes.contains_key(&b) {
                    full
                } else {
                    format!("{}#({})", b, self.canonicalize_spec_sig(&b, &args))
                };
                fixed.push((i, full));
            }
            if fixed.is_empty() {
                continue;
            }
            if let Some(cd) = self.module.classes.get_mut(c).map(std::sync::Arc::make_mut) {
                for (i, full) in fixed {
                    std::sync::Arc::make_mut(&mut cd.type_param_defaults)[i].1 = full;
                }
            }
        }
        // Place named inheritance arguments before substitution so a type
        // parameter reference cannot rewrite the corresponding argument label.
        for c in &names {
            self.fold_constant_extends_args(c);
            self.place_named_extends_args(c);
            self.place_nested_named_spec_args(c);
            self.fold_scoped_type_extends_args(c);
        }
        for c in &names {
            let Some(cd) = self.module.classes.get(c) else {
                continue;
            };
            if let Some(e) = &cd.extends {
                if cd.type_param_names.iter().any(|t| t == e) {
                    self.dep_base
                        .insert(c.clone(), (e.clone(), (*cd.extends_type_args).clone()));
                }
            }
        }
        if self.dep_base.is_empty() {
            return;
        }
        // A class extending such a class with arguments naming its own
        // parameters (`class wrap2_c #(type B) extends wrap_c #(B)`).
        loop {
            let mut added = false;
            for c in &names {
                if self.dep_base.contains_key(c) {
                    continue;
                }
                let Some(cd) = self.module.classes.get(c) else {
                    continue;
                };
                let Some(e) = cd.extends.clone() else {
                    continue;
                };
                let Some((b, _)) = self.type_base_frag_class(&e) else {
                    continue;
                };
                if !self.dep_base.contains_key(&b) {
                    continue;
                }
                let names_param = cd.extends_type_args.iter().any(|a| {
                    cd.param_order
                        .iter()
                        .any(|p| Self::replace_ident_token(a, p, "\u{1}") != *a)
                });
                if names_param {
                    let ea = (*cd.extends_type_args).clone();
                    self.dep_base.insert(c.clone(), (e, ea));
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        self.dep_names = self.dep_base.keys().cloned().collect();
        // Default links, bases first.
        let dep: Vec<String> = names
            .iter()
            .filter(|c| self.dep_base.contains_key(*c))
            .cloned()
            .collect();
        for _ in 0..dep.len() + 1 {
            let mut progress = false;
            for c in &dep {
                if self.dep_default.contains_key(c) {
                    continue;
                }
                let Some(link) = self.spec_base_link(c, &[]) else {
                    continue;
                };
                if self.dep_base.contains_key(&link.0) && !self.dep_default.contains_key(&link.0) {
                    continue;
                }
                let bkey = self.ensure_spec_class(&link.0, &link.1);
                let proj = self
                    .dep_type_param(c)
                    .map(|tp| self.base_projection_args(&tp, &link.0));
                if let Some(cd) = self.module.classes.get_mut(c).map(std::sync::Arc::make_mut) {
                    cd.extends = Some(bkey.clone());
                    if let Some(proj) = proj {
                        cd.extends_type_args = std::sync::Arc::new(proj);
                    }
                }
                self.dep_default.insert(c.clone(), bkey);
                progress = true;
            }
            if !progress {
                break;
            }
        }
        // A class extending a specialization of one (`class leaf_c extends
        // wrap_c #(derived_c)`, or through a typedef of it) links to that
        // specialization's entry.
        for c in &names {
            if self.dep_base.contains_key(c) {
                continue;
            }
            let Some(cd) = self.module.classes.get(c) else {
                continue;
            };
            let Some(e) = cd.extends.clone() else {
                continue;
            };
            let direct = self.module.classes.contains_key(&e);
            let Some((b, targs)) = self.type_base_frag_class(&e) else {
                continue;
            };
            if !self.dep_base.contains_key(&b) {
                continue;
            }
            let args: Vec<String> = if direct {
                (*cd.extends_type_args).clone()
            } else {
                targs
            };
            // §6.18: a typedef names the type it is declared as. The base
            // entry reads its arguments back from the binding of the type
            // parameter (`BASE#[i]`), which a bare typedef name does not
            // spell — `wrap #(my_s)` with `typedef sbase #(my_cfg) my_s;`
            // gave `sbase` its defaults — so spell the specialization out.
            let args: Vec<String> = args.iter().map(|a| self.spell_typedef_spec(a)).collect();
            let args = if args.is_empty() {
                args
            } else {
                Self::split_spec_args(&self.canonicalize_spec_sig(&b, &args.join(",")))
                    .into_iter()
                    .map(|a| a.trim().to_string())
                    .collect()
            };
            let key = self.ensure_spec_class(&b, &args);
            if let Some(cd) = self.module.classes.get_mut(c).map(std::sync::Arc::make_mut) {
                if (!direct && cd.extends_type_args.is_empty()) || (direct && !args.is_empty()) {
                    cd.extends_type_args = std::sync::Arc::new(args);
                }
                cd.extends = Some(key);
            }
        }
        let mut found: Vec<String> = Vec::new();
        let typedefs = self.module.typedef_types.iter().chain(
            self.module
                .classes
                .values()
                .flat_map(|cd| cd.typedef_targets.iter()),
        );
        for (t, dt) in typedefs {
            // Only a typedef naming a `dep_base` class with arguments can
            // qualify; resolving every typedef of the design is not cheap.
            let DataType::TypeReference {
                name, type_args, ..
            } = dt
            else {
                continue;
            };
            if type_args.is_empty() || !self.dep_base.contains_key(&name.name.name) {
                continue;
            }
            if self
                .spec_from_typedef_dt(dt)
                .is_some_and(|(b, _)| self.dep_base.contains_key(&b))
            {
                found.push(t.clone());
            }
        }
        self.dep_typedefs.extend(found);
    }

    /// Break any cycle in the class `extends` graph. A self- or mutually-
    /// referential `extends` (which can arise from a parameterized class
    /// whose base resolves to the same name) would make every ancestor-
    /// chain walk loop forever. Walk each class's chain; the first edge
    /// that revisits an already-seen class is cleared to `None`.
    pub(super) fn sanitize_class_hierarchy(&mut self) {
        self.link_type_param_bases();
        let names: Vec<String> = self.module.classes.keys().cloned().collect();
        // Resolve each `extends` base that is a typedef ALIAS to its concrete
        // class key. `class d extends simple_lib` where `simple_lib` is
        // `typedef base#(bit) simple_lib` stores `extends = "simple_lib"`, which
        // is NOT a `module.classes` key — every hierarchy walk (method lookup,
        // inherited-field registration, property resolution) then stops one
        // hop early and loses the base's members/methods. Rewrite it to the
        // concrete key (`"base"`) so the walks see the real ancestor.
        for cname in &names {
            let resolved_extends;
            let mut resolved_args: Vec<String> = Vec::new();
            {
                let cd = self.module.classes.get(cname);
                resolved_extends = cd.and_then(|cd| cd.extends.clone()).and_then(|e| {
                    if self.module.classes.contains_key(&e) {
                        Some(e)
                    } else {
                        self.resolve_typeref_class_name_str(&e)
                            .filter(|r| self.module.classes.contains_key(r))
                    }
                });
                // When the `extends` alias is a TYPEDEF of a PARAMETERIZED
                // class (`class D extends simple_lib` where
                // `typedef uvm_sequence_library#(sequence_item) simple_lib;`),
                // `extends_type_args` was recorded as EMPTY (a bare alias name).
                // Every ancestor walk that rebinds the base's type params
                // (`static_receiver_spec`, `static_prop_key`) then cites only
                // the base class with its UNBOUND declared params, so a derived
                // instance's base method resolves `this_type` to the DEFAULT
                // specialization instead of the concrete one. Carry the alias's
                // specialization args here (positional, per the base's
                // param_order) so those walks rebind REQ/RSP to `simple_item`.
                if let Some(real) = &resolved_extends {
                    if let Some(cd) = self.module.classes.get(cname) {
                        let already = cd.extends_type_args.iter().any(|a| a != "<unknown>");
                        if !already
                            && self.module.classes.get(real).is_some_and(|p| {
                                !p.type_param_names.is_empty() || !p.param_order.is_empty()
                            })
                            && cd
                                .extends
                                .as_deref()
                                .is_some_and(|e| self.resolve_typedef_spec(e).is_some())
                            && let Some((rb, rsig)) =
                                self.resolve_typedef_spec(cd.extends.as_deref().unwrap_or(""))
                            && rb == *real
                        {
                            resolved_args = Self::split_spec_args(&rsig);
                        }
                    }
                }
            }
            if let Some(real) = resolved_extends {
                if let Some(cd) = self
                    .module
                    .classes
                    .get_mut(cname)
                    .map(std::sync::Arc::make_mut)
                {
                    cd.extends = Some(real);
                    if cd.extends_type_args.is_empty() && !resolved_args.is_empty() {
                        cd.extends_type_args = std::sync::Arc::new(resolved_args);
                    }
                }
            }
        }
        for cname in &names {
            self.fold_constant_extends_args(cname);
            self.place_named_extends_args(cname);
            self.place_nested_named_spec_args(cname);
            self.fold_scoped_type_extends_args(cname);
        }
        // §25.9: a property typed by a TYPEDEF of a virtual interface
        // (`typedef virtual bus_if vif_t; vif_t vif;`) is a virtual-interface
        // property exactly like the spelled-out `virtual bus_if vif;` — but
        // only the `virtual` qualifier marked one, so every binding, read and
        // `== null` test through it missed.
        let mut vif_added = false;
        for cname in &names {
            let mut adds: Vec<(String, (String, Option<String>))> = self
                .module
                .classes
                .get(cname)
                .map(|cd| {
                    cd.property_types
                        .iter()
                        .filter(|(p, _)| !cd.virtual_iface_properties.contains_key(p.as_str()))
                        .filter_map(|(p, dt)| {
                            let DataType::TypeReference { name, .. } = dt else {
                                return None;
                            };
                            // §8.23: through a class scope (`cfg_t::vif_t pv;`)
                            // the typedef is the scope's class's, not a
                            // same-named bare one.
                            let dt = if name.scopes.is_empty() {
                                dt
                            } else {
                                self.class_scope_typedef_target(name).unwrap_or(dt)
                            };
                            match Self::resolve_type_ref(dt, &self.module.typedef_types) {
                                DataType::Interface { name, modport, .. } => {
                                    Some((p.clone(), (name.name.clone(), modport.map(|m| m.name))))
                                }
                                _ => None,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            adds.extend(self.inherited_param_vif_props(cname));
            if adds.is_empty() {
                continue;
            }
            if let Some(cd) = self
                .module
                .classes
                .get_mut(cname)
                .map(std::sync::Arc::make_mut)
            {
                std::sync::Arc::make_mut(&mut cd.virtual_iface_properties).extend(adds);
                vif_added = true;
            }
        }
        if vif_added {
            self.class_member_names_cell = std::cell::OnceCell::new();
        }
        for start in names {
            let mut seen: HashSet<String> = HashSet::default();
            let mut cur = Some(start.clone());
            while let Some(cname) = cur {
                if !seen.insert(cname.clone()) {
                    break;
                }
                let next = match self.get_class_def(&cname) {
                    Some(cd) => cd.extends.clone(),
                    None => None,
                };
                match next {
                    Some(parent) if seen.contains(&parent) => {
                        // This edge closes a cycle — sever it.
                        if let Some(cd) = self
                            .module
                            .classes
                            .get_mut(&cname)
                            .map(std::sync::Arc::make_mut)
                        {
                            eprintln!(
                                "[xezim][warning] severed cyclic class inheritance: \
                                 '{}' extends '{}' (cycle)",
                                cname, parent
                            );
                            cd.extends = None;
                        }
                        break;
                    }
                    other => cur = other,
                }
            }
        }
        Self::alias_hidden_collections(&mut self.module);
    }

    /// Run side-effecting static initializers (those containing function
    /// calls) for every class in the hierarchy of the given specialization.
    /// This ensures that per-specialization static properties (e.g.
    /// `local static bit m__initialized = __deferred_init()`) execute once per
    /// specialization with the correct parameter bindings, rather than only
    /// once for the generic class with default params.
    pub(super) fn ensure_spec_statics(&mut self, base: &str, sig: &str) {
        // Queue-based: add to pending queue and process iteratively to
        // avoid deep recursion on the Rust stack when initialization chains
        // dozens of specializations during init.
        let mut key = (base.to_string(), sig.to_string());
        if self.initialized_spec_statics.contains(&key) {
            return;
        }
        // Most callers already supply a canonical signature; preserve their
        // initialized fast return without repeating parameter resolution.
        key.1 = self.canonicalize_spec_sig(base, sig);
        if self.initialized_spec_statics.contains(&key) {
            return;
        }
        self.pending_spec_inits.push(key);
        if self.spec_init_depth > 0 {
            return; // will be processed by the outermost caller
        }
        self.spec_init_depth = 1;
        while let Some((b, s)) = self.pending_spec_inits.pop() {
            if !self.initialized_spec_statics.insert((b.clone(), s.clone())) {
                continue;
            }
            self.run_one_spec_statics(&b, &s);
        }
        self.spec_init_depth = 0;
    }

    /// Parse a string like `ClassName#(arg1,arg2)` into `(ClassName, "arg1,arg2")`.
    pub(super) fn extract_spec_from_string(&self, s: &str) -> Option<(String, String)> {
        // Whitespace-tolerant scan for `Base#(args)`. The parser reconstructs
        // parameterized type text with spaces around the `#`/parens
        // (`special_comp # ( N )`). Previously the code only matched the
        // compact `#(` form, so a SYMBOLIC value-param nested type argument
        // (e.g. `uvm_typeid#(special_comp#(N))` from inside
        // `special_comp#(N)`) was never parsed here — the value param `N`
        // stayed unresolved and fell back to its default, producing a
        // wrong-per-spec typeid/assoc key. Match `#` optionally followed by
        // spaces then `(`. `normalize_spec_ws` later canonically strips
        // remaining whitespace inside `sig`. Returns `(base, raw_sig)` where
        // base is the (possibly still symbolic) class name; callers that
        // need to re-extract nested specs keep whitespace handling here so
        // the raw sig is unchanged for further resolution.
        let bs = s.trim();
        let hash_idx = bs.find('#')?;
        let rest = &bs[hash_idx + 1..];
        let lparen = rest.find('(')?;
        let base = bs[..hash_idx].trim().to_string();
        if !bs.ends_with(')') {
            return None;
        }
        // `sig` is everything between `(` and the final `)`, preserving any
        // inner whitespace verbatim (the caller canonicalizes via
        // `normalize_spec_ws`).
        let open_paren = hash_idx + 1 + lparen;
        let sig = bs[open_paren + 1..bs.len() - 1].to_string();
        if self.get_class_def(&base).is_some() {
            return Some((base, sig));
        }
        None
    }

    /// Whether `class_name` declares any parameters (type or value). Used to
    /// decide per-specialization static storage: only a PARAMETERIZED class's
    /// statics vary per specialization. A static inherited from a
    /// NON-parameterized ancestor (e.g. a plain `class Base; static int c;`)
    /// is a single shared cell across every specialization of a derived
    /// parameterized class — keying it per-spec would wrongly split it.
    pub(super) fn class_is_parameterized(&self, class_name: &str) -> bool {
        let Some(cd) = self.get_class_def(class_name) else {
            return false;
        };
        // Only `param_order` and `type_param_names` reflect the class's
        // header `#(...)` parameter list. Do NOT check `param_defaults`,
        // which also contains class-BODY `localparam` declarations (e.g.
        // `localparam int DO_NOT_CATCH = 1;`). A class with only body
        // localparams is NOT parameterized — checking `param_defaults`
        // wrongly classified it as parameterized, causing its static-call
        // initializers to be skipped, which broke callback registration
        // for many tests.
        !cd.param_order.is_empty() || !cd.type_param_names.is_empty()
    }

    /// Check if `derived` extends `ancestor` (directly or transitively).
    pub(super) fn class_extends(&self, derived: &str, ancestor: &str) -> bool {
        let mut cur: Option<&str> = Some(derived);
        while let Some(cname) = cur {
            if cname == ancestor || self.class_origin(cname) == ancestor {
                return true;
            }
            cur = self
                .get_class_def(cname)
                .and_then(|cd| cd.extends.as_deref());
        }
        false
    }

    pub(super) fn run_one_spec_statics(&mut self, base: &str, sig: &str) {
        // Collect all static-call initializers from the class hierarchy.
        // §8.25: the chain of THIS specialization — its own class entry when
        // its base is a bound type parameter.
        let start = if self.dep_base.contains_key(base) {
            let args: Vec<String> = Self::split_spec_args(sig)
                .into_iter()
                .map(|a| a.trim().to_string())
                .collect();
            self.ensure_spec_class(base, &args)
        } else {
            base.to_string()
        };
        let mut inits: Vec<(String, String, Expression)> = Vec::new();
        let mut static_colls: Vec<(String, String, bool, u32, Option<Expression>)> = Vec::new();
        let mut static_fixed: Vec<(String, String, u32, Option<Expression>)> = Vec::new();
        {
            let mut cur = Some(start);
            while let Some(cname) = cur {
                if let Some(cd) = self.get_class_def(&cname) {
                    let is_param = self.class_is_parameterized(&cd.name);
                    if is_param {
                        for (prop, is_assoc, w) in cd.static_collections.iter() {
                            static_colls.push((
                                cd.name.clone(),
                                prop.clone(),
                                *is_assoc,
                                *w,
                                cd.property_inits.get(prop).cloned(),
                            ));
                        }
                        for (prop, _, _, w) in cd.static_fixed_arrays.iter() {
                            static_fixed.push((
                                cd.name.clone(),
                                prop.clone(),
                                *w,
                                cd.property_inits.get(prop).cloned(),
                            ));
                        }
                    }
                    for (prop, expr) in cd.property_inits.iter() {
                        if is_param
                            && cd.static_properties.contains(prop)
                            && !cd.static_collections.iter().any(|(n, ..)| n == prop)
                            && !cd.static_fixed_arrays.iter().any(|(n, ..)| n == prop)
                            && (Self::expr_contains_call(expr)
                                || Self::static_new_args(expr).is_some()
                                || self
                                    .class_prop_decl_type(cd, prop)
                                    .is_some_and(|dt| self.is_member_wise_type(dt)))
                        {
                            inits.push((cd.name.clone(), prop.clone(), expr.clone()));
                        }
                    }
                    cur = cd.extends.clone();
                } else {
                    break;
                }
            }
        }
        // Run each initializer with current_spec set to this specialization.
        let saved_spec = self.current_spec.clone();
        self.current_spec = Some((base.to_string(), sig.to_string()));
        let canon_sig = self.canonicalize_spec_sig(base, sig);
        for (cname, prop, is_assoc, default_w, init) in static_colls {
            let declaring_sig = if cname == base {
                canon_sig.clone()
            } else {
                self.ancestor_spec(base, &canon_sig, &cname)
                    .unwrap_or_else(|| canon_sig.clone())
            };
            self.current_spec = Some((cname.clone(), declaring_sig.clone()));
            let Some(spec_key) = self.static_prop_key_spec(
                &cname,
                &prop,
                Some(&(cname.clone(), declaring_sig)),
            ) else {
                continue;
            };
            if self.has_assoc_entry(&spec_key)
                || self.has_dynamic_array(&spec_key)
            {
                continue;
            }
            self.class_context_stack.push(Some(cname.clone()));
            self.this_stack.push(None);
            let Some((key_type, is_queue, default_iw, elem_type, queue_bound)) =
                self.module.classes.get(&cname).map(|cd| {
                    (
                        cd.static_assoc_key_types.get(&prop).cloned(),
                        cd.queue_property_names.contains(&prop),
                        cd.static_assoc_index_props.get(&prop).copied(),
                        self.class_prop_elem_type(cd, &prop).cloned(),
                        cd.queue_property_bounds.get(&prop).cloned(),
                    )
                })
            else {
                self.this_stack.pop();
                self.class_context_stack.pop();
                continue;
            };
            let elem_type = elem_type.map(|dt| {
                self.bind_type_params_in(&dt, &|n| self.resolve_type_param_binding(n))
                    .unwrap_or(dt)
            });
            let width = elem_type
                .as_ref()
                .map(|dt| {
                    let resolved = self.resolve_dt(dt);
                    let spec_params = self.class_spec_value_params();
                    let env = self.spec_param_env(&spec_params);
                    super::elaborate::resolve_type_width_env(
                        &resolved,
                        Some(&env),
                        Some(&self.module.typedefs),
                    )
                })
                .filter(|&w| w > 0)
                .unwrap_or_else(|| default_w.max(1));
            if is_queue {
                class_metadata!(self.module.queue_vars, insert(spec_key.clone()));
                if let Some(bound) = queue_bound {
                    let params = self.class_spec_value_params();
                    let env = self.spec_param_env(&params);
                    if let Some(capacity) =
                        super::elaborate::const_eval_i64_with_params_env(&bound, Some(&env))
                            .or_else(|| self.eval_expr(&bound).to_i64())
                            .and_then(Self::bounded_queue_capacity)
                    {
                        class_metadata!(
                            self.module.queue_max_sizes,
                            insert(spec_key.clone(), capacity)
                        );
                    }
                }
            }
            if is_assoc {
                // §7.8 and §8.25: a key type parameter belongs to this
                // specialization, including its width, sign and string kind.
                let concrete_key = key_type.as_deref().and_then(|key| self.resolve_type_param_binding(key));
                let key = concrete_key.as_deref().or(key_type.as_deref());
                let is_str = key.is_some_and(|key| {
                    key == "string" || self.module.typedef_types.get(key).is_some_and(|dt| {
                        matches!(self.resolve_dt_ref(dt), DataType::Simple {
                            kind: crate::ast::types::SimpleType::String, ..
                        })
                    })
                });
                let assoc_iw = (!is_str).then(|| {
                    concrete_key.as_deref().and_then(|key| {
                        let signed = self.concrete_type_signed(key)?;
                        let width = self.concrete_type_width(key)
                            .or_else(|| matches!(key, "bit" | "logic" | "reg").then_some(1))?;
                        Some((width, signed))
                    }).or(default_iw)
                }).flatten();
                class_metadata!(self.module.associative_arrays, entry(spec_key.clone()))
                    .or_insert(is_str);
                class_metadata!(self.module.assoc_elem_widths, entry(spec_key.clone()))
                    .or_insert(width);
                if let Some(iw) = assoc_iw {
                    class_metadata!(self.module.assoc_index_widths, entry(spec_key.clone()))
                        .or_insert(iw);
                }
                self.widths.insert(spec_key.clone(), width);
            } else {
                class_metadata!(self.module.dynamic_arrays, insert(spec_key.clone()));
                class_metadata!(self.module.arrays, entry(spec_key.clone()))
                    .or_insert((0, 63, width));
                self.widths.insert(spec_key.clone(), width);
                self.set_queue_size(&spec_key, 0);
            }
            if let Some(init) = init {
                let (pattern, assoc_items) = match &self.unpacked_pattern(&init).kind {
                    ExprKind::AssignmentPattern(items) if is_assoc => {
                        (true, Some(items.clone()))
                    }
                    ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_) => (true, None),
                    _ => (false, None),
                };
                if let Some(items) = assoc_items {
                    self.assign_assoc_pattern_of_type(&spec_key, width, &items, elem_type);
                } else if pattern && !is_assoc {
                    self.populate_queue_from_init(&spec_key, &init, elem_type);
                } else {
                    let lhs = super::property_initialization::prop_ident_expr(&prop);
                    let stmt = Statement::new(
                        StatementKind::BlockingAssign {
                            lvalue: lhs.clone(),
                            rvalue: init.clone(),
                        },
                        init.span,
                    );
                    self.exec_stmt_blocking_assign(&stmt, &lhs, &init);
                }
            }
            self.this_stack.pop();
            self.class_context_stack.pop();
        }
        for (cname, prop, default_w, init) in static_fixed {
            let declaring_sig = if cname == base {
                canon_sig.clone()
            } else {
                self.ancestor_spec(base, &canon_sig, &cname)
                    .unwrap_or_else(|| canon_sig.clone())
            };
            self.current_spec = Some((cname.clone(), declaring_sig.clone()));
            let Some(spec_key) = self.static_prop_key_spec(
                &cname,
                &prop,
                Some(&(cname.clone(), declaring_sig)),
            ) else {
                continue;
            };
            if self.has_array_entry(&spec_key) || self.has_array_2d_or_nd(&spec_key) {
                continue;
            }
            self.class_context_stack.push(Some(cname.clone()));
            self.this_stack.push(None);
            // §7.4.5: a multi-dimensional static array has its full shape.
            let nd = self
                .module
                .classes
                .get(&cname)
                .and_then(|c| c.static_nd_arrays.get(&prop))
                .cloned()
                .filter(|_| self.static_nd_store_applies(&cname, &prop));
            if let Some((default_shape, width)) = nd {
                // §8.25: a bound that names a class parameter takes this
                // specialization's value.
                let shape = self
                    .module
                    .classes
                    .get(&cname)
                    .and_then(|c| c.param_sized_props.get(&prop))
                    .cloned()
                    .and_then(|dims| self.eval_static_nd_bounds(&dims))
                    .map(|b| {
                        b.iter()
                            .map(|&(l, r)| (l.min(r), l.max(r)))
                            .collect::<Vec<_>>()
                    })
                    .filter(|sh| sh.len() == default_shape.len())
                    .unwrap_or(default_shape);
                // §8.25: so does an element width that names one
                // (`logic [W-1:0]`, a type parameter `T`).
                let width = self
                    .class_array_layout(&cname, &prop)
                    .map(|l| l.width)
                    .filter(|&w| w > 0)
                    .unwrap_or(width);
                self.register_static_nd_store(&cname, &prop, &spec_key, &shape, width);
                if let Some(init) = init {
                    self.store_static_nd_init(&spec_key, &init, &shape, width);
                }
            } else if let Some(layout) = self.class_array_layout(&cname, &prop) {
                let default = layout.default_value();
                class_metadata!(
                    self.module.arrays,
                    insert(spec_key.clone(), (layout.lo, layout.hi, layout.width))
                );
                let declared = if layout.descending {
                    class_metadata!(self.module.descending_arrays, insert(spec_key.clone()));
                    (layout.hi, layout.lo)
                } else {
                    (layout.lo, layout.hi)
                };
                class_metadata!(
                    self.module.unpacked_decl_dims,
                    insert(spec_key.clone(), vec![declared])
                );
                self.widths.insert(spec_key.clone(), layout.width);
                for i in layout.lo..=layout.hi {
                    let mut elem = spec_key.clone();
                    elem.push('[');
                    Self::push_i64(&mut elem, i);
                    elem.push(']');
                    self.widths.insert(elem.clone(), layout.width);
                    if !self.sig_contains_key(&elem) {
                        self.sig_insert(elem, default.clone());
                    }
                }
                if let Some(init) = init {
                    self.store_class_fixed_array_init(&spec_key, &init, &layout);
                }
            } else {
                let w = default_w.max(1);
                class_metadata!(self.module.arrays, insert(spec_key.clone(), (0, -1, w)));
            }
            self.this_stack.pop();
            self.class_context_stack.pop();
        }
        for (cname, prop, init) in inits {
            // An inherited static belongs to the DECLARING specialization,
            // so direct and derived references share its single initializer.
            let declaring_sig = self
                .ancestor_spec(base, &canon_sig, &cname)
                .unwrap_or_else(|| canon_sig.clone());
            self.current_spec = Some((cname.clone(), declaring_sig.clone()));
            let spec_key = format!("{}#{}::{}", cname, declaring_sig, prop);
            if self.class_statics.contains_key(&spec_key) {
                continue;
            }
            // Seed before evaluating: a constructor can read its own static
            // handle (or re-enter this specialization) while it is still null.
            let seed = self
                .get_class_def(&cname)
                .and_then(|cd| cd.properties.get(&prop))
                .map(|p| p.value.to_value())
                .unwrap_or_else(|| Value::zero(32));
            self.class_statics.insert(spec_key.clone(), seed);
            if self.initialize_static_struct(&cname, &prop, &init) {
                continue;
            }
            self.class_context_stack.push(Some(cname.clone()));
            self.this_stack.push(None);
            let v = if let Some(args) = Self::static_new_args(&init) {
                self.construct_static_property(&cname, &prop, args)
                    .unwrap_or_else(|| Value::zero(32))
            } else {
                self.eval_expr(&init)
            };
            self.this_stack.pop();
            self.class_context_stack.pop();
            self.sync_static_proxy_init(&spec_key, &v);
            self.class_statics.insert(spec_key.clone(), v);
        }
        self.current_spec = Some((base.to_string(), sig.to_string()));
        let targets: Vec<DataType> = self
            .get_class_def(base)
            .map(|cd| cd.typedef_targets.values().cloned().collect())
            .unwrap_or_default();
        self.class_context_stack.push(Some(base.to_string()));
        for dt in targets {
            if let Some((b, s)) = self.spec_from_typedef_dt(&dt) {
                self.ensure_spec_statics(&b, &s);
            }
        }
        self.class_context_stack.pop();
        self.current_spec = saved_spec;
    }

    /// Bare class constructors need a declared destination type (§8.8).
    pub(super) fn static_new_args(init: &Expression) -> Option<&[Expression]> {
        match &init.kind {
            ExprKind::Call(bx_call)
                if matches!(&bx_call.func.kind, ExprKind::Ident(h)
                if h.path.len() == 1 && h.path[0].name.name == "new") =>
            {let (_func, args) = (&bx_call.func, &bx_call.args);
                Some(args)
            }
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new" => Some(&[]),
            _ => None,
        }
    }

    /// Initialization-only typed dispatch, shared by concrete and generic
    /// classes. Resolve aliases/parameters before entering the constructor.
    pub(super) fn construct_static_property(
        &mut self,
        cname: &str,
        prop: &str,
        args: &[Expression],
    ) -> Option<Value> {
        let cd = self.get_class_def(cname)?;
        let tn = cd.properties.get(prop)?.type_name.as_deref()?.clone();
        if let Some(kind) = self.builtin_container_kind(&tn) {
            let typed = cd
                .property_types
                .get(prop)
                .is_some_and(|dt| self.mailbox_decl_is_typed(dt));
            let h = self.alloc_typed_container(kind, args, typed);
            return Some(Value::from_u64(h as u64, 32));
        }
        let tn = self.resolve_type_param_binding(&tn).unwrap_or(tn);
        let tref = crate::ast::types::TypeName {
            scopes: Vec::new(),
            name: crate::ast::Identifier {
                name: tn.clone(),
                span: crate::ast::Span::dummy(),
            },
            span: crate::ast::Span::dummy(),
            bound: Default::default(),
        };
        let (base, mut type_args) = if let Some((base, sig)) = self.extract_spec_from_string(&tn) {
            let args = Self::split_spec_args(&sig)
                .iter()
                .map(|frag| self.static_spec_arg_expr(frag, tref.span))
                .collect();
            (base, Some(args))
        } else {
            self.resolve_typeref_class_with_type_args(&tref)?
        };
        if let Some(ta) = self
            .get_class_def(cname)
            .and_then(|cd| cd.property_type_args.get(prop))
        {
            type_args = Some(ta.clone());
        }
        let target = self.module.classes.get(&base)?.clone();
        let type_args = type_args.map(|ta| {
            ta.iter()
                .map(|e| self.freeze_static_type_arg(e))
                .collect::<Vec<_>>()
        });
        Some(self.instantiate_class_with_type_args(&target, args, type_args.as_deref()))
    }

    /// Freeze constructor type arguments while their declaring class is
    /// active. Keep named assignments and type literals intact.
    pub(super) fn freeze_static_type_arg(&self, e: &Expression) -> Expression {
        if let ExprKind::NamedArg(bx_named_arg1) = &e.kind {let (name, expr) = (&bx_named_arg1.name, &bx_named_arg1.expr);
            return Expression::new(
                ExprKind::NamedArg(Box::new(NamedArgData {
                    name: name.clone(),
                    expr: expr
                        .as_ref()
                        .map(|e| Box::new(self.freeze_static_type_arg(e))),
                })),
                e.span,
            );
        }
        if matches!(e.kind, ExprKind::TypeLiteral(_)) {
            return e.clone();
        }
        self.expr_to_spec_fragment(e)
            .map(|frag| self.static_spec_arg_expr(&frag, e.span))
            .unwrap_or_else(|| e.clone())
    }

    /// Reconstitute a resolved type/value fragment without evaluating a type
    /// name as a value, or losing a nested class specialization's arguments.
    pub(super) fn static_spec_arg_expr(&self, frag: &str, span: crate::ast::Span) -> Expression {
        let text = frag.trim();
        if let Some(text) = text.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            return Expression::new(ExprKind::StringLiteral(text.to_string()), span);
        }
        if let Some(number) = Self::parse_spec_number(text.trim_start_matches('-')) {
            let literal = Expression::new(ExprKind::Number(Box::new(number)), span);
            return if text.starts_with('-') {
                Expression::new(
                    ExprKind::Unary {
                        op: UnaryOp::Minus,
                        operand: Box::new(literal),
                    },
                    span,
                )
            } else {
                literal
            };
        }
        let ident = |name: &str| Self::hier_ident_expr(Self::iface_path_segs(name, span), span);
        if let Some((base, sig)) = self.extract_spec_from_string(text) {
            return Expression::new(
                ExprKind::Specialization(Box::new(SpecializationData {
                    base: Box::new(ident(&base)),
                    type_args_text: sig,
                })),
                span,
            );
        }
        ident(text)
    }

    /// The integer value of an `extends` argument expression, given the
    /// integer parameters of its class.
    fn eval_extends_expr(
        e: &Expression,
        bindings: &std::collections::HashMap<String, String>,
    ) -> Option<String> {
        let mut ptab: HashMap<String, Value> = HashMap::default();
        for (k, v) in bindings {
            if let Ok(n) = v.parse::<i64>() {
                ptab.insert(k.clone(), Self::signed_i64_value(n));
            }
        }
        super::elaborate::const_eval_class_param_i64(e, Some(&ptab)).map(|n| n.to_string())
    }

    /// A parametric type or value fragment of `cd`'s `extends` clause, such as
    /// `logic[(W-1):0]` or `(W*2)`. Substitute the bound parameters of `cd`,
    /// then fold the result so an ancestor method's parameters resolve (e.g.
    /// `N` = W*2, `$bits(T)` over `logic[W-1:0]`).
    fn bind_extends_expr(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        arg: &str,
        bindings: &std::collections::HashMap<String, String>,
    ) -> String {
        let mut sub = arg.to_string();
        for (p, binding) in bindings.iter() {
            if cd.param_order.iter().any(|x| x == p) {
                sub = Self::replace_ident_token(&sub, p, binding);
            }
        }
        self.fold_vector_frag_ranges(&sub)
            .or_else(|| self.fold_const_spec_text(&sub))
            .unwrap_or(sub)
    }

    /// `carry_spec_arg_names` for a specialization `head#(args)tail`, with
    /// each argument that names a bound parameter folded to its value:
    /// `H#(U + 1)` with `U` = 6 is `H#(7)` (§8.25), at any depth.
    fn bind_nested_spec_args(
        &self,
        arg: &str,
        carried: &std::collections::HashMap<String, String>,
    ) -> String {
        // The first `#(` outside a string, and its closing parenthesis.
        let (mut open, mut close) = (None, None);
        let (mut depth, mut in_string, mut prev) = (0usize, false, ' ');
        for (i, c) in arg.char_indices() {
            match c {
                '"' if prev != '\\' => in_string = !in_string,
                '(' if !in_string => {
                    if open.is_none() && prev == '#' {
                        open = Some(i + 1);
                        depth = 0;
                    }
                    depth += 1;
                }
                ')' if !in_string => {
                    depth = depth.saturating_sub(1);
                    if open.is_some() && depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
            prev = c;
        }
        let (Some(open), Some(close)) = (open, close) else {
            return arg.to_string();
        };
        let (head, args) = (&arg[..open], &arg[open..close]);
        // `C#(U)::D#(U)`: the rest may hold another list.
        let tail = self.bind_nested_spec_args(&arg[close..], carried);
        let bound: Vec<String> = Self::split_spec_args(args)
            .iter()
            .map(|a| {
                let a = a.trim();
                if let Some((name, value)) = Self::named_spec_arg(a) {
                    let value = self.bind_nested_spec_arg(value, carried);
                    return format!(".{name}({value})");
                }
                self.bind_nested_spec_arg(a, carried)
            })
            .collect();
        format!("{head}{}{tail}", bound.join(","))
    }

    fn bind_nested_spec_arg(
        &self,
        arg: &str,
        carried: &std::collections::HashMap<String, String>,
    ) -> String {
        if arg.contains("#(") {
            return self.bind_nested_spec_args(arg, carried);
        }
        // The text of a string names no parameter.
        if arg.contains('"') {
            return arg.to_string();
        }
        // One pass over the names, as in a list of one argument.
        let list = Self::carry_spec_arg_names(&format!("#({arg})"), carried);
        let bound = &list[2..list.len() - 1];
        if bound == arg {
            return arg.to_string();
        }
        self.fold_vector_frag_ranges(bound)
            .or_else(|| self.fold_const_spec_text(bound))
            .unwrap_or_else(|| bound.to_string())
    }

    /// §8.25: the `i`th argument `arg` of `cd`'s `extends` clause, not a bare
    /// parameter name, with the parameters of `cd` bound. `extends B #(U + 1)`
    /// names the specialization by its value. A form without a text
    /// (`$clog2(U)`) is evaluated as an expression.
    fn carry_extends_text(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        i: usize,
        arg: &str,
        carried: &std::collections::HashMap<String, String>,
    ) -> String {
        if arg.contains("#(") {
            return self.bind_nested_spec_args(arg, carried);
        }
        if arg == "<unknown>"
            && cd.extends_args.len() == cd.extends_type_args.len()
            && let Some(v) = Self::eval_extends_expr(&cd.extends_args[i], carried)
        {
            return v;
        }
        // Any other argument keeps its text: a literal's width is part of an
        // untyped parameter's type (`-8'd5`), and a string names no parameter.
        let names_param = !arg.contains('"')
            && cd.param_order.iter().any(|p| {
                carried.contains_key(p) && Self::replace_ident_token(arg, p, "") != arg
            });
        if names_param {
            self.bind_extends_expr(cd, arg, carried)
        } else {
            arg.to_string()
        }
    }

    /// Compute the specialization signature for `ancestor_class` given a
    /// leaf class `leaf_class` with spec signature `leaf_sig`.
    ///
    /// Walks the `extends` chain from `leaf_class` towards `ancestor_class`,
    /// resolving the parent's type args at each hop using the child's
    /// type-param bindings (derived from `leaf_sig` matched to
    /// `param_order`).
    ///
    /// Example: `callbacks#(my_obj, my_cb)` extends
    /// `typed_callbacks#(T)`. Given leaf `callbacks` with sig
    /// `my_obj,my_cb`, the ancestor `typed_callbacks` gets spec `my_obj`
    /// (the first type arg, since `T` maps to it).
    pub(super) fn ancestor_spec(
        &self,
        leaf_class: &str,
        leaf_sig: &str,
        ancestor_class: &str,
    ) -> Option<String> {
        if leaf_class == ancestor_class {
            return Some(leaf_sig.to_string());
        }
        // Build the leaf's type-param bindings from its spec signature.
        let leaf_args = Self::split_spec_args(leaf_sig);
        let mut bindings: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        {
            let cd = self.module.classes.get(leaf_class)?;
            let order: &[String] = if cd.param_order.is_empty()
                && !(cd.param_defaults.is_empty() && cd.type_param_names.is_empty())
            {
                return None;
            } else {
                &cd.param_order
            };
            for (i, arg) in leaf_args.iter().enumerate() {
                if let Some(pname) = order.get(i) {
                    bindings.insert(pname.clone(), arg.trim().to_string());
                }
            }
        }
        // Walk the extends chain resolving type args at each hop — from the
        // specialization's own class entry when its base is a bound type
        // parameter (§8.25).
        let mut cur = self.spec_entry(leaf_class, leaf_sig);
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let cd = self.module.classes.get(&cur)?;
            let parent = cd.extends.clone()?;
            // Resolve extends args using current bindings. A bare name is a
            // parameter of THIS class: its binding, or — when the leaf
            // specialization did not provide it — its DEFAULT, so the
            // ancestor signature matches the one a directly-named
            // specialization would produce. Without this, a defaulted type
            // param leaks its bare parameter identifier name into the
            // ancestor sig, yielding a static key that no writer ever used —
            // so inherited statics read as default/uninitialized. IEEE
            // 1800-2023 §6.20.2 — and the default is evaluated against the
            // parameters before it (`int D = W*2` follows this
            // specialization's W).
            let name_arg = |nm: &str| -> String {
                if let Some(v) = bindings.get(nm) {
                    return v.clone();
                }
                if let Some(i) = cd.param_order.iter().position(|p| p == nm) {
                    let mut bound: Vec<String> = Vec::with_capacity(i);
                    for (j, p) in cd.param_order[..i].iter().enumerate() {
                        match bindings
                            .get(p)
                            .cloned()
                            .or_else(|| self.param_default_fragment(cd, j, &bound))
                        {
                            Some(v) => bound.push(v),
                            None => break,
                        }
                    }
                    if let Some(d) = self.param_default_fragment(cd, i, &bound) {
                        return d;
                    }
                }
                if let Some((_, frag)) = cd.type_param_defaults.iter().find(|(n, _)| n == nm) {
                    return frag.clone();
                }
                if let Some((_, Some(init))) = cd.param_defaults.iter().find(|(n, _)| n == nm) {
                    if let Some(frag) = self.expr_to_spec_fragment(init) {
                        return frag;
                    }
                }
                nm.to_string()
            };
            let has_proj = cd
                .extends_type_args
                .iter()
                .any(|t| Self::spec_projection(t).is_some());
            let parent_args: Vec<String> =
                if !has_proj && cd.extends_args.len() == cd.extends_type_args.len() {
                    cd.extends_args
                        .iter()
                        .zip(cd.extends_type_args.iter())
                        .map(|(e, text)| {
                            // A parameter inside a nested `#(...)`.
                            if text.contains("#(") && !text.contains("<unknown>") {
                                let bound = self.bind_nested_spec_args(text, &bindings);
                                if bound != *text {
                                    return bound;
                                }
                            }
                            if let crate::ast::expr::ExprKind::Ident(h) = &e.kind {
                                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                                    return name_arg(&h.path[0].name.name);
                                }
                            }
                            // An EXPRESSION extends-arg (`extends Base#(N * 3)`)
                            // must be evaluated with this class's bindings — the
                            // raw fragment "N*3" matches no registered spec and
                            // the ancestor silently fell back to its defaults.
                            Self::eval_extends_expr(e, &bindings)
                                .or_else(|| self.expr_to_spec_fragment(e))
                                .unwrap_or_default()
                        })
                        .collect()
                } else {
                    // A type argument written as a keyword type (`#(byte, 4)`) is
                    // no expression, so `extends_args` skips it and every later
                    // argument would shift one slot left; the textual list keeps
                    // every position.
                    let mut v: Vec<String> = Vec::with_capacity(cd.extends_type_args.len());
                    for t in cd.extends_type_args.iter() {
                        let t = t.trim();
                        if Self::spec_projection(t).is_some() {
                            // `BASE#[i]`: an argument of this class's binding of
                            // its base type parameter; one it does not spell
                            // (and every later one) takes the base's default.
                            match Self::carry_extends_arg(t, &|p| Some(name_arg(p))) {
                                Some(a) => v.push(a),
                                None => break,
                            }
                            continue;
                        }
                        let is_name = t
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                            && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                        v.push(if is_name {
                            name_arg(t)
                        } else if t.contains("#(") {
                            self.bind_nested_spec_args(t, &bindings)
                        } else {
                            self.bind_extends_expr(cd, t, &bindings)
                        });
                    }
                    v
                };
            // §25.9: a virtual-interface argument (`extends B#(virtual
            // I#(T))`) names this class's parameters inside its own `#(...)`.
            let parent_args: Vec<String> = parent_args
                .into_iter()
                .map(|a| match self.parse_vif_frag(&a) {
                    Some((iname, args, modport)) => {
                        let args = args
                            .iter()
                            .map(|x| {
                                let x = x.trim();
                                let is_name = x
                                    .chars()
                                    .next()
                                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                                    && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                                if is_name { name_arg(x) } else { x.to_string() }
                            })
                            .collect();
                        self.canonical_vif_frag(&iname, args, modport)
                    }
                    None => a,
                })
                .collect();
            if parent == ancestor_class || self.class_origin(&parent) == ancestor_class {
                return Some(parent_args.join(","));
            }
            // Update bindings for the parent class.
            let parent_cd = self.module.classes.get(&parent)?;
            let parent_order: &[String] = &parent_cd.param_order;
            let mut new_bindings = std::collections::HashMap::new();
            for (i, arg) in parent_args.iter().enumerate() {
                if let Some(pname) = parent_order.get(i) {
                    new_bindings.insert(pname.clone(), arg.clone());
                }
            }
            bindings = new_bindings;
            cur = parent;
        }
    }

    /// Canonicalize a specialization signature for a class so that two
    /// references to the SAME specialization produce the SAME static-storage
    /// key, regardless of how they were written.
    ///
    /// Two inconsistencies arise from defaulted parameters (IEEE 1800-2020
    /// §6.20.2):
    ///   1. A directly-named `C#(arg)` omits defaulted trailing params
    ///      (`callbacks#(a_comp)` → sig `"a_comp"`), but a typedef-based
    ///      call (`typedef C#(T,ST,CB) this_type;` then `this_type::get()`)
    ///      expands to ALL params, leaving an unbound one as its bare name
    ///      (`"a_comp,base_comp,CB"`).
    ///   2. Reaching `C` via an ancestor's `extends` resolves unbound params
    ///      differently than naming `C` directly.
    ///
    /// This folds both into one canonical form: for each position, if the
    /// fragment is the bare NAME of that position's parameter AND the param
    /// has a default, substitute the default; then pad any missing trailing
    /// positions with their defaults. So both `"a_comp"` and
    /// `"a_comp,base_comp,CB"` (for `derived_callbacks#(T,ST,CB=`
    /// `base_callback)`) become `"a_comp,base_comp,base_callback"`.
    ///
    /// Without this, an inherited static such as
    /// `callbacks::m_typeid` was written under one key and read under
    /// another, so `register_super_type` read 0 and the derived-type
    /// callback graph stayed empty.
    pub(super) fn replace_ident_token(s: &str, target: &str, replacement: &str) -> String {
        if !s.contains(target) || target.is_empty() {
            return s.to_string();
        }
        let mut out = String::new();
        let bytes = s.as_bytes();
        let t_len = target.len();
        let mut i = 0;
        while i < bytes.len() {
            if i + t_len <= bytes.len() && &s[i..i + t_len] == target {
                let prev_ok = if i == 0 {
                    true
                } else {
                    let b = bytes[i - 1];
                    !(b.is_ascii_alphanumeric() || b == b'_')
                };
                let next_ok = if i + t_len == bytes.len() {
                    true
                } else {
                    let b = bytes[i + t_len];
                    !(b.is_ascii_alphanumeric() || b == b'_')
                };
                if prev_ok && next_ok {
                    out.push_str(replacement);
                    i += t_len;
                    continue;
                }
            }
            out.push(bytes[i] as char);
            i += 1;
        }
        out
    }

    pub(super) fn get_class_def<'a>(
        &'a self,
        name: &str,
    ) -> Option<&'a crate::compiler::elaborate::ElaboratedClass> {
        self.module.classes.get(name).map(|c| c.as_ref())
    }

    pub(super) fn substitute_spec_params(&self, frag: &str) -> String {
        let (b, s) = match &self.current_spec {
            Some(pair) => pair,
            None => return frag.to_string(),
        };
        let cd = match self.get_class_def(b) {
            Some(cd) => cd,
            None => return frag.to_string(),
        };
        if cd.param_order.is_empty() {
            return frag.to_string();
        }
        let sig_frags = Self::split_spec_args(s);
        let mut result = frag.to_string();
        for (idx, pname) in cd.param_order.iter().enumerate() {
            if let Some(val) = sig_frags.get(idx) {
                let val_trimmed = val.trim();
                result = Self::replace_ident_token(&result, pname, val_trimmed);
            }
        }
        result
    }

    pub(super) fn canonicalize_spec_frag(&self, frag: &str) -> String {
        let frag_norm = frag.trim();
        // §8.25, §23.10: a type argument naming the instance's parameters
        // (`logic [u6.TW-1:0]`, see `subst_instance_params`).
        if frag_norm.contains('.')
            && let Some(sub) = self.subst_instance_params(frag_norm)
        {
            return self.canonicalize_spec_frag(&sub);
        }
        // §8.25, §6.20: a vector type argument's range is a constant
        // expression (`logic [6-1:0]` is `logic [5:0]`).
        if let Some(folded) = self.fold_vector_frag_ranges(frag_norm) {
            return self.canonicalize_spec_frag(&folded);
        }
        // §6.22.1: matching built-in types share one specialization signature
        // (`int` <-> `bit signed[31:0]`, `logic[7:0]` <-> `reg[7:0]`, `real` <-> `realtime`).
        if let Some(canon) = super::elaborate::canonicalize_builtin_type_fragment(frag_norm) {
            return canon;
        }
        // §6.22.1: `pkg::T` and the imported `T` are one type, so they
        // key one specialization.
        if let Some(leaf) = self.package_type_leaf(frag_norm) {
            return self.canonicalize_spec_frag(leaf);
        }
        if let Some((inner_base, inner_sig)) = self.extract_spec_from_string(frag_norm) {
            let canon_inner_sig = self.canonicalize_spec_sig(&inner_base, &inner_sig);
            if !canon_inner_sig.is_empty() {
                format!("{}#({})", inner_base, canon_inner_sig)
            } else {
                inner_base.to_string()
            }
        } else if let Some((inner_base, inner_sig)) = self.resolve_typedef_spec(frag_norm) {
            let canon_inner_sig = self.canonicalize_spec_sig(&inner_base, &inner_sig);
            if !canon_inner_sig.is_empty() {
                format!("{}#({})", inner_base, canon_inner_sig)
            } else {
                inner_base.to_string()
            }
        } else if let Some(t) = self.unpacked_typedef_rep(frag_norm) {
            // §6.22.1: typedefs of the same unpacked array type are one type
            // argument; with no design-level typedef spelling the type, the
            // type's own text (dimensions included) is the key.
            t
        } else if let Some(t) = self.typedef_alias_frag(frag_norm) {
            // §6.18: a typedef stands for its target type.
            self.canonicalize_spec_frag(&t)
        } else if let Some((name, args, modport)) = self.parse_vif_frag(frag_norm) {
            // §25.9/§6.22.1: one key per virtual-interface type however it is
            // spelled (`interface` keyword, defaults written out).
            let args = args
                .iter()
                .map(|a| {
                    self.fold_const_spec_frag(a.trim(), true)
                        .unwrap_or_else(|| self.canonicalize_spec_frag(a))
                })
                .collect();
            self.canonical_vif_frag(&name, args, modport)
        } else if let Some(v) = self.fold_const_spec_frag(frag_norm, false) {
            // §8.25: a value argument matches by VALUE (`P#(2+2)` is `P#(4)`).
            v
        } else {
            let short = frag_norm.to_string();
            // §8.25/§6.18: a class named through any of its registered
            // spellings (`Cfg` via an import, `my_pkg::Cfg`, `Outer::Inner`,
            // `my_pkg::Outer::Inner`) is ONE type argument. Resolve the
            // fragment to the declaring spelling so the specialization
            // signature — and with it every per-specialization static —
            // is shared however the argument was written.
            if let Some(canon) = self.canonical_class_frag(&short) {
                return canon;
            }
            if let Some(cd) = self.get_class_def(&short) {
                if !cd.param_order.is_empty() {
                    let canon_inner_sig = self.canonicalize_spec_sig(&short, "");
                    if !canon_inner_sig.is_empty() {
                        return format!("{}#({})", short, canon_inner_sig);
                    }
                }
            }
            short
        }
    }

    /// §8.25: map a class-name fragment — however spelled — to the ONE
    /// canonical key of the class it names, so specializations keyed by
    /// that argument share their statics. The elaborator registers a
    /// package class under both `Name` and `pkg::Name` (and a nested
    /// class under `Outer::Inner` and `pkg::Outer::Inner`), all mapping
    /// to the same `Arc<ElaboratedClass>`; the DECLARING spelling
    /// (`name`, or `enclosing::name` for a class nested in another) is
    /// the canonical one. A leaf name taken by a DIFFERENT class (two
    /// packages each declaring `Cfg`, a second nested `Inner`) keeps its
    /// distinct declaring name and remains a separate specialization.
    /// The class a plain type-argument fragment names. A direct key hit
    /// first; a `pkg::A::B` that is not a key falls back to `A::B`. The
    /// package collision pass can qualify the nested declaration itself.
    /// Older compiled artifacts also carry duplicated enclosing-name aliases;
    /// stripping the package keeps their original source spellings resolvable.
    fn class_arc_for_frag(
        &self,
        frag: &str,
    ) -> Option<std::sync::Arc<crate::compiler::elaborate::ElaboratedClass>> {
        if let Some(arc) = self.module.classes.get(frag) {
            return Some(arc.clone());
        }
        let mut parts: Vec<&str> = frag.split("::").collect();
        if parts.len() >= 3 {
            parts.remove(0);
            let stripped = parts.join("::");
            return self.module.classes.get(&stripped).cloned();
        }
        None
    }

    fn canonical_class_frag(&self, frag: &str) -> Option<String> {
        // Plain (possibly `::`-scoped) identifiers only: anything with
        // `#`, `[`, whitespace or operators is another branch's job.
        if frag.is_empty()
            || !frag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
        {
            return None;
        }
        let arc = self.class_arc_for_frag(frag)?;
        let mut declared = match &arc.enclosing {
            Some(outer) => {
                // §8.23 (#842): pkg_scope may already have qualified the
                // declaration as Outer::Inner. Join only the missing prefix,
                // exactly as the elaborator registers its class aliases.
                let includes = |scope: &str| {
                    arc.name == scope
                        || arc
                            .name
                            .strip_prefix(scope)
                            .is_some_and(|s| s.starts_with("::"))
                };
                if includes(outer) {
                    arc.name.clone()
                } else if let Some((at, _)) = outer
                    .match_indices("::")
                    .find(|(at, _)| includes(&outer[at + 2..]))
                {
                    format!("{}::{}", &outer[..at], arc.name)
                } else {
                    format!("{}::{}", outer, arc.name)
                }
            }
            None => arc.name.clone(),
        };
        // Pre-#842 artifacts can retain only the duplicated declaring alias.
        // Keep those aliases canonical with one another when decoding them.
        if !self.module.classes.contains_key(&declared)
            && let Some(outer) = &arc.enclosing
        {
            declared = format!("{}::{}", outer, arc.name);
        }
        if declared == frag {
            return None; // already the declaring spelling
        }
        // Artifact decoding reconstructs separate Arcs even for aliases.
        // The elaborator's declaring name (qualified on package collisions),
        // enclosing class and declaring module retain declaration identity.
        let declared_arc = self.module.classes.get(&declared)?;
        if !Self::same_class_declaration(&arc, declared_arc) {
            return None;
        }
        // A parameterized class keeps the default-argument completion the
        // final branch below applies (`box` -> `box#(int)`).
        if !arc.param_order.is_empty() {
            let sig = self.canonicalize_spec_sig(&declared, "");
            if !sig.is_empty() {
                return Some(format!("{}#({})", declared, sig));
            }
        }
        Some(declared)
    }

    fn same_class_declaration(
        a: &crate::compiler::elaborate::ElaboratedClass,
        b: &crate::compiler::elaborate::ElaboratedClass,
    ) -> bool {
        a.name == b.name && a.enclosing == b.enclosing && a.declaring_module == b.declaring_module
    }

    /// A module instance can register both an unqualified class name and
    /// its instance-qualified spelling for the same declaration (§8.25).
    pub(super) fn class_names_alias(&self, a: &str, b: &str) -> bool {
        a == b
            || self
                .module
                .classes
                .get(a)
                .zip(self.module.classes.get(b))
                .is_some_and(|(left, right)| Self::same_class_declaration(left, right))
    }

    /// Whether `class_name` (or an ancestor it inherits parameters from)
    /// declares `name` as a VALUE parameter, nearest declaration winning.
    /// Distinguishes a class parameter — whose value belongs to the
    /// specialization being executed — from an ordinary instance property
    /// that merely shares the name.
    pub(super) fn declares_value_param(&self, class_name: &str, name: &str) -> bool {
        let mut cur = Some(class_name);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(c) else {
                break;
            };
            if cd.type_param_names.iter().any(|t| t == name) {
                return false;
            }
            if cd.param_order.iter().any(|p| p == name)
                || cd.param_defaults.iter().any(|(n, _)| n == name)
            {
                return true;
            }
            if cd.properties.contains_key(name) {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §8.25: only parameters in the lexical class scope can shadow a module
    /// constant. An unrelated class declaring the same name has no effect.
    fn class_parameter_owner(&self, name: &str) -> Option<&str> {
        let Some(Some(context)) = self.class_context_stack.last() else {
            return None;
        };
        // Rule out ordinary type names before walking class scopes. A match
        // in this global index still requires the lexical lookup below.
        let names = self.class_member_names();
        if !names.params.contains(name) && !names.static_or_param.contains(name) {
            return None;
        }
        self.class_parameter_scopes(context)
            .into_iter()
            .find(|class| {
                self.module.classes.get(*class).is_some_and(|definition| {
                    definition.param_order.iter().any(|n| n == name)
                        || definition.type_param_names.iter().any(|n| n == name)
                        || definition.param_defaults.iter().any(|(n, _)| n == name)
                })
            })
    }

    pub(super) fn class_parameter_scopes<'a>(&'a self, context: &'a str) -> Vec<&'a str> {
        let mut pending = vec![(context, true)];
        let mut seen = Vec::new();
        let mut scopes = Vec::new();
        while let Some((class, lexical)) = pending.pop() {
            if seen.contains(&(class, lexical)) {
                continue;
            }
            seen.push((class, lexical));
            let Some(definition) = self.module.classes.get(class) else {
                continue;
            };
            if !scopes.contains(&class) {
                scopes.push(class);
            }
            // An ancestor's enclosing class is not itself inherited scope.
            if lexical && let Some(enclosing) = definition.enclosing.as_deref() {
                pending.push((enclosing, true));
            }
            if let Some(parent) = definition.extends.as_deref() {
                pending.push((parent, false));
            }
        }
        scopes
    }

    fn class_parameter_value(&self, owner: &str, name: &str) -> Option<Value> {
        let definition = self.module.classes.get(owner)?;
        if definition.type_param_names.iter().any(|n| n == name) {
            return None;
        }
        let lexical = self.lexical_value_spec();
        let signature = |class: &str| match &lexical {
            Some((base, sig)) if base == class => sig.clone(),
            // The level being executed is recorded under its BASE name while
            // the lexical scope names the specialization ENTRY (`Cn<Cn>` for
            // level `Cn#(Cn#(Leaf,2),3)`). They are the same level, so the
            // active signature is its argument list; matching only by exact
            // name produced an empty one and the parameter took its declared
            // default (`cc.vtag_super()` answering 11 for the N=3 level).
            Some((base, sig)) if self.class_origin(base) == self.class_origin(class) => {
                sig.clone()
            }
            Some((base, sig)) => self.ancestor_spec(base, sig, class).unwrap_or_default(),
            None => String::new(),
        };
        let number = |fragment: &str| self.eval_spec_number(fragment, true);
        let arguments = Self::split_spec_args(&signature(owner));
        if let Some(index) = definition.param_order.iter().position(|n| n == name)
            && let Some(argument) = arguments.get(index).filter(|a| !a.trim().is_empty())
        {
            return number(argument).map(|v| self.fit_class_value_param(definition, name, v, None));
        }
        if let Some((_, Some(initializer))) =
            definition.param_defaults.iter().find(|(n, _)| n == name)
            && let ExprKind::Number(number) = &initializer.kind
        {
            return Some(self.fit_class_value_param(
                definition,
                name,
                self.eval_number(number),
                None,
            ));
        }

        // A body localparam uses its declaring class's values, including the
        // concrete arguments of inherited parameters. Remove shadowed module
        // names before evaluating defaults, so a missing class binding cannot
        // silently turn into a module constant.
        let mut parameters = HashMap::default();
        let mut module_parameters_seeded = false;
        let mut scopes = self.class_parameter_scopes(owner);
        scopes.reverse();
        for class in scopes {
            let definition = self.module.classes.get(class)?;
            let arguments = Self::split_spec_args(&signature(class));
            for parameter in definition.type_param_names.iter() {
                parameters.remove(parameter);
            }
            for (parameter, _) in definition.param_defaults.iter() {
                parameters.remove(parameter);
            }
            let mut supplied = Vec::new();
            for (index, parameter) in definition.param_order.iter().enumerate() {
                if let Some(argument) = arguments.get(index).filter(|a| !a.trim().is_empty()) {
                    supplied.push(parameter.as_str());
                    if let Some(value) = number(argument) {
                        parameters.insert(parameter.clone(), value);
                    }
                }
            }
            for _ in 0..definition.param_defaults.len() {
                let mut changed = false;
                for (parameter, initializer) in definition.param_defaults.iter() {
                    if supplied.contains(&parameter.as_str()) || parameters.contains_key(parameter)
                    {
                        continue;
                    }
                    let Some(initializer) = initializer else {
                        continue;
                    };
                    let mut value = super::elaborate::const_eval_i64_with_params(
                        initializer,
                        Some(&parameters),
                    );
                    if value.is_none() && !module_parameters_seeded {
                        // Header bindings and ordinary class-local defaults
                        // need only the small overlay above. Copy the module
                        // table only when a default actually needs its scope.
                        let class_values = std::mem::take(&mut parameters);
                        parameters = self.copy_param_table();
                        for scope in self.class_parameter_scopes(class) {
                            let definition = self.module.classes.get(scope)?;
                            for parameter in definition.type_param_names.iter() {
                                parameters.remove(parameter);
                            }
                            for (parameter, _) in definition.param_defaults.iter() {
                                parameters.remove(parameter);
                            }
                        }
                        parameters.extend(class_values);
                        module_parameters_seeded = true;
                        value = super::elaborate::const_eval_i64_with_params(
                            initializer,
                            Some(&parameters),
                        );
                    }
                    if let Some(value) = value {
                        let mut value = Value::from_u64(value as u64, 64);
                        value.is_signed = true;
                        parameters.insert(parameter.clone(), value);
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        parameters
            .get(name)
            .cloned()
            .map(|v| self.fit_class_value_param(definition, name, v, Some(&parameters)))
    }

    /// The value of `Cls::name` written as specialization text, when `Cls`
    /// is a class with no parameter list and `name` a constant of its body
    /// whose declared value folds to a number. None for anything else.
    fn class_scope_const_frag(&self, frag: &str) -> Option<String> {
        let (cls, leaf) = frag.split_once("::")?;
        let ident = |s: &str| {
            s.as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        };
        if !ident(cls) || !ident(leaf) {
            return None;
        }
        let cd = self.module.classes.get(cls)?;
        if !cd.param_order.is_empty() || !cd.type_param_names.is_empty() {
            return None;
        }
        let (_, Some(e)) = cd.param_defaults.iter().find(|(n, _)| n == leaf)? else {
            return None;
        };
        super::elaborate::const_eval_class_param_i64(e, None).map(|n| n.to_string())
    }

    /// §8.25: specializations match when their value arguments have the SAME
    /// VALUE, however written: `P#(2+2)`, `P#('h4)` and `P#(4)` are one
    /// specialization with one set of statics. The decimal value of a
    /// specialization-argument text that is a constant integer expression
    /// of unsized operands; None for anything else (a type, a name, a
    /// string or real, x/z bits). A sized literal (`4'd4`) folds only for a
    /// `typed` integral parameter: an untyped one takes the literal's width
    /// as part of its type, so `Q#(4'd4)` is not `Q#(4)`. Memoized: keys are
    /// canonicalized at run time.
    pub(super) fn fold_const_spec_frag(&self, frag: &str, typed: bool) -> Option<String> {
        // §8.25, §23.10: elaboration qualifies a module instance's own
        // parameters in the arguments it writes (`g#(u6.PW * 2)`); each
        // stands for that instance's value.
        if frag.contains('.')
            && let Some(sub) = self.subst_instance_params(frag)
        {
            return self.fold_const_spec_frag(&sub, typed).or(Some(sub));
        }
        let b = frag.as_bytes();
        let first = *b.first()?;
        let ident_start = first.is_ascii_alphabetic() || first == b'_';
        if !(ident_start
            || first.is_ascii_digit()
            || matches!(first, b'\'' | b'(' | b'-' | b'+' | b'~' | b'!' | b'$'))
        {
            return None;
        }
        // A name is folded only when it is a design parameter (`P#(LP)`);
        // a type, class, or enum name keeps its spelling. Its value depends
        // on the scope, so it is not memoized.
        if ident_start && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_') {
            // An untyped parameter retains its actual's type, including the
            // literal width and signedness carried by the caller's binding.
            if !typed && self.class_parameter_owner(frag).is_some() {
                return self.enclosing_value_param_fragment(frag);
            }
            // `scoped_param_value` tests the parameter leaf names first: the
            // common type / class name costs one probe.
            let v = self.scoped_param_value(frag)?;
            return v.to_i64().map(|n| n.to_string());
        }
        // A package parameter named through its package (`P#(pkg::W)`) is
        // the same value as the imported `P#(W)`; a package type or enum
        // name keeps its spelling.
        if let Some(key) = self.package_param_key(frag) {
            return self.module.parameters.get(key)?.to_i64().map(|n| n.to_string());
        }
        // §8.23, §8.25: a body constant of a class, `P::w` (a `localparam`
        // or `parameter` in the body of a class with no parameter list), is
        // the same value: `db #(P::w)` and `db #(16)` name one
        // specialization when `P::w` is 16.
        if let Some(n) = self.class_scope_const_frag(frag) {
            return Some(n);
        }
        // Already canonical: a plain decimal.
        let digits = b.strip_prefix(b"-").unwrap_or(b);
        if !digits.is_empty() && digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        // A text with names folds only as an expression (`LP * 2`, `int'(5)`,
        // `$clog2(8)`): a type spelling (`int unsigned`, `virtual bus_if`) has
        // no operator, cast tick, or system-call prefix.
        let has_cast_tick = typed && frag.contains("'(");
        if ident_start
            && !has_cast_tick
            && !b.iter().any(|c| {
                matches!(
                    c,
                    b'+' | b'-'
                        | b'*'
                        | b'/'
                        | b'%'
                        | b'<'
                        | b'>'
                        | b'&'
                        | b'|'
                        | b'^'
                        | b'~'
                        | b'!'
                )
            })
        {
            return None;
        }
        let has_dollar = b.contains(&b'$');
        let allowed_sys = typed
            && (frag.contains("$clog2(")
                || frag.contains("$bits(")
                || frag.contains("$signed(")
                || frag.contains("$unsigned("));
        if (has_dollar && !allowed_sys)
            || b.iter()
                .any(|&c| matches!(c, b'.' | b'"' | b'?' | b'#' | b'[' | b'{'))
            || Self::has_xz_literal(b)
        {
            return None;
        }
        if !typed && b.contains(&b'\'') {
            return None;
        }
        // Class value parameters must be bound before the signature enters a
        // different callee's scope. Named class expressions are not memoized:
        // instances of the same lexical class can have different bindings.
        // Literal-only expressions remain context-independent and cached.
        if b.iter().any(|c| c.is_ascii_alphabetic() || *c == b'_')
            && matches!(self.class_context_stack.last(), Some(Some(_)))
        {
            return self.fold_const_spec_text(frag);
        }
        let key = if b.iter().any(|c| c.is_ascii_alphabetic() || *c == b'_') {
            let scope = self.name_resolve_hint.borrow().clone().unwrap_or_default();
            format!("{}|{}", scope, frag)
        } else {
            frag.to_string()
        };
        if let Some(hit) = self.spec_frag_fold_cache.borrow().get(&key) {
            return hit.clone();
        }
        let folded = self.fold_const_spec_text(frag);
        self.spec_frag_fold_cache
            .borrow_mut()
            .insert(key, folded.clone());
        folded
    }

    /// A `bit`/`logic`/`reg` vector fragment whose packed range bounds are
    /// constant expressions, with each bound folded to a decimal; None when
    /// every bound is already a number or one does not fold.
    pub(super) fn fold_vector_frag_ranges(&self, frag: &str) -> Option<String> {
        let kw = ["bit", "logic", "reg"]
            .into_iter()
            .find(|k| frag.starts_with(k))?;
        let open = frag.find('[')?;
        let head = &frag[..open];
        if head[kw.len()..]
            .trim()
            .split_whitespace()
            .any(|w| !matches!(w, "signed" | "unsigned"))
        {
            return None;
        }
        let mut out = head.to_string();
        let mut rest = &frag[open..];
        let mut changed = false;
        while let Some(body) = rest.strip_prefix('[') {
            let close = body.find(']')?;
            let (l, r) = body[..close].split_once(':')?;
            let mut bound = |t: &str| -> Option<String> {
                let t = t.trim();
                if t.parse::<i64>().is_ok() {
                    return Some(t.to_string());
                }
                changed = true;
                self.fold_const_spec_text(t)
            };
            let (l, r) = (bound(l)?, bound(r)?);
            out.push_str(&format!("[{l}:{r}]"));
            rest = body[close + 1..].trim_start();
        }
        (rest.is_empty() && changed).then_some(out)
    }

    /// `frag` with every instance-qualified parameter name (`u6.PW`, the
    /// spelling elaboration gives a module instance's own parameter inside a
    /// specialization's arguments) replaced by its decimal value; None when
    /// it names none.
    fn subst_instance_params(&self, frag: &str) -> Option<String> {
        let b = frag.as_bytes();
        let name_char = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
        let mut out = String::with_capacity(frag.len());
        let mut hit = false;
        let mut i = 0;
        while i < b.len() {
            let start = i;
            if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                while i < b.len() && (name_char(b[i]) || (b[i] == b'.' && i + 1 < b.len())) {
                    i += 1;
                }
                let name = &frag[start..i];
                if name.contains('.')
                    && let Some(v) = self.module.parameters.get(name).and_then(|v| v.to_i64())
                {
                    out.push_str(&v.to_string());
                    hit = true;
                    continue;
                }
            } else if b[i].is_ascii_digit() || b[i] == b'\'' {
                i += 1;
                while i < b.len() && (name_char(b[i]) || b[i] == b'\'') {
                    i += 1;
                }
            } else {
                i += frag[i..].chars().next().map_or(1, char::len_utf8);
            }
            out.push_str(&frag[start..i]);
        }
        hit.then_some(out)
    }

    /// The parameter value in the executing lexical scope: a class parameter
    /// first, otherwise the module constant resolved through its instance.
    pub(super) fn scoped_param_value(&self, name: &str) -> Option<Value> {
        if let Some(owner) = self.class_parameter_owner(name) {
            return self.class_parameter_value(owner, name);
        }
        let leaves = self.param_leaf_names.get_or_init(|| {
            self.module
                .parameters
                .keys()
                .map(|k| k.rsplit(['.', ':']).next().unwrap_or(k).to_string())
                .collect()
        });
        if !leaves.contains(name) {
            return None;
        }
        if let Some(v) = self.module.parameters.get(name) {
            return Some(v.clone());
        }
        let hint = self.name_resolve_hint.borrow().clone()?;
        let mut scope = hint.as_str();
        loop {
            if let Some(v) = self.module.parameters.get(&format!("{}.{}", scope, name)) {
                return Some(v.clone());
            }
            scope = scope.rsplit_once('.')?.0;
        }
    }

    #[inline(never)]
    pub(super) fn fold_const_spec_text(&self, text: &str) -> Option<String> {
        // Literals, operators, and parameters in the executing lexical scope.
        let literal_only = |e: &Expression| -> bool {
            fn walk(e: &Expression, ok_name: &dyn Fn(&str) -> bool) -> bool {
                match &e.kind {
                    ExprKind::Number(__n)
                        if matches!(
                            &**__n,
                            NumberLiteral::Integer { .. } | NumberLiteral::UnbasedUnsized(_)
                        ) => true,
                    ExprKind::Ident(_) => {
                        spec_operand_name(e).is_some_and(|n| ok_name(&n))
                     },
            ExprKind::MemberAccess(_bx_member_access) => {
                        spec_operand_name(e).is_some_and(|n| ok_name(&n))
                     }
                    ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => walk(x, ok_name),
                    ExprKind::Binary { left, right, .. } => {
                        walk(left, ok_name) && walk(right, ok_name)
                    }
                    ExprKind::Conditional {
                        condition,
                        then_expr,
                        else_expr,
                    } => {
                        walk(condition, ok_name)
                            && walk(then_expr, ok_name)
                            && walk(else_expr, ok_name)
                    }
                    ExprKind::SystemCall(bx_system_call2)
                        if matches!(
                            bx_system_call2.name.as_str(),
                            "$clog2"
                                | "$bits"
                                | "$signed"
                                | "$unsigned"
                                | "$__xz_type_cast"
                                | "$__xz_size_cast"
                                | "$__xz_named_cast"
                        ) =>
                    {let (name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                        let start = if matches!(name.as_str(), "$__xz_type_cast" | "$__xz_named_cast")
                        {
                            1
                        } else {
                            0
                        };
                        args.iter().skip(start).all(|a| {
                            matches!(a.kind, ExprKind::TypeLiteral(_)) || walk(a, ok_name)
                        })
                    }
                    _ => false,
                }
            }
            walk(e, &|n: &str| match self.package_param_key(n) {
                Some(key) => self.module.parameters.contains_key(key),
                None => self.scoped_param_value(n).is_some(),
            })
        };
        // `W`, or `pkg::W` (an identifier path or, in some contexts, a
        // member access); a longer path is rejected by `package_param_key`.
        fn spec_operand_name(e: &Expression) -> Option<String> {
            match &e.kind {
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
                {
                    Some(
                        h.path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("::"),
                    )
                }
                ExprKind::MemberAccess(bx_member_access1) => { let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member); match &expr.kind {
                    ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                        Some(format!("{}::{}", h.path[0].name.name, member.name))
                    }
                    _ => None,
                } },
                _ => None,
            }
        }
        let init = {
            if let Some(hit) = self.spec_expr_parse_cache.borrow().get(text) {
                hit.clone()
            } else {
                let parsed = Self::parse_const_spec_expr(text).or_else(|| {
                    (text.contains('$') || text.contains("'("))
                        .then(|| Self::parse_spec_arg_expr(text))
                        .flatten()
                });
                let mut cache = self.spec_expr_parse_cache.borrow_mut();
                if cache.len() >= 8192 {
                    cache.clear();
                }
                cache.insert(text.to_string(), parsed.clone());
                parsed
            }
        }?;
        if !literal_only(&init) {
            return None;
        }
        // The parameters it names, as seen from this scope.
        let mut ptab: HashMap<String, Value> = HashMap::default();
        fn names_in(e: &Expression, out: &mut Vec<String>) {
            match &e.kind {
                ExprKind::Ident(_) => {
                    out.extend(spec_operand_name(e))
                 },
            ExprKind::MemberAccess(_bx_member_access2) => {
                    out.extend(spec_operand_name(e))
                 }
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => names_in(x, out),
                ExprKind::Binary { left, right, .. } => {
                    names_in(left, out);
                    names_in(right, out);
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    names_in(condition, out);
                    names_in(then_expr, out);
                    names_in(else_expr, out);
                }
                ExprKind::SystemCall(bx_system_call3) => {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                    let start = if matches!(name.as_str(), "$__xz_type_cast" | "$__xz_named_cast") {
                        1
                    } else {
                        0
                    };
                    for a in args.iter().skip(start) {
                        names_in(a, out);
                    }
                }
                _ => {}
            }
        }
        if let ExprKind::SystemCall(sc) = &init.kind
            && sc.name == "$bits"
            && sc.args.len() == 1
            && let Some(n) = spec_operand_name(&sc.args[0])
            && let Some(&w) = self.module.typedefs.get(&n)
        {
            return Some(w.to_string());
        }
        let mut ids = Vec::new();
        names_in(&init, &mut ids);
        for n in ids {
            let v = match self.package_param_key(&n) {
                Some(key) => self.module.parameters.get(key)?.clone(),
                None => self.scoped_param_value(&n)?,
            };
            ptab.insert(n, v);
        }
        let v = super::elaborate::const_eval_class_param_i64(&init, Some(&ptab))?;
        Some(v.to_string())
    }

    /// The decimal value of a constant expression whose only names are
    /// package parameters (`pkg::N + pkg::K`); None when it reads anything
    /// else.
    pub(super) fn fold_package_const_expr(&self, e: &Expression) -> Option<String> {
        let mut ptab: HashMap<String, Value> = HashMap::default();
        if !self.bind_default_operands(e, &[], &[], &mut ptab) {
            return None;
        }
        super::elaborate::const_eval_class_param_i64(e, Some(&ptab)).map(|n| n.to_string())
    }

    /// §20.6.2: the width of the type named in a `$bits` argument of a
    /// specialization argument: a type written out, or a typedef of the
    /// design that no name in `shadowed` (the enclosing class's own
    /// parameters and typedefs) hides. None for anything else.
    fn spec_bits_of_type(&self, a: &Expression, shadowed: &[&str]) -> Option<i64> {
        // The name of the type, as the typedef tables spell it. A
        // package-qualified argument (`$bits(pk::s7_t)`) is keyed by its
        // `::`-joined segments.
        let mut qualified: Option<(String, Option<String>)> = None;
        let dt = match &a.kind {
            ExprKind::TypeLiteral(dt) => Some((**dt).clone()),
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|p| p.selects.is_empty()) =>
            {
                let nm = h.path[0].name.name.as_str();
                if shadowed.contains(&nm) {
                    return None;
                }
                let q = h
                    .path
                    .iter()
                    .map(|p| p.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join("::");
                qualified = Some((q, if h.path.len() == 1 { None } else { Some(nm.to_string()) }));
                None
            }
            ExprKind::MemberAccess(m) => {
                let crate::ast::expr::ExprKind::Ident(pkg) = &m.expr.kind else {
                    return None;
                };
                if pkg.path.len() != 1 {
                    return None;
                }
                let q = format!("{}::{}", pkg.path[0].name.name, m.member.name);
                qualified = Some((q, None));
                None
            }
            _ => return None,
        };
        if let Some(dt) = dt {
            let w = super::elaborate::resolve_type_width(
                &dt,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            return (w > 0).then_some(i64::from(w));
        }
        let (q, bare) = qualified?;
        let table = |nm: &str| -> Option<i64> {
            if let Some(dt) = self.module.typedef_types.get(nm) {
                let w = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                if w > 0 {
                    return Some(i64::from(w));
                }
            }
            self.module.typedefs.get(nm).map(|w| i64::from(*w))
        };
        table(&q).or_else(|| bare.as_deref().and_then(table))
    }

    /// `e` with each `$bits(type)` that `spec_bits_of_type` sizes replaced
    /// by its width as a decimal literal.
    fn fold_spec_bits_of_types(&self, e: &Expression, shadowed: &[&str]) -> Expression {
        if let ExprKind::SystemCall(bx_system_call4) = &e.kind
            && bx_system_call4.name.as_str() == "$bits"
            && bx_system_call4.args.len() == 1
            && let Some(w) = self.spec_bits_of_type(&bx_system_call4.args[0], shadowed)
        {
            return Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: None,
                    signed: true,
                    base: NumberBase::Decimal,
                    value: w.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                e.span,
            );
        }
        let mut out = e.clone();
        match &mut out.kind {
            ExprKind::SystemCall(bx_system_call5) => {
                for a in bx_system_call5.args.iter_mut() {
                    *a = self.fold_spec_bits_of_types(a, shadowed);
                }
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                **x = self.fold_spec_bits_of_types(x, shadowed);
            }
            ExprKind::Binary { left, right, .. } => {
                **left = self.fold_spec_bits_of_types(left, shadowed);
                **right = self.fold_spec_bits_of_types(right, shadowed);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                **condition = self.fold_spec_bits_of_types(condition, shadowed);
                **then_expr = self.fold_spec_bits_of_types(then_expr, shadowed);
                **else_expr = self.fold_spec_bits_of_types(else_expr, shadowed);
            }
            _ => {}
        }
        out
    }

    /// §8.25, §6.20.2, §23.10: a value argument written over the design's
    /// own integral parameters (`typedef C #(DATA_W) t;`, `typedef B #(M*8)
    /// t;` in a module), folded to the number it names. Kept as text, an
    /// operand spelled like one of the class's own parameters (`DATA_W`) read
    /// back as that parameter's default inside the class, and an expression
    /// that is not a package constant was dropped, so the parameter kept its
    /// default. Only outside any class, where no class parameter can shadow
    /// the name. None when the argument names anything else.
    pub(super) fn fold_design_param_expr(&self, e: &Expression) -> Option<String> {
        if self.current_spec.is_some()
            || self.class_context_stack.last().is_some_and(|c| c.is_some())
        {
            return None;
        }
        fn operands(sim: &Simulator, e: &Expression, named: &mut bool) -> bool {
            use crate::ast::types::{DataType, IntegerAtomType};
            match &e.kind {
                ExprKind::Number(__n)
                    if matches!(&**__n, crate::ast::expr::NumberLiteral::Integer { .. }) =>
                    true,
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => operands(sim, x, named),
                ExprKind::Binary { left, right, .. } => {
                    operands(sim, left, named) && operands(sim, right, named)
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    operands(sim, condition, named)
                        && operands(sim, then_expr, named)
                        && operands(sim, else_expr, named)
                }
                ExprKind::SystemCall(bx_system_call6)
                    if matches!(bx_system_call6.name.as_str(), "$clog2" | "$signed" | "$unsigned") =>
                {
                    bx_system_call6.args.iter().all(|a| operands(sim, a, named))
                }
                // §20.6.2: `$bits` of a named type is a constant.
                ExprKind::SystemCall(bx_system_call7) if bx_system_call7.name.as_str() == "$bits" && bx_system_call7.args.len() == 1 => {
                    let ok = sim.spec_bits_of_type(&bx_system_call7.args[0], &[]).is_some();
                    *named |= ok;
                    ok
                }
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
                {
                    let nm = h.path[0].name.name.as_str();
                    let integral = match sim.module.param_decl_types.get(nm) {
                        None => true,
                        Some(DataType::IntegerVector { .. }) => true,
                        Some(DataType::IntegerAtom { kind, .. }) => {
                            !matches!(kind, IntegerAtomType::Time)
                        }
                        Some(_) => false,
                    };
                    let ok = integral
                        && sim.module.declared_parameters.contains(nm)
                        && sim
                            .module
                            .parameters
                            .get(nm)
                            .is_some_and(|v| !v.is_real && v.width <= 64);
                    *named |= ok;
                    ok
                }
                _ => false,
            }
        }
        let mut named = false;
        if !operands(self, e, &mut named) || !named {
            return None;
        }
        let folded = self.fold_spec_bits_of_types(e, &[]);
        super::elaborate::const_eval_class_param_i64(&folded, Some(&self.module.parameters))
            .map(|n| n.to_string())
    }

    /// §8.25, §5.8, §23.10: a value argument of a typedef specialization
    /// written with a time literal or over the design's `time` or real
    /// parameters (`A #(.TT(48ns))`, `A #(.TT(6*CyclTime*0.8))` in a
    /// module), folded to its value in the writing scope's time unit. Such an
    /// argument was neither a number nor a parameter name, so the typedef
    /// dropped it and the class kept its default. Only outside any class, as
    /// `fold_design_param_expr`; None for an integral expression, which that
    /// function folds.
    pub(super) fn fold_design_time_expr(&self, e: &Expression) -> Option<String> {
        if self.current_spec.is_some()
            || self.class_context_stack.last().is_some_and(|c| c.is_some())
        {
            return None;
        }
        // §5.8, §6.12, §11.3.1: the value of a constant expression with a
        // time literal, a real literal or a `time`/real parameter of the
        // design in it, in the time unit of the scope that writes it.
        fn eval(sim: &Simulator, e: &Expression, real: &mut bool) -> Option<f64> {
            use crate::ast::expr::{BinaryOp, NumberLiteral, UnaryOp};
            match &e.kind {
                ExprKind::Number(__n) if matches!(&**__n, NumberLiteral::Integer { .. }) => {
                    super::elaborate::const_eval_i64_with_params(e, None).map(|n| n as f64)
                }
                ExprKind::Number(__n) if let NumberLiteral::Real(r) = &**__n => {
                    *real = true;
                    Some(*r)
                }
                ExprKind::Number(__n) if let NumberLiteral::Time(secs) = &**__n => {
                    *real = true;
                    let (unit_exp, prec_exp) = sim.current_timescale_exp();
                    Some(super::elaborate::time_literal_in_units(*secs, unit_exp, prec_exp))
                }
                ExprKind::Paren(x) => eval(sim, x, real),
                ExprKind::Unary {
                    op: UnaryOp::Minus,
                    operand,
                } => eval(sim, operand, real).map(|v| -v),
                ExprKind::Unary {
                    op: UnaryOp::Plus,
                    operand,
                } => eval(sim, operand, real),
                ExprKind::Binary { op, left, right } => {
                    let (l, r) = (eval(sim, left, real)?, eval(sim, right, real)?);
                    match op {
                        BinaryOp::Add => Some(l + r),
                        BinaryOp::Sub => Some(l - r),
                        BinaryOp::Mul => Some(l * r),
                        BinaryOp::Div if r != 0.0 => Some(l / r),
                        _ => None,
                    }
                }
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
                {
                    let nm = h.path[0].name.name.as_str();
                    if !sim.module.declared_parameters.contains(nm) {
                        return None;
                    }
                    let v = sim.module.parameters.get(nm)?;
                    if v.has_xz() {
                        return None;
                    }
                    let time_typed = matches!(
                        sim.module.param_decl_types.get(nm),
                        Some(crate::ast::types::DataType::IntegerAtom {
                            kind: crate::ast::types::IntegerAtomType::Time,
                            ..
                        })
                    );
                    if v.is_real || time_typed {
                        *real = true;
                    }
                    if v.is_real {
                        Some(v.to_f64())
                    } else if v.width <= 64 {
                        v.to_i64().map(|n| n as f64)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
        let mut real = false;
        let v = eval(self, e, &mut real)?;
        if !real || !v.is_finite() {
            return None;
        }
        Some(if v.fract() == 0.0 && v.abs() < 9.0e15 {
            format!("{}", v as i64)
        } else {
            format!("{v:?}")
        })
    }

    /// §8.25, §6.20.2: a constant expression over the ACTIVE specialization's
    /// value parameters (`W/4` in a typedef of `outer_c #(16)`), folded to
    /// the number it names there. `fold_package_const_expr` knows only
    /// literals and package parameters, so the argument was dropped and the
    /// parameter took its default.
    pub(super) fn fold_enclosing_param_expr(&self, e: &Expression) -> Option<String> {
        if !matches!(
            e.kind,
            ExprKind::Binary { .. }
                | ExprKind::Unary { .. }
                | ExprKind::Paren(_)
                | ExprKind::Conditional { .. }
                | ExprKind::SystemCall(_)
        ) {
            return None;
        }
        let (b, s) = self.current_spec.as_ref()?;
        let cd = self.get_class_def(b)?;
        let bound: Vec<String> = Self::split_spec_args(s)
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        let names = &cd.param_order[..cd.param_order.len().min(bound.len())];
        let mut ptab: HashMap<String, Value> = HashMap::default();
        if !self.bind_default_operands(e, names, &bound, &mut ptab) {
            return None;
        }
        super::elaborate::const_eval_class_param_i64(e, Some(&ptab)).map(|n| n.to_string())
    }

    /// `pkg::NAME` when `pkg` is a package of the design: the key
    /// `module.parameters` holds that package's parameter under. None for a
    /// bare name or any other scope.
    pub(super) fn package_param_key<'a>(&self, text: &'a str) -> Option<&'a str> {
        let (pkg, leaf) = text.split_once("::")?;
        let ident = |s: &str| {
            s.as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        };
        (ident(pkg) && ident(leaf) && self.module.packages.contains(pkg)).then_some(text)
    }

    /// Whether specialization-argument text holds an x/z/? digit: a based
    /// literal (`4'bx01`, `'hz`) or an unbased unsized `'x`/`'z`. Letters
    /// of names (`cfg_pkg::W`) are not digits.
    pub(super) fn has_xz_literal(b: &[u8]) -> bool {
        let mut i = 0;
        while i < b.len() {
            if b[i] != b'\'' {
                i += 1;
                continue;
            }
            i += 1;
            if i < b.len() && matches!(b[i], b's' | b'S') {
                i += 1;
            }
            if i < b.len() && matches!(b[i], b'b' | b'B' | b'o' | b'O' | b'd' | b'D' | b'h' | b'H') {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'?') {
                if matches!(b[i], b'x' | b'X' | b'z' | b'Z' | b'?') {
                    return true;
                }
                i += 1;
            }
        }
        false
    }

    /// `T[#(...)]` of a type argument spelled `pkg::T[#(...)]`, when the bare
    /// name `T` is tabled as that same package class or typedef (package
    /// members also live in the flat design namespace under their bare
    /// names). None when the bare name is some other declaration.
    pub(super) fn package_type_leaf<'a>(&self, frag: &'a str) -> Option<&'a str> {
        let (pkg, rest) = frag.split_once("::")?;
        if !self.module.packages.contains(pkg.trim()) {
            return None;
        }
        let rest = rest.trim();
        let head = rest[..rest.find(['#', ' ']).unwrap_or(rest.len())].trim();
        if head.is_empty() || !head.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return None;
        }
        let qualified = format!("{}::{}", pkg.trim(), head);
        let same_class = match (
            self.module.classes.get(&qualified),
            self.module.classes.get(head),
        ) {
            (Some(q), Some(b)) => Self::same_class_declaration(q, b),
            _ => false,
        };
        let same_typedef = !same_class
            && !rest.contains('#')
            && self.module.typedef_types.contains_key(&qualified)
            && self.module.typedef_types.contains_key(head)
            // register_scoped_typedef_alias stores `pkg::declared_name`.
            // A collision-qualified declaration `pkg::T` therefore ALSO
            // has `pkg::pkg::T`; it is not an alias of an unrelated bare T.
            // Structural equality cannot distinguish nominal enum types,
            // especially when different files have identical byte spans.
            && !self.module.typedef_types.contains_key(&format!("{}::{}", pkg.trim(), qualified));
        (same_class || same_typedef).then_some(rest)
    }

    /// IEEE 1800-2017 §6.20.2: the DECLARED DEFAULT of parameter
    /// `param_order[i]` of class `cd`, rendered as a specialization fragment
    /// and evaluated in the scope of the parameters before it — `bound[j]` is
    /// the fragment already bound to `param_order[j]`.
    ///
    /// A default may name an earlier parameter (`int D = W*2`, `type RSP =
    /// REQ`). Taken verbatim, the fragment named the parameter instead of its
    /// value in THIS specialization: a slot no lookup could bind (`D` read
    /// x), and a signature unlike the explicit spelling of the same
    /// specialization, so the two kept separate statics (§8.25). Returns
    /// None when the default cannot be reduced to a constant here; the
    /// runtime then evaluates it with the specialization active.
    pub(super) fn param_default_fragment(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        i: usize,
        bound: &[String],
    ) -> Option<String> {
        let order = &cd.param_order;
        let pname = order.get(i)?;
        let earlier = &order[..i.min(bound.len())];
        // The default sees the converted value of an earlier parameter.
        let mut cut: Vec<String> = Vec::new();
        for (j, b) in bound.iter().enumerate() {
            if let Some(v) = self.cut_value_param_frag(&cd.name, cd, j, &bound[..j], b) {
                if cut.is_empty() {
                    cut = bound.to_vec();
                }
                cut[j] = v;
            }
        }
        let bound = if cut.is_empty() { bound } else { &cut };
        let bound_of = |nm: &str| {
            earlier
                .iter()
                .position(|p| p == nm)
                .map(|j| bound[j].trim().to_string())
        };
        if let Some((_, d)) = cd.type_param_defaults.iter().find(|(n, _)| n == pname) {
            let d = d.trim();
            if let Some(v) = bound_of(d) {
                return Some(v);
            }
            // A specialized default (`type B = box#(T)`) follows the earlier
            // parameters it names.
            let mut out = d.to_string();
            if d.contains('#') {
                for (j, p) in earlier.iter().enumerate() {
                    out = Self::replace_ident_token(&out, p, bound[j].trim());
                }
            }
            return Some(out);
        }
        let init = cd
            .param_defaults
            .iter()
            .find(|(n, _)| n == pname)?
            .1
            .as_ref()?;
        match &init.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => {
                return self.expr_to_spec_fragment(init);
            }
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let nm = &h.path[0].name.name;
                if let Some(v) = bound_of(nm) {
                    return Some(v);
                }
                // Not a parameter of this class (an enum member, a package
                // constant): the name itself, resolved downstream.
                if !order.contains(nm) {
                    return self.expr_to_spec_fragment(init);
                }
                return None;
            }
            _ => {}
        }
        // An expression default (`W*2`, `A * pk::P`): fold it with the earlier
        // parameters bound. Only an integral parameter folds to an integer.
        let integral = match cd.property_types.get(pname) {
            Some(DataType::IntegerAtom { .. })
            | Some(DataType::IntegerVector { .. })
            | Some(DataType::Implicit { .. })
            | None => true,
            Some(_) => false,
        };
        if !integral {
            return None;
        }
        // A `$bits(type)` default (`int W = $bits(pkg::byte_t)`): the
        // operand is a type, not a value the fold below can bind, so it
        // fell through to the parameter's own name in the signature
        // (`C#(W)`), splitting the default specialization's statics from
        // `C#(8)`'s and reading the ancestor's default width. Size the
        // named type from the typedef tables, with the earlier
        // parameters bound for a dimension that names one.
        if let ExprKind::SystemCall(call) = &init.kind
            && call.name == "$bits"
            && let Some(arg) = call.args.first()
        {
            let width = match &arg.kind {
                ExprKind::TypeLiteral(dt) => {
                    let mut ptab: HashMap<String, Value> = HashMap::default();
                    for (j, p) in earlier.iter().enumerate() {
                        if let Some(n) = self.spec_number_i64(bound[j].trim()) {
                            ptab.insert(p.clone(), Value::from_u64(n as u64, 64));
                        }
                    }
                    let env = super::elaborate::ParamEnv::Overlay {
                        base: &self.module.parameters,
                        top: &ptab,
                    };
                    super::elaborate::resolve_type_width_env(
                        dt,
                        Some(&env),
                        Some(&self.module.typedefs),
                    )
                }
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    let joined = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::");
                    self.bits_of_named_type(&joined, earlier, bound)
                }
                // `pkg::byte_t` also parses as a member-access chain.
                ExprKind::MemberAccess { .. } => {
                    let mut links: Vec<&str> = Vec::new();
                    let mut cur = arg;
                    while let ExprKind::MemberAccess(access) = &cur.kind {
                        links.push(access.member.name.as_str());
                        cur = &access.expr;
                    }
                    match &cur.kind {
                        ExprKind::Ident(h)
                            if h.path.len() == 1 && h.path[0].selects.is_empty() =>
                        {
                            links.push(h.path[0].name.name.as_str());
                            links.reverse();
                            self.bits_of_named_type(&links.join("::"), earlier, bound)
                        }
                        _ => 0,
                    }
                }
                _ => 0,
            };
            if width > 0 {
                return Some(width.to_string());
            }
        }
        let mut ptab: HashMap<String, Value> = HashMap::default();
        if !self.bind_default_operands(init, earlier, bound, &mut ptab) {
            return None;
        }
        super::elaborate::const_eval_i64_with_params(init, Some(&ptab)).map(|n| n.to_string())
    }

    /// `$bits(<named type>)` for `param_default_fragment`: the typedef
    /// tables' width for the joined scoped name, or an earlier type
    /// parameter's bound fragment. 0 when neither names a sized type.
    fn bits_of_named_type(&self, joined: &str, earlier: &[String], bound: &[String]) -> u32 {
        // An earlier type parameter bound to a type fragment
        // (`type T = logic [7:0], int W = $bits(T)`).
        if !joined.contains("::")
            && let Some(j) = earlier.iter().position(|p| p == joined)
        {
            let frag = bound[j].trim();
            if let Some(n) = self.spec_number_i64(frag) {
                return n.max(0) as u32;
            }
            if let Some(&w) = self.module.typedefs.get(frag) {
                return w;
            }
        }
        self.module
            .typedefs
            .get(joined)
            .copied()
            .or_else(|| {
                self.module.typedef_types.get(joined).map(|dt| {
                    super::elaborate::resolve_type_width(
                        dt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                })
            })
            .unwrap_or(0)
    }

    /// The operands of a parameter default `e` for constant folding, keyed as
    /// `const_eval_i64_with_params` looks them up: the earlier parameters
    /// (from their bound fragments) and package-qualified parameters. False
    /// when `e` reads anything else — a later parameter, a type parameter, a
    /// bare outer name — so the fold never falls back to an unrelated
    /// same-named constant of some other scope.
    pub(super) fn bind_default_operands(
        &self,
        e: &Expression,
        earlier: &[String],
        bound: &[String],
        ptab: &mut HashMap<String, Value>,
    ) -> bool {
        match &e.kind {
            ExprKind::Number(_) => true,
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.bind_default_operands(x, earlier, bound, ptab)
            }
            ExprKind::Binary { left, right, .. } => {
                self.bind_default_operands(left, earlier, bound, ptab)
                    && self.bind_default_operands(right, earlier, bound, ptab)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.bind_default_operands(condition, earlier, bound, ptab)
                    && self.bind_default_operands(then_expr, earlier, bound, ptab)
                    && self.bind_default_operands(else_expr, earlier, bound, ptab)
            }
            ExprKind::SystemCall(bx_system_call8)
                if matches!(
                    bx_system_call8.name.as_str(),
                    "$clog2"
                        | "$signed"
                        | "$unsigned"
                        | "$__xz_type_cast"
                        | "$__xz_size_cast"
                        | "$__xz_named_cast"
                ) =>
            {let (name, args) = (&bx_system_call8.name, &bx_system_call8.args);
                let start = if matches!(name.as_str(), "$__xz_type_cast" | "$__xz_named_cast") {
                    1
                } else {
                    0
                };
                args.iter().skip(start).all(|a| {
                    matches!(a.kind, ExprKind::TypeLiteral(_))
                        || self.bind_default_operands(a, earlier, bound, ptab)
                })
            }
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                match h.path.as_slice() {
                    [seg] => {
                        let nm = &seg.name.name;
                        let Some(j) = earlier.iter().position(|p| p == nm) else {
                            return false;
                        };
                        let t = bound[j].trim();
                        let Some(n) = self.spec_number_i64(t) else {
                            return false;
                        };
                        ptab.insert(nm.clone(), Value::from_u64(n as u64, 64));
                        true
                    }
                    [pkg, seg] => {
                        let key = format!("{}::{}", pkg.name.name, seg.name.name);
                        match self.module.parameters.get(&key) {
                            Some(v) => {
                                ptab.insert(key, v.clone());
                                true
                            }
                            None => false,
                        }
                    }
                    _ => false,
                }
            }
            // `pkg::P` in a type's argument list parses as a member access.
            ExprKind::MemberAccess(bx_member_access3) => { let (expr, member) = (&bx_member_access3.expr, &bx_member_access3.member); match &expr.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    let key = format!("{}::{}", h.path[0].name.name, member.name);
                    match self.module.parameters.get(&key) {
                        Some(v) => {
                            ptab.insert(key, v.clone());
                            true
                        }
                        None => false,
                    }
                }
                _ => false,
            } },
            _ => false,
        }
    }

    /// A named specialization argument `.NAME(value)` split into its name and
    /// (trimmed) value text; None for a positional fragment.
    pub(super) fn named_spec_arg(frag: &str) -> Option<(&str, &str)> {
        let rest = frag.trim().strip_prefix('.')?;
        let open = rest.find('(')?;
        let name = rest[..open].trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        let value = rest[open + 1..].trim_end().strip_suffix(')')?;
        Some((name, value.trim()))
    }

    pub(super) fn canonicalize_spec_sig(&self, class_name: &str, sig: &str) -> String {
        let ctx = self.class_context_stack.last().and_then(|c| c.as_deref());
        let Some(ctx) = ctx else {
            if let Some(cached) = self
                .spec_sig_cache
                .borrow()
                .no_ctx
                .get(class_name)
                .and_then(|m| m.get(sig))
            {
                return cached.clone();
            }
            self.spec_opt_work[1].set(self.spec_opt_work[1].get() + 1);
            let res = self.canonicalize_spec_sig_uncached(class_name, sig);
            self.spec_sig_cache
                .borrow_mut()
                .no_ctx
                .entry(class_name.to_string())
                .or_default()
                .insert(sig.to_string(), res.clone());
            return res;
        };

        // Inside a class method/constructor: key by the full active lexical
        // specialization context so repeated calls within the same context hit
        // without allocating, and switches between contexts stay warm.
        let num_classes = self.module.classes.len();
        let current_spec = self
            .current_spec
            .as_ref()
            .map(|(b, s)| (b.as_str(), s.as_str()));
        let lex_owned = if self
            .current_spec
            .as_ref()
            .is_none_or(|(b, _)| b == ctx || self.class_is_a(ctx, b))
        {
            None
        } else {
            self.lexical_spec()
        };
        let lex_spec = match &lex_owned {
            Some((b, s)) => Some((b.as_str(), s.as_str())),
            None => current_spec,
        };
        let this_bindings = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|h| self.heap.get(h))
            .and_then(|o| o.as_ref())
            .map(|inst| inst.type_bindings())
            .filter(|m| !m.is_empty());

        let key = {
            let hint_guard = self.name_resolve_hint.borrow();
            let hint = hint_guard.as_deref();
            if let Some(hit) = self.spec_sig_cache.borrow().get_last_in_ctx(
                ctx,
                current_spec,
                lex_spec,
                hint,
                this_bindings,
                num_classes,
                class_name,
                sig,
            ) {
                return hit;
            }
            SpecSigCtxKey::new(ctx, current_spec, lex_spec, hint, this_bindings, num_classes)
        };
        if let Some(hit) = self
            .spec_sig_cache
            .borrow_mut()
            .promote_and_get(&key, class_name, sig)
        {
            return hit;
        }
        self.spec_opt_work[1].set(self.spec_opt_work[1].get() + 1);
        let res = self.canonicalize_spec_sig_uncached(class_name, sig);
        self.spec_sig_cache
            .borrow_mut()
            .insert_in_ctx(key, class_name, sig, &res);
        res
    }

    fn canonicalize_spec_sig_uncached(&self, class_name: &str, sig: &str) -> String {
        // The class's parameter lists are read in place: every call below
        // takes `&self`.
        let Some(cd) = self.module.classes.get(class_name) else {
            return sig.to_string();
        };
        let order = &cd.param_order;
        if order.is_empty() {
            return sig.to_string();
        }
        let mut frags: Vec<String> = Self::split_spec_args(sig)
            .into_iter()
            .map(|s| s.trim().to_string())
            .collect();
        // A slot filled with the parameter's own name because the named
        // list omitted it. That spelling is the default, not a reference
        // to an enclosing parameter of the same name.
        let mut omitted_slot = vec![false; frags.len()];
        // §8.25 named assignments (`.W(5)`) bind by NAME: move each to its
        // parameter's slot. A slot no argument names keeps its default,
        // spelled as the parameter's own name for the loop below to fill; a
        // trailing one is simply dropped.
        if frags.iter().any(|f| Self::named_spec_arg(f).is_some()) {
            let mut slots: Vec<Option<String>> = vec![None; order.len()];
            for (k, f) in frags.iter().enumerate() {
                match Self::named_spec_arg(f) {
                    Some((n, v)) => {
                        if let Some(i) = order.iter().position(|p| p == n) {
                            slots[i] = (!v.is_empty()).then(|| v.to_string());
                        }
                    }
                    None => {
                        if let Some(s) = slots.get_mut(k) {
                            *s = Some(f.clone());
                        }
                    }
                }
            }
            let used = slots.iter().rposition(|s| s.is_some()).map_or(0, |i| i + 1);
            omitted_slot = slots.iter().take(used).map(|s| s.is_none()).collect();
            frags = slots
                .into_iter()
                .take(used)
                .enumerate()
                .map(|(i, s)| s.unwrap_or_else(|| order[i].clone()))
                .collect();
        }
        // Fold/canonicalize a slot fragment so dependent defaults in later
        // slots see the folded integer value (`cdep#($clog2(8))` -> `"3,6"`).
        let fold_slot = |i: usize, f: &str, bound: &[String]| -> String {
            let typed = order.get(i).is_some_and(|p| {
                self.value_param_integral_context(class_name, p).is_some()
            });
            let folded = typed
                .then(|| self.fold_const_spec_frag(f.trim(), true))
                .flatten()
                .unwrap_or_else(|| self.canonicalize_spec_frag(f));
            if typed {
                self.cut_value_param_frag(class_name, cd, i, bound, &folded).unwrap_or(folded)
            } else {
                folded
            }
        };
        // Resolve each provided fragment: if it is the bare name of the
        // parameter at its own position and that param has a default,
        // substitute the default; then canonicalize it before evaluating
        // later slots.
        for i in 0..frags.len() {
            if order.get(i).is_some_and(|p| frags[i] == *p) {
                // The fragment is this parameter's own name. An omitted
                // argument is recorded that way and takes the default.
                // The same spelling is a real argument when an enclosing
                // specialization binds the name (`item#(H, D)` inside
                // `seq#(int H, int D)`). That binding wins over the default,
                // which would otherwise collapse `D` to `H` (32).
                let enclosing = if omitted_slot.get(i).copied().unwrap_or(false) {
                    None
                } else {
                    self.enclosing_value_param_fragment(&frags[i])
                };
                if let Some(v) = enclosing {
                    frags[i] = v;
                } else if let Some(d) = self.param_default_fragment(cd, i, &frags[..i]) {
                    frags[i] = d;
                }
            }
            frags[i] = fold_slot(i, &frags[i], &frags[..i]);
        }
        // Pad missing trailing positions with their defaults, each evaluated
        // in the scope of the parameters before it (§6.20.2). A default that
        // names an EARLIER parameter (`#(type REQ=uvm_sequence_item, type
        // RSP=REQ)` specialized as `Class#(simple_item)`, or `int D = W*2`)
        // must follow that parameter's binding here — else the partial
        // spelling keys a different per-spec static cell than the full one
        // (`simple_item,REQ` against `simple_item,simple_item`), although
        // §8.25 makes them one specialization. This is how UVM's
        // `uvm_sequence_library#(REQ,RSP=REQ)` keeps its static
        // `m_typewide_sequences` shared whether reached via `Lib::add_...`
        // (partial `#(simple_item)`) or via a derived subclass of the full
        // specialization.
        while frags.len() < order.len() {
            match self.param_default_fragment(cd, frags.len(), &frags) {
                Some(d) => {
                    let idx = frags.len();
                    let folded = fold_slot(idx, &d, &frags);
                    frags.push(folded);
                }
                None => break, // no reducible default here — leave partial
            }
        }
        frags.join(",")
    }

    /// §6.20.2, §8.25: the decimal argument `frag` of the integral parameter
    /// `param_order[i]` converted to the parameter's declared type: 20 for a
    /// `bit [3:0]` parameter is 4, 200 for a `byte` is -56. `bound` holds the
    /// arguments before it, which the declared range may name. None when the
    /// value already fits or the width is not a constant here.
    fn cut_value_param_frag(
        &self,
        class_name: &str,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        i: usize,
        bound: &[String],
        frag: &str,
    ) -> Option<String> {
        use crate::ast::types::{DataType, PackedDimension};
        // A literal above the range of `i64` is not folded to a decimal.
        let decimal = frag.trim().parse::<i128>().ok();
        let value = match decimal {
            Some(v) => v,
            None => {
                let NumberLiteral::Integer { size, signed, base, value, .. } =
                    Self::parse_spec_number(frag)?
                else {
                    return None;
                };
                let radix = match base {
                    NumberBase::Binary => 2,
                    NumberBase::Octal => 8,
                    NumberBase::Decimal => 10,
                    NumberBase::Hex => 16,
                };
                let v = i128::from(u64::from_str_radix(&value.replace('_', ""), radix).ok()?);
                match size {
                    Some(n @ 1..=64) => {
                        let modulus = 1i128 << n;
                        let v = v % modulus;
                        if signed && v >= modulus / 2 { v - modulus } else { v }
                    }
                    _ if signed => return None,
                    _ => v,
                }
            }
        };
        let pname = cd.param_order.get(i)?;
        let dt = self.class_param_decl_type(class_name, pname)?;
        if let DataType::TypeReference { name, .. } = &dt
            && cd.type_param_names.contains(&name.name.name)
        {
            return None;
        }
        let resolved = self.resolve_dt(&dt);
        let (mut width, signed) = self.value_param_integral_context(class_name, pname)?;
        if let DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } =
            &resolved
            && !dimensions.is_empty()
        {
            let mut top: HashMap<String, Value> = HashMap::default();
            for (p, b) in cd.param_order.iter().zip(bound) {
                // A parameter without a known value hides a design one.
                let v = b.trim().parse::<i64>().map_or_else(|_| Value::new(32), Self::signed_i64_value);
                top.insert(p.clone(), v);
            }
            let env = super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top: &top,
            };
            let mut w: u64 = 1;
            for d in dimensions {
                let PackedDimension::Range { left, right, .. } = d else {
                    return None;
                };
                let l = super::elaborate::const_eval_i64_with_params_env(left, Some(&env))?;
                let r = super::elaborate::const_eval_i64_with_params_env(right, Some(&env))?;
                w = w.checked_mul(l.abs_diff(r).checked_add(1)?)?;
            }
            width = u32::try_from(w).ok()?;
        }
        if width == 0 || width > 64 {
            return None;
        }
        let modulus = 1i128 << width;
        let mut cut = value.rem_euclid(modulus);
        if signed && cut >= modulus / 2 {
            cut -= modulus;
        }
        (decimal != Some(cut)).then(|| cut.to_string())
    }

    /// The active method's lexical specialization, including an inherited
    /// method's ancestor arguments. A free-function frame is a boundary.
    pub(super) fn lexical_value_spec(&self) -> Option<(String, String)> {
        let lexical = self.class_context_stack.last()?.as_ref()?;
        let (base, sig) = self
            .lexical_spec()
            .or_else(|| self.inherited_param_spec(lexical))
            .unwrap_or_else(|| (lexical.clone(), String::new()));
        if base != *lexical && self.class_is_a(&base, lexical) {
            Some((lexical.clone(), self.ancestor_spec(&base, &sig, lexical)?))
        } else {
            Some((base, sig))
        }
    }

    /// A value-parameter binding in the lexical enclosing specialization.
    ///
    /// `canonicalize_spec_sig` treats a fragment equal to the parameter's
    /// own name as an omitted argument. `item#(H, D)` written inside
    /// `seq#(int H, int D)` is that same spelling and means the outer
    /// parameter, not item's default.
    pub(super) fn enclosing_value_param_fragment(&self, pname: &str) -> Option<String> {
        let (base, sig) = self.lexical_value_spec()?;
        let cd = self.module.classes.get(&base)?;
        if cd.type_param_names.iter().any(|t| t == pname) {
            return None;
        }
        let idx = cd.param_order.iter().position(|p| p == pname)?;
        if Self::spec_arg_at(&sig, idx).is_some_and(|v| v.trim() == pname) {
            return None;
        }
        let sig = self.canonicalize_spec_sig(&base, &sig);
        let value = Self::spec_arg_at(&sig, idx)?;
        let value = value.trim();
        (!value.is_empty() && value != pname).then(|| value.to_string())
    }

    /// For a STATIC queue/associative/dynamic-array property of a
    /// parameterized class — accessed BARE inside a static method or a
    /// static initializer — return the per-specialization storage key
    /// (e.g. `uvmq#int::m_q`) so each specialization gets its own element
    /// storage and size cell. Instance methods (a non-zero `this`) and
    /// non-collection / non-static names are returned unchanged. Applied
    /// centrally in `eval_builtin_method` so every builtin
    /// (push_back/size/pop_front/...) keys off the same spec-aware name.
    pub(super) fn spec_static_coll_key<'n>(&self, name: &'n str) -> std::borrow::Cow<'n, str> {
        let this_h = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0);
        // Instance method: collection storage is instance-scoped
        // (`<handle>#name`), not static. A static method carries a ZERO
        // `this` handle, so filter that out.
        if this_h.is_some() {
            return std::borrow::Cow::Borrowed(name);
        }
        let Some(Some(ctx)) = self.class_context_stack.last().cloned() else {
            return std::borrow::Cow::Borrowed(name);
        };
        std::borrow::Cow::Owned(self.spec_static_coll_key_in_class(name, &ctx))
    }

    /// §8.9: the store of the static collection `name` of the running method's
    /// class, for compiled code. A method of an object finds it through the
    /// object, as the interpreter does.
    pub(super) fn own_static_coll_store(&self, name: &str) -> String {
        if self.this_stack.last().copied().flatten().is_some_and(|h| h != 0)
            && let Some(store) = self.instance_assoc_member(name)
        {
            return store;
        }
        self.spec_static_coll_key(name).into_owned()
    }

    /// The per-specialization store of the static collection `name` when
    /// running a static method of a parameterized class (see
    /// `spec_static_coll_key`); `None` everywhere else.
    #[inline]
    pub(super) fn static_method_coll_key(&self, name: &str) -> Option<String> {
        if !matches!(self.class_context_stack.last(), Some(Some(_)))
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .is_some_and(|h| h != 0)
        {
            return None;
        }
        self.static_method_coll_key_slow(name)
    }

    /// §8.9: the static collection a method names bare as `name`: the class
    /// whose method runs and the collection's store. `None` when `name` is
    /// anything else there, such as a local or an object's own member.
    pub(super) fn bare_static_coll(&self, name: &str) -> Option<(String, String)> {
        let key = self.instance_assoc_member(name)?;
        if key.as_bytes().first().is_none_or(u8::is_ascii_digit) {
            return None;
        }
        let object = self.this_stack.last().copied().flatten();
        let class = match object.and_then(|h| self.heap.get(h)?.as_ref()) {
            Some(inst) => inst.class_name.to_string(),
            None => self.class_context_stack.last().cloned().flatten()?,
        };
        self.collection_is_static_in(&class, name)
            .then_some((class, key))
    }

    /// The declared type of the elements in the rows of the static collection
    /// of arrays `member` of `class`'s chain, stored at `key`, with the type
    /// parameters of the running specialization bound (§8.25).
    pub(super) fn static_row_elem_type(
        &self,
        class: &str,
        member: &str,
        key: &str,
    ) -> Option<DataType> {
        if !self.names_coll_of_rows(key) {
            return None;
        }
        let mut cur = Some(class);
        while let Some(cd) = cur.and_then(|c| self.module.classes.get(c)) {
            if cd.static_collections.iter().any(|(n, ..)| n == member) {
                let dt = self.class_prop_elem_type(cd, member)?;
                return Some(
                    self.bind_type_params_in(dt, &|n| self.resolve_type_param_binding(n))
                        .unwrap_or_else(|| dt.clone()),
                );
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    #[cold]
    #[inline(never)]
    pub(super) fn static_method_coll_key_slow(&self, name: &str) -> Option<String> {
        let Some(Some(ctx)) = self.class_context_stack.last() else {
            return None;
        };
        if !self.coll_member_possible(name) || !self.collection_is_static_in(ctx, name) {
            return None;
        }
        let k = self.spec_static_coll_key_in_class(name, ctx);
        // §23.9: a struct the method declares hides the collection.
        (k.contains('#') && !self.frame_struct_hides(name)).then_some(k)
    }

    /// Resolve a bare static-collection member `name` to its storage key,
    /// walking the class hierarchy of the given concrete class `ctx`.
    /// Shared by the static-method path (ctx from `class_context_stack`) and
    /// the instance-method path (ctx from the runtime class of `this`), so a
    /// static COLLECTION (registered in `static_collections`, not in
    /// `assoc_properties`/`queue_properties`) read/written BARE from an
    /// instance method lands in the SAME shared store the static-method path
    /// (and any `ClassName::m[...]` spelling) uses.
    pub(super) fn spec_static_coll_key_in_class(&self, name: &str, ctx: &str) -> String {
        self.spec_static_coll_key_in_class_with(name, ctx, None)
    }

    /// `spec_static_coll_key_in_class` under the specialization `spec`
    /// (an object's own, §8.25) instead of the active one, when given.
    pub(super) fn spec_static_coll_key_in_class_with(
        &self,
        name: &str,
        ctx: &str,
        spec: Option<&(String, String)>,
    ) -> String {
        // A bare `pkg::cls::coll` reference to a colliding package
        // class arrives under its mangled key (`p1::lib`) with no
        // specialization active: it names the default specialization
        // (§8.25.1), the store `pkg::cls#()::coll` uses, not a sig-less
        // split. Inside the class the active specialization is the
        // class's own and stands.
        let default_spec;
        let spec = match spec {
            Some(s) => Some(s),
            None if self.is_mangled_pkg_class(ctx)
                && self
                    .current_spec
                    .as_ref()
                    .is_none_or(|(base, _)| base != ctx) =>
            {
                default_spec = (ctx.to_string(), self.canonicalize_spec_sig(ctx, ""));
                Some(&default_spec)
            }
            None => None,
        };
        // Walk ctx's inheritance chain for a STATIC collection property.
        // Static collections are registered in `static_collections`
        // (name, is_assoc, width) — NOT queue_properties/assoc_properties,
        // which are gated to non-static members during elaboration.
        let mut cur = Some(ctx.to_string());
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(&cn) {
                if cd.static_properties.contains(name)
                    && cd.static_collections.iter().any(|(n, _, _)| n == name)
                {
                    if let Some(key) = self.static_prop_key_spec(ctx, name, spec) {
                        // Rewrite storage to the per-DECLARING-class key ONLY
                        // when the bare name collides across classes (§8.9) or
                        // the class is parameterized (`#spec`). A statically
                        // unique collection name keeps the bare store the rest
                        // of the runtime uses; rewriting it would split
                        // storage and break the many bare-name accessors
                        // (including the UVM phase machinery).
                        if key.contains('#') || self.static_coll_name_collides(name) {
                            return key;
                        }
                    }
                }
                cur = cd.extends.clone();
            } else {
                break;
            }
        }
        name.to_string()
    }

    /// Walk the class hierarchy from `start_class` and return the
    /// `"DeclClass::prop"` storage key for a static property, if one of
    /// `start_class` or its ancestors declares `prop` as `static`.
    pub(super) fn static_prop_key(&self, start_class: &str, prop: &str) -> Option<String> {
        self.static_prop_key_spec(start_class, prop, None)
    }

    pub(super) fn static_prop_key_spec(
        &self,
        start_class: &str,
        prop: &str,
        spec_override: Option<&(String, String)>,
    ) -> Option<String> {
        self.static_prop_key_inner(start_class, prop, spec_override)
    }

    pub(super) fn static_prop_key_inner(
        &self,
        start_class: &str,
        prop: &str,
        spec_override: Option<&(String, String)>,
    ) -> Option<String> {
        // Only a name some class declares static (or as a localparam) can
        // match below.
        if !self.class_member_names().static_or_param.contains(prop) {
            return None;
        }
        let mut cur = Some(start_class.to_string());
        while let Some(entry) = cur {
            if let Some(cd) = self.module.classes.get(&entry) {
                if cd.static_properties.contains(prop)
                    // Class `localparam` constants are accessible as static class
                    // members even though they are stored in `param_defaults`.
                    || cd.param_defaults.iter().any(|(name, _)| name == prop)
                {
                    // A specialization's own class entry (`wrap_c<derived_c>`)
                    // shares its statics' keys with the declared class: the
                    // specialization signature tells them apart (§8.25).
                    let cname = self.class_origin(&entry).to_string();
                    // Per-specialization keying: when a `C#(params)::...` access
                    // is active, each specialization gets its own static cell.
                    // This applies to statics declared in the spec's base class
                    // AND inherited from parameterized ancestors (per IEEE 1800-2023 §8.25).
                    // Fall back to synthesizing a spec from a CONCRETE receiver
                    // (e.g. `ext1::ID()` where `ext1 extends base#(ext1)`) so any
                    // static reachable through such a subclass is keyed per
                    // specialization too — this is the generic home of the
                    // concrete-receiver path, so it applies uniformly to static
                    // calls, instance-inherited statics, and property reads.
                    let active_spec = spec_override
                        .or(self.current_spec.as_ref())
                        .cloned()
                        .or_else(|| self.derive_static_spec(start_class, &cname));
                    // An active specialization of an UNRELATED class (a
                    // bare `wc::cnt` read inside `other#(9)`) does not bind
                    // this access: the bare scope names `cname`'s default
                    // specialization, the cell `wc#()::cnt` uses. Keying
                    // it unspecialized split the storage. The caller's own
                    // specialization still wins when the lexical context
                    // is `cname` or a subclass of it (the §13.5 case
                    // below), as does an explicit override.
                    let active_spec = match active_spec {
                        Some((b, s))
                            if spec_override.is_none()
                                && b != cname
                                && self.class_is_parameterized(&cname)
                                && !self.class_extends(&self.spec_entry_cow(&b, &s), &cname)
                                && !self
                                    .class_context_stack
                                    .last()
                                    .and_then(|c| c.as_deref())
                                    .is_some_and(|ctx| self.class_is_a(ctx, &cname)) =>
                        {
                            self.derive_static_spec(start_class, &cname)
                                .or(Some((b, s)))
                        }
                        other => other,
                    };
                    // §8.25 / §13.5: the actuals of `D#(X)::m(cb)` are
                    // evaluated in the caller's scope, but the callee's
                    // specialization is already active. A static of the
                    // caller's own parameterized class (`cb` read inside
                    // `C#(int)`) keys by the caller's specialization, the
                    // innermost enclosing one of `cname`; keyed generically,
                    // the callee received null.
                    let active_spec = match active_spec {
                        Some((b, s))
                            if spec_override.is_none()
                                && b != cname
                                && self.class_is_parameterized(&cname)
                                && !self.class_extends(&self.spec_entry_cow(&b, &s), &cname)
                                && self
                                    .class_context_stack
                                    .last()
                                    .and_then(|c| c.as_deref())
                                    .is_some_and(|ctx| self.class_is_a(ctx, &cname)) =>
                        {
                            self.spec_scope_stack
                                .iter()
                                .rev()
                                .find(|(sb, ss)| {
                                    *sb == cname
                                        || self.class_extends(&self.spec_entry_cow(sb, ss), &cname)
                                })
                                .cloned()
                                .or(Some((b, s)))
                        }
                        other => other,
                    };
                    let key = match active_spec {
                        Some((base, sig))
                            if (base == cname
                                || self
                                    .class_extends(&self.spec_entry_cow(&base, &sig), &cname))
                                && self.class_is_parameterized(&cname) =>
                        {
                            // For inherited statics (cname != base), derive
                            // the DECLARING class's specialization from the
                            // leaf spec. This ensures that
                            // `callbacks#(T,CB)` and
                            // `callbacks#(T,base_callback)` — which both
                            // extend `typed_callbacks#(T)` — share the
                            // same `m_tw_cb_q` static cell.
                            if base == cname {
                                Self::spec_member_key(
                                    &cname,
                                    Some(self.canonicalize_spec_sig(&cname, sig.as_str()).as_str()),
                                    prop,
                                )
                            } else if let Some(ancestor_sig) =
                                self.ancestor_spec(base.as_str(), sig.as_str(), &cname)
                            {
                                Self::spec_member_key(
                                    &cname,
                                    Some(
                                        self.canonicalize_spec_sig(&cname, &ancestor_sig).as_str(),
                                    ),
                                    prop,
                                )
                            } else {
                                Self::spec_member_key(
                                    &base,
                                    Some(
                                        self.canonicalize_spec_sig(base.as_str(), sig.as_str())
                                            .as_str(),
                                    ),
                                    prop,
                                )
                            }
                        }
                        _ => Self::spec_member_key(&cname, None, prop),
                    };
                    // §8/§23.9: each instance of a module holds its own class
                    // declared there, so its statics are per instance.
                    if self.any_multi_modclass()
                        && let Some(inst) = self.modclass_static_inst(&cname)
                    {
                        return Some(Self::per_instance_static_key(&key, prop, &inst));
                    }
                    return Some(key);
                }
                // §8.14: the nearest declaration wins — an instance property
                // hides a same-named static or constant of an ancestor.
                if cd.properties.contains_key(prop) {
                    return None;
                }
                // §8.23: a NESTED class sees its lexically enclosing class's
                // statics — hop to the enclosing class when the extends
                // chain is exhausted.
                if cd.is_interface && !cd.implements.is_empty() {
                    for imp in cd.implements.iter() {
                        if let Some(k) = self.static_prop_key_inner(imp, prop, spec_override) {
                            return Some(k);
                        }
                    }
                }
                cur = cd.extends.clone().or_else(|| cd.enclosing.clone());
            } else {
                break;
            }
        }
        None
    }

    /// Phase 2: the interned specialization id for a concrete instance's spec
    /// `(base, sig)` (0 when unspecialized / unparameterized). Called at every
    /// plan / skip / fast-call lookup so a parameterized class's caches are keyed
    /// per specialization — two specializations of the same method never share a
    /// compiled plan. The common (non-parameterized) path always returns 0 and is
    /// Declaring module instance path for a module-scoped class instance
    /// (§23.8). Returns `None` when `cname` is not a non-top module-scoped
    /// class, or when multiple instances of `declaring_module` exist and the
    /// instance's creation/activation scope cannot disambiguate them.
    pub(super) fn module_class_instance_scope(&self, cname: &str, handle: usize) -> Option<String> {
        if !self.any_modclass() {
            return None;
        }
        let decl_module = self
            .module
            .classes
            .get(cname)
            .and_then(|cd| cd.declaring_module.as_deref())
            .filter(|m| *m != self.module.name)?;
        let creation = (handle != 0)
            .then(|| self.heap.get(handle).and_then(|o| o.as_ref()))
            .flatten()
            .map(|i| self.instance_relative_scope(i.creation_scope()))
            .unwrap_or_default();
        let mut only: Option<&str> = None;
        let mut count = 0usize;
        for inst in &self.module.instances {
            if inst.def_name != decl_module {
                continue;
            }
            let p = inst.path.as_str();
            if !creation.is_empty()
                && (creation == p
                    || creation
                        .strip_prefix(p)
                        .is_some_and(|r| r.starts_with('.')))
            {
                return Some(p.to_string());
            }
            only = Some(p);
            count += 1;
        }
        if count == 1 {
            return only.map(str::to_string);
        }
        if handle == 0 {
            return None;
        }
        let act = self.activation_scope.borrow().clone().unwrap_or_default();
        if !act.is_empty() {
            for inst in &self.module.instances {
                if inst.def_name == decl_module {
                    let p = inst.path.as_str();
                    if act == p
                        || act.strip_prefix(p).is_some_and(|r| r.starts_with('.'))
                    {
                        return Some(p.to_string());
                    }
                }
            }
        }
        None
    }

    /// untouched.
    pub(super) fn instance_spec_id(&mut self, handle: usize) -> u32 {
        let (spec, inst_class) = if handle != 0 {
            self.heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .map(|inst| (inst.spec().cloned(), Some(inst.class_name.clone())))
                .unwrap_or((None, None))
        } else {
            (self.current_spec.clone(), None)
        };
        let spec = spec.or_else(|| self.event_binding_spec(handle));
        let mod_scope = inst_class
            .as_deref()
            .and_then(|cn| self.module_class_instance_scope(cn, handle));
        let key = match (spec, mod_scope) {
            (None, None) => return 0,
            (Some(s), None) => s,
            (Some((base, sig)), Some(sc)) => (base, format!("{sig}@mod:{sc}")),
            (None, Some(sc)) => (String::new(), format!("@mod:{sc}")),
        };
        if let Some(&id) = self.compiled_spec_intern.get(&key) {
            return id;
        }
        let next = self.compiled_spec_intern.len() as u32 + 1; // 0 reserved
        self.compiled_spec_intern.insert(key, next);
        next
    }

    /// §8.25: derive the per-specialization signature of an ANCESTOR class
    /// reached through a CONCRETE subclass — e.g. `ext1::ID()` where
    /// `ext1 extends uvm_tlm_extension#(ext1)`. A static call like
    /// `ext1::ID()` carries no `#(spec)` and has no instance, so `current_spec`
    /// is None and inherited statics key the shared `Class::member` cell,
    /// colliding across sibling specializations (`ext1::ID()` and
    /// `ext2::ID()` returned the same singleton). Walk the receiver's extends
    /// chain rebinding each parent's type params from `extends_type_args` until
    /// `ancestor` is bound, and return its `(base, sig)` so the caller can seed
    /// `current_spec`. Mirrors the assoc-key carry loop.
    /// A method's type parameters belong to its declaring specialization,
    /// even when a parameterized receiver reuses the same parameter names.
    #[inline(never)]
    pub(super) fn inherited_method_spec(
        &self,
        handle: usize,
        declaring: &str,
    ) -> Option<(String, String)> {
        let origin = self.class_origin(declaring);
        if !self.class_is_parameterized(origin) {
            return None;
        }
        let inst = self.heap.get(handle)?.as_ref()?;
        if self.class_origin(&inst.class_name) == origin {
            return None;
        }
        if let Some((base, sig)) = inst.spec() {
            let inherited = self.ancestor_spec(base, sig, origin)?;
            return Some((
                origin.to_string(),
                self.canonicalize_spec_sig(origin, &inherited),
            ));
        }
        self.static_receiver_spec(&inst.class_name, origin)
    }

    pub(super) fn static_receiver_spec(
        &self,
        receiver: &str,
        ancestor: &str,
    ) -> Option<(String, String)> {
        self.static_receiver_spec_seeded(receiver, ancestor, std::collections::HashMap::new())
    }

    /// `static_receiver_spec` with the receiver's own parameter bindings
    /// already carried — a bare scope on a parameterized receiver
    /// (`D::cnt` where `D #(int W = 8) extends C #(W)`) binds the
    /// receiver's DEFAULT specialization, so its defaults seed the walk
    /// instead of leaking the parameter names into the ancestor signature.
    pub(super) fn static_receiver_spec_seeded(
        &self,
        receiver: &str,
        ancestor: &str,
        seed: std::collections::HashMap<String, String>,
    ) -> Option<(String, String)> {
        let mut carried: std::collections::HashMap<String, String> = seed;
        let mut cur: Option<&str> = Some(receiver);
        let mut level = 0;
        while let Some(cn) = cur {
            level += 1;
            if level > 64 {
                return None;
            }
            let cd = self.module.classes.get(cn)?;
            if cn == ancestor || self.class_origin(cn) == ancestor {
                let sig = self.rebind_class_sig(&cd, &carried);
                return Some((self.class_origin(cn).to_string(), sig));
            }
            // Move to the parent, rebinding its type params from this class's
            // extends type args.
            let parent: &str = cd.extends.as_deref()?;
            if let Some(pcd) = self.module.classes.get(parent) {
                let order: Vec<String> = if pcd.param_order.is_empty() {
                    (*pcd.type_param_names).clone()
                } else {
                    (*pcd.param_order).clone()
                };
                let mut next: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                // The parent's bindings in declaration order, as long as they
                // run unbroken: the scope a later default is evaluated in.
                let mut bound: Vec<String> = Vec::with_capacity(order.len());
                for (i, pname) in order.iter().enumerate() {
                    let v = if let Some(arg) = cd
                        .extends_type_args
                        .get(i)
                        .filter(|a| Self::spec_projection(a).is_none())
                    {
                        let a = arg.trim();
                        Some(
                            carried
                                .get(a)
                                .cloned()
                                .unwrap_or_else(|| self.carry_extends_text(cd, i, a, &carried)),
                        )
                    } else if let Some(arg) = cd.extends_type_args.get(i) {
                        // `BASE#[i]`: the argument of this class's binding of
                        // its base type parameter, else the parent's default.
                        Self::carry_extends_arg(arg, &|p| {
                            carried.get(p).cloned().or_else(|| {
                                cd.type_param_defaults
                                    .iter()
                                    .find(|(n, _)| n == p)
                                    .map(|(_, d)| d.clone())
                            })
                        })
                        .or_else(|| self.param_default_fragment(pcd, i, &bound))
                    } else {
                        // IEEE 1800-2023 §6.20.2: an extends clause that omits a
                        // parameter leaves it at its DECLARED DEFAULT, evaluated
                        // against the parameters before it (`int D = W*2`).
                        // Without this the parameter's bare NAME leaked into the
                        // specialization signature (`pbase#(T)`), and resolving
                        // `T` in that spec failed — a type parameter read as
                        // `logic`. That is the `class d extends pbase;` shape
                        // (`class base_test extends base_test_param;`), where the
                        // derived class silently lost every defaulted parameter.
                        self.param_default_fragment(pcd, i, &bound)
                    };
                    if let Some(v) = v {
                        if bound.len() == i {
                            bound.push(v.clone());
                        }
                        next.insert(pname.clone(), v);
                    }
                }
                carried = next;
            }
            cur = Some(parent);
        }
        None
    }

    /// Rebuild a class's specialization signature string from a binding map of
    /// its type/value parameter names to concrete leaves (declaration order).
    pub(super) fn rebind_class_sig(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        carried: &std::collections::HashMap<String, String>,
    ) -> String {
        let order: Vec<String> = if cd.param_order.is_empty() {
            (*cd.type_param_names).clone()
        } else {
            (*cd.param_order).clone()
        };
        let mut out: Vec<String> = Vec::with_capacity(order.len());
        for (i, p) in order.iter().enumerate() {
            if let Some(v) = carried.get(p) {
                out.push(v.clone());
                continue;
            }
            // A parameter the extends chain never supplied is using its
            // DECLARED DEFAULT (§6.20.2), evaluated against the parameters
            // before it — not the parameter's own bare name. The bare name
            // produced a spec key like `pbase#(T)` that no resolution could
            // bind, so a type parameter in the method body fell back to
            // `logic` and a dependent value default (`D = W*2`) read x.
            if let Some(d) = self
                .param_default_fragment(cd, i, &out)
                .or_else(|| {
                    // A cache without `param_order`: type defaults only.
                    cd.type_param_defaults
                        .iter()
                        .find(|(n, _)| n == p)
                        .map(|(_, d)| d.trim().to_string())
                })
                .filter(|d| !d.is_empty())
            {
                out.push(d);
                continue;
            }
            out.push(p.clone());
        }
        out.join(",")
    }

    /// §8.25 generic spec derivation for a member accessed from subclass
    /// `start_class` whose declaring class is `cname`. When no specialization is
    /// already active (`current_spec`/`spec_override`) and `start_class` is a
    /// CONCRETE subclass of a PARAMETERIZED `cname`, synthesize the declaring
    /// class's specialization from the receiver's `extends_type_args`. This is
    /// called from `static_prop_key_inner` so every static-member key — whether
    /// reached by a static call, an instance-inherited static, or a bare
    /// property read — is keyed per specialization regardless of the caller.
    pub(super) fn derive_static_spec(
        &self,
        start_class: &str,
        cname: &str,
    ) -> Option<(String, String)> {
        if !self.class_is_parameterized(cname) {
            return None;
        }
        if self.class_is_parameterized(start_class) {
            // A bare scope on the parameterized class itself (`db::exists`)
            // binds its default specialization — the same storage
            // `db#()::exists` and `db#(int)::exists` (the default spelled
            // out) use, never a separate unspecialized cell. A bare scope
            // on a parameterized SUBCLASS binds that subclass's default
            // specialization, mapped through its extends clause.
            if self.class_origin(start_class) == cname {
                return self
                    .default_spec_sig(cname)
                    .map(|sig| (cname.to_string(), sig));
            }
            if !self.class_extends(start_class, cname) {
                return None;
            }
            let seed = self.default_param_bindings(start_class)?;
            return self.static_receiver_spec_seeded(start_class, cname, seed);
        }
        if !self.class_extends(start_class, cname) {
            return None;
        }
        self.static_receiver_spec(start_class, cname)
    }

    /// The specialization signature of `class`'s DEFAULT specialization
    /// (every parameter at its declared default, exactly what
    /// `class#()::member` canonicalizes to), or `None` when the class is
    /// not parameterized or some parameter has no default — then no
    /// default specialization exists for a bare scope to bind.
    pub(super) fn default_spec_sig(&self, class: &str) -> Option<String> {
        let bindings = self.default_param_bindings(class)?;
        let _ = bindings;
        Some(self.canonicalize_spec_sig(class, ""))
    }

    /// Each header parameter of `class` bound to its declared default
    /// fragment, in declaration order; `None` when the class is not
    /// parameterized or a parameter has no default.
    pub(super) fn default_param_bindings(
        &self,
        class: &str,
    ) -> Option<std::collections::HashMap<String, String>> {
        if let Some(cached) = self
            .spec_sig_cache
            .borrow()
            .default_bindings
            .get(class)
            .cloned()
        {
            return cached;
        }
        let result = self.default_param_bindings_uncached(class);
        self.spec_sig_cache
            .borrow_mut()
            .default_bindings
            .insert(class.to_string(), result.clone());
        result
    }

    fn default_param_bindings_uncached(
        &self,
        class: &str,
    ) -> Option<std::collections::HashMap<String, String>> {
        let cd = self.module.classes.get(class)?;
        let order: &[String] = if cd.param_order.is_empty() {
            &cd.type_param_names
        } else {
            &cd.param_order
        };
        if order.is_empty() {
            return None;
        }
        let mut bound: Vec<String> = Vec::with_capacity(order.len());
        let mut out: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (i, pname) in order.iter().enumerate() {
            let has_default = cd.type_param_defaults.iter().any(|(n, _)| n == pname)
                || cd
                    .param_defaults
                    .iter()
                    .any(|(n, init)| n == pname && init.is_some());
            if !has_default {
                return None;
            }
            // A default that cannot be reduced to a fragment here keeps
            // its spelled form (earlier parameters substituted), which
            // canonicalization resolves the same way the explicit
            // spelling does. The parameter's own NAME is never a
            // fragment: it keyed the default specialization as `C#(W)`,
            // a cell no explicit specialization shares.
            let frag = self.param_default_fragment(cd, i, &bound).unwrap_or_else(|| {
                let spelled = cd
                    .param_defaults
                    .iter()
                    .find(|(n, _)| n == pname)
                    .and_then(|(_, init)| init.as_ref())
                    .and_then(|init| self.expr_to_spec_fragment(init));
                match spelled {
                    Some(mut text) => {
                        for (j, p) in order[..i.min(bound.len())].iter().enumerate() {
                            text = Self::replace_ident_token(&text, p, bound[j].trim());
                        }
                        text
                    }
                    None => pname.clone(),
                }
            });
            bound.push(frag.clone());
            out.insert(pname.clone(), frag);
        }
        Some(out)
    }

    /// Whether the active specialization is one of `class` or of a
    /// subclass of it — the accesses whose statics key by that
    /// specialization rather than by a bare scope's default.
    /// Whether the lexically enclosing class is `class` or a subclass of
    /// it — inside its own declaration a bare scope (or an unqualified
    /// static) is the CURRENT specialization (§8.25.1), even while a
    /// callee specialization is active for argument evaluation (§13.5:
    /// `registry#(cb_t)::add(cb)` inside `seq#(real)` reads
    /// `seq#(real)`'s `cb`, not the default specialization's).
    pub(super) fn lexical_context_is_a(&self, class: &str) -> bool {
        self.class_context_stack
            .last()
            .and_then(|c| c.as_deref())
            .is_some_and(|ctx| self.class_is_a(ctx, class))
    }

    /// §23.9: the class of the running method, if the constant `name` that it
    /// sees is one of a class without parameters. A call into such a class
    /// leaves the caller's specialization active, which can have its own
    /// `name`. None if the active specialization sees the same constant.
    pub(super) fn plain_constant_scope(&self, name: &str) -> Option<&str> {
        if !self.class_member_names().static_or_param.contains(name) {
            return None;
        }
        let declares = |cd: &crate::compiler::elaborate::ElaboratedClass| {
            cd.param_defaults.iter().any(|(n, _)| n == name)
                || (cd.array_properties.contains_key(name)
                    && cd.properties.get(name).is_some_and(|s| s.is_const)
                    && !cd.property_order.iter().any(|n| n == name))
        };
        let base = |cd: &crate::compiler::elaborate::ElaboratedClass| {
            cd.extends.as_deref().and_then(|b| self.get_class_def(b))
        };
        let scope = self.class_context_stack.last()?.as_deref()?;
        // The specialization of a class with parameters decides on its
        // constants, and on its base in `class G #(type T) extends T`.
        let mut own = self.get_class_def(scope)?;
        loop {
            if !own.param_order.is_empty() || !own.type_param_names.is_empty() {
                return None;
            }
            if declares(own) {
                break;
            }
            own = base(own)?;
        }
        let mut active = self
            .current_spec
            .as_ref()
            .and_then(|(class, _)| self.get_class_def(class));
        while let Some(cd) = active.filter(|cd| !declares(cd)) {
            active = base(cd);
        }
        active.is_none_or(|cd| cd.name != own.name).then_some(scope)
    }

    pub(super) fn current_spec_relates_to(&self, class: &str) -> bool {
        self.current_spec.as_ref().is_some_and(|(b, s)| {
            // §8.25. A virtual-interface property can give the active
            // specialization its own elaborated class entry.
            b == class || (self.class_origin(class) == b && class == format!("{b}<{s}>"))
                || self.class_extends(&self.spec_entry_cow(b, s), class)
        })
    }

    /// Run the per-specialization static initializers for the
    /// specialization a bare `class::member` access binds: the active one
    /// when it relates to `class`, else `class`'s default specialization.
    /// Without this, a first bare access (`db::q.size()`) read a
    /// collection store that was never created while `db#(int)::q` held
    /// the initializer's contents.
    pub(super) fn ensure_bare_scope_statics(&mut self, class: &str) {
        if self.lexical_context_is_a(class) {
            // The current specialization's statics, which may be the
            // caller's on the scope stack while a callee spec is active.
            let spec = self
                .current_spec
                .clone()
                .filter(|(b, s)| {
                    b == class || self.class_extends(&self.spec_entry_cow(b, s), class)
                })
                .or_else(|| {
                    self.spec_scope_stack
                        .iter()
                        .rev()
                        .find(|(b, s)| {
                            b == class
                                || self.class_extends(&self.spec_entry_cow(b, s), class)
                        })
                        .cloned()
                });
            if let Some((b, s)) = spec {
                self.ensure_spec_statics(&b, &s);
            }
            return;
        }
        if let Some((b, s)) = self.current_spec.clone()
            && (b == class || self.class_extends(&self.spec_entry_cow(&b, &s), class))
        {
            self.ensure_spec_statics(&b, &s);
            return;
        }
        if let Some(sig) = self.default_spec_sig(class) {
            self.ensure_spec_statics(class, &sig);
        }
    }

    /// Bind the default specialization of `class` as the active one for a
    /// bare-scope access (`db::exists(...)`, `db::cnt`) when no relating
    /// specialization is active, so the access shares storage with
    /// `db#()::`/`db#(int)::` and a static method body sees the default
    /// type/value parameters. Returns the saved specialization to pass to
    /// `restore_bare_scope_spec`, or `None` when nothing was bound (a
    /// relating specialization is active — inside `C#(32)`, `C::member`
    /// is the current specialization, §8.25.1 — or the class has no
    /// default specialization).
    pub(super) fn bind_bare_scope_spec(
        &mut self,
        class: &str,
    ) -> Option<Option<(String, String)>> {
        if self.current_spec_relates_to(class) || self.lexical_context_is_a(class) {
            return None;
        }
        let sig = self.default_spec_sig(class)?;
        self.ensure_spec_statics(class, &sig);
        let saved = self.current_spec.replace((class.to_string(), sig));
        if let Some(cs) = &saved {
            self.spec_scope_stack.push(cs.clone());
        }
        Some(saved)
    }

    pub(super) fn restore_bare_scope_spec(&mut self, saved: Option<Option<(String, String)>>) {
        if let Some(saved) = saved {
            if saved.is_some() {
                self.spec_scope_stack.pop();
            }
            self.current_spec = saved;
        }
    }

    /// Resolve a CLASS-SCOPED constant `ClassName::member` — an enum literal
    /// of a `typedef enum` declared in `ClassName` or an ancestor, or a static
    /// property. SystemVerilog scopes enum literals to their declaring class,
    /// so `Base::STARTED` (where `STARTED` is a member of an enum typedef in
    /// `Base`) yields the literal's value. The parser represents such a scoped
    /// name — inside a method body — as `MemberAccess(Ident([ClassName]), member)`;
    /// without this resolution the class name is treated as a runtime object
    /// (it has none) and the access reads 0. Enum typedefs are hoisted globally
    /// by `hoist_class_local_typedefs`, so we walk the inheritance chain's
    /// `typedef_targets` and look each enum's members up in
    /// `module.enum_members`.
    /// Value of an enum member declared by `start_class` or one of its
    /// ancestors, or None when the class chain declares no such member. This
    /// is the CLASS-SCOPED half of `class_scoped_const`, split out so a BARE
    /// reference inside a class body can consult its own scope before the
    /// flat design-wide map (§6.19).
    /// Whether a type declares an anonymous enum (§6.19), directly or
    /// inside a struct member's type.
    pub(super) fn dt_has_anon_enum(dt: &DataType) -> bool {
        match dt {
            DataType::Enum(_) => true,
            DataType::Struct(su) => su.members.iter().any(|m| Self::dt_has_anon_enum(&m.data_type)),
            _ => false,
        }
    }

    /// §6.19/§8.25: the constant scope an anonymous enum declared in
    /// class `cd` is evaluated in — the design table overlaid with the
    /// class chain's value-parameter defaults and body
    /// `parameter`/`localparam` values (ancestors first). Evaluating
    /// against the design table alone collapsed a base sized by a class
    /// parameter (`enum logic [W-1:0] {LOW = K, HIGH}` in
    /// `class cfg #(int W = 8); localparam int K = 5;`) to 1 bit and
    /// seeded `LOW` from an unbound `K` as 0, so `HIGH` read 1 not 6.
    /// This is the default specialization's scope; a non-default
    /// specialization's member VALUES that depend on its arguments are
    /// resolved through the instance paths, not this table.
    pub(super) fn class_enum_const_scope_in<'a>(
        module: &'a crate::compiler::elaborate::ElaboratedModule,
        cd: &crate::compiler::elaborate::ElaboratedClass,
    ) -> std::borrow::Cow<'a, HashMap<String, Value>> {
        let mut chain: Vec<&crate::compiler::elaborate::ElaboratedClass> = Vec::new();
        let mut cur: Option<&crate::compiler::elaborate::ElaboratedClass> = Some(cd);
        let mut seen: HashSet<&str> = HashSet::default();
        while let Some(c) = cur {
            if !seen.insert(c.name.as_str()) || chain.len() >= 64 {
                break;
            }
            chain.push(c);
            cur = c.extends.as_deref().and_then(|e| module.classes.get(e).map(|a| a.as_ref()));
        }
        if let Some(enc) = cd.enclosing.as_deref().and_then(|e| module.classes.get(e)) {
            if !seen.contains(enc.name.as_str()) {
                chain.push(enc.as_ref());
            }
        }
        if chain.iter().all(|c| c.param_defaults.is_empty()) {
            return std::borrow::Cow::Borrowed(&module.parameters);
        }
        let mut scope = module.parameters.clone();
        for c in chain.iter().rev() {
            for (name, init) in c.param_defaults.iter() {
                if let Some(init) = init {
                    let v = super::elaborate::eval_const_expr_val_env(init, &scope);
                    // A default that cannot fold here (a type-parameter
                    // `$bits(T)`, an unbound name) must not clobber a
                    // value the design table already resolved.
                    if v.has_xz() && scope.get(name).is_some_and(|old| !old.has_xz()) {
                        continue;
                    }
                    scope.insert(name.clone(), v);
                }
            }
        }
        std::borrow::Cow::Owned(scope)
    }

    pub(super) fn class_enum_const_scope<'a>(
        &'a self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
    ) -> std::borrow::Cow<'a, HashMap<String, Value>> {
        Self::class_enum_const_scope_in(&self.module, cd)
    }

    /// Owned form of [`Self::class_enum_const_scope`] for callers that
    /// must mutate another `module` field (domain registration) while
    /// the scope is live: `None` when the scope IS the design table
    /// (no class-chain parameters), so the caller borrows
    /// `module.parameters` directly instead of deep-cloning the whole
    /// table on every `randomize()` via `Cow::into_owned`.
    pub(super) fn class_enum_const_scope_owned(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
    ) -> Option<HashMap<String, Value>> {
        Self::class_enum_const_scope_owned_in(&self.module, cd)
    }

    pub(super) fn class_enum_const_scope_owned_in(
        module: &crate::compiler::elaborate::ElaboratedModule,
        cd: &crate::compiler::elaborate::ElaboratedClass,
    ) -> Option<HashMap<String, Value>> {
        match Self::class_enum_const_scope_in(module, cd) {
            std::borrow::Cow::Borrowed(_) => None,
            std::borrow::Cow::Owned(scope) => Some(scope),
        }
    }

    /// §6.19/§8.23: members of every anonymous enum `cd` declares as a
    /// property type, a parameter/localparam type, or inside a
    /// `typedef struct` member — all class-scope constants. Scanning
    /// only `property_types` missed the parameter form
    /// (`localparam enum {LA, LB} LP`) and the typedef-struct form, so
    /// those members fell back to the flat design-wide bare table,
    /// where another class's same-named member silently won.
    pub(super) fn property_enum_members(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
    ) -> Vec<(String, Value)> {
        fn collect(
            sim: &Simulator,
            dt: &DataType,
            scope: &HashMap<String, Value>,
            out: &mut Vec<(String, Value)>,
        ) {
            match dt {
                DataType::Enum(et) => {
                    let w = super::elaborate::resolve_type_width(
                        dt,
                        Some(scope),
                        Some(&sim.module.typedefs),
                    )
                    .max(1);
                    let signed =
                        super::elaborate::is_type_signed_resolved(dt, &sim.module.typedef_types);
                    out.extend(
                        super::elaborate::enum_members_values(et, w, signed, scope)
                            .into_iter()
                            .map(|(n, _, v)| (n, v)),
                    );
                }
                DataType::Struct(su) => {
                    for m in &su.members {
                        collect(sim, &m.data_type, scope, out);
                    }
                }
                _ => {}
            }
        }
        let dts: Vec<&DataType> = cd
            .property_types
            .values()
            .chain(cd.param_types.values())
            .chain(
                cd.typedef_targets
                    .values()
                    .filter(|dt| matches!(dt, DataType::Struct(_))),
            )
            .filter(|dt| Self::dt_has_anon_enum(dt))
            .collect();
        if dts.is_empty() {
            return Vec::new();
        }
        let scope = self.class_enum_const_scope(cd);
        let mut out = Vec::new();
        for dt in dts {
            collect(self, dt, &scope, &mut out);
        }
        out
    }

    fn property_enum_member(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        member: &str,
    ) -> Option<Value> {
        self.property_enum_members(cd)
            .into_iter()
            .find(|(n, _)| n == member)
            .map(|(_, v)| v)
    }

    pub(super) fn class_enum_member(&self, start_class: &str, member: &str) -> Option<Value> {
        let mut cur: Option<&str> = Some(start_class);
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn.to_string()) {
                break;
            }
            let cd = self.module.classes.get(cn)?;
            // A nearer static/property parameter hides an ancestor's enum
            // literal. Let the ordinary class-static lookup resolve it.
            if cd.static_properties.contains(member)
                || cd.param_defaults.iter().any(|(name, _)| name == member)
            {
                return None;
            }
            for (td_name, dt) in cd.typedef_targets.iter() {
                if !matches!(dt, DataType::Enum(_)) {
                    continue;
                }
                if let Some(members) = self.module.enum_members.get(td_name) {
                    if let Some((_, val)) = members.iter().find(|(n, _)| n == member) {
                        let w = self
                            .module
                            .typedefs
                            .get(td_name)
                            .copied()
                            .unwrap_or(32)
                            .max(1);
                        // §6.19 wide base: `enum_members` stores u64 and
                        // truncates past 64 bits — recompute the full value
                        // from the class's own enum AST (rare width, cold).
                        if w > 64 {
                            if let DataType::Enum(et) = dt {
                                if let Some(v) = super::elaborate::wide_enum_value_map(
                                    et,
                                    w,
                                    &self.module.parameters,
                                )
                                .get(member)
                                {
                                    return Some(v.clone());
                                }
                            }
                        }
                        return Some(Value::from_u64(*val, w));
                    }
                }
            }
            if let Some(v) = self.property_enum_member(cd, member) {
                return Some(v);
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §20.6.2: the bits of a multi-dimensional unpacked array `name`
    /// (element bits × every dimension's size), from the 2-D / N-D tables.
    pub(super) fn unpacked_nd_bits(&self, name: &str) -> Option<u64> {
        if let Some(((a0, a1), (b0, b1), ew)) = self.array_2d_opt(name) {
            let n = ((a1 - a0).unsigned_abs() + 1) * ((b1 - b0).unsigned_abs() + 1);
            return Some(n * ew as u64);
        }
        let (shape, ew) = self.array_nd_opt(name)?;
        let n: u64 = shape
            .iter()
            .map(|(l, h)| (h - l).unsigned_abs() + 1)
            .product();
        Some(n * ew as u64)
    }

    /// Value of `pkg::MEMBER` for an enum member declared by package `pkg`
    /// (§26.3), or None when `pkg` names no package or declares no such member.
    ///
    /// Enum members are also registered design-wide under their bare name, and
    /// the qualified form used to be answered by discarding the scope and
    /// looking the leaf up flat. That is wrong in both directions: a local
    /// declaration legally shadowing the bare name captured the qualified
    /// reference too, and inside a function body — where the elaborator leaves
    /// the reference as a `MemberAccess` rather than collapsing it to a
    /// two-segment `Ident` — there is no leaf fallback at all, so the read
    /// returned 0. Consulting the package's own member list fixes both.
    pub(super) fn package_enum_member(&self, pkg: &str, member: &str) -> Option<Value> {
        let (val, width) = *self.module.package_enum_members.get(pkg)?.get(member)?;
        // §6.19: the table stores u64 and no sign; elaboration parks the
        // typed Value under the qualified spelling in `parameters`.
        let typed = self.module.parameters.get(&format!("{}::{}", pkg, member));
        Some(match typed {
            Some(v) if width > 64 || v.width == width => v.clone(),
            _ => Value::from_u64(val, width.max(1)),
        })
    }

    pub(super) fn class_scoped_const(&mut self, start_class: &str, member: &str) -> Option<Value> {
        if let Some(v) = self.class_scoped_enum_literal(start_class, member) {
            return Some(v);
        }
        // §8.25: a parameter of the active specialization of this class.
        if let Some(v) = self.active_spec_param_value(start_class, member) {
            return Some(v);
        }
        // Static property / localparam fallback.
        let mut chain_classes: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut cur: Option<&str> = Some(start_class);
        while let Some(cn) = cur {
            if seen.contains(&cn.to_string()) {
                break;
            }
            seen.push(cn.to_string());
            chain_classes.push(cn.to_string());
            let cd = self.module.classes.get(cn);
            // §8.26.5: an interface class's extra `extends` bases (and any
            // directly implemented interfaces) contribute their constants to
            // its scope, just as its first base does.
            if let Some(cd) = cd
                && cd.is_interface
            {
                for imp in cd.implements.iter() {
                    if !seen.contains(imp) {
                        chain_classes.push(imp.clone());
                        seen.push(imp.clone());
                        // Their first-base extends chain is folded in too.
                        if let Some(e) = self
                            .module
                            .classes
                            .get(imp)
                            .and_then(|d| d.extends.clone())
                        {
                            if !seen.contains(&e) {
                                chain_classes.push(e.clone());
                                seen.push(e);
                            }
                        }
                    }
                }
            }
            cur = cd.and_then(|d| d.extends.as_deref());
        }
        for cn in &chain_classes {
            if let Some(v) = self.class_static_get(cn, member) {
                return Some(v);
            }
        }
        None
    }

    /// The enum literal `member` of the nearest class on `start_class`'s
    /// chain that declares one — the first step of `class_scoped_const`.
    pub(super) fn class_scoped_enum_literal(
        &self,
        start_class: &str,
        member: &str,
    ) -> Option<Value> {
        let mut cur: Option<&str> = Some(start_class);
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            let Some(cd) = self.module.classes.get(cn).filter(|_| guard < 64) else {
                break;
            };
            for (td_name, dt) in cd.typedef_targets.iter() {
                let DataType::Enum(et) = dt else {
                    continue;
                };
                let qual_td = format!("{}::{}", cn, td_name);
                if let Some(members) = self.module.enum_members.get(&qual_td)
                    && let Some((_, val)) = members.iter().find(|(n, _)| n == member)
                {
                    if let Some(pv) = self.module.parameters.get(&format!("{}::{}", cn, member)) {
                        return Some(pv.clone());
                    }
                    let w = self
                        .module
                        .typedefs
                        .get(&qual_td)
                        .or_else(|| self.module.typedefs.get(td_name))
                        .copied()
                        .unwrap_or(32)
                        .max(1);
                    let mut v = Value::from_u64(*val, w);
                    v.is_signed =
                        super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types);
                    return Some(v);
                }
                // §6.19/§8.25: a class-local typedef enum may size/seed
                // from the class's own parameters/localparams.
                let scope = self.class_enum_const_scope(cd);
                let w = super::elaborate::resolve_type_width(
                    dt,
                    Some(&scope),
                    Some(&self.module.typedefs),
                )
                .max(1);
                let signed =
                    super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types);
                if let Some((_, _, v)) =
                    super::elaborate::enum_members_values(et, w, signed, &scope)
                        .into_iter()
                        .find(|(n, _, _)| n == member)
                {
                    return Some(v);
                }
            }
            if let Some(v) = self.property_enum_member(cd, member) {
                return Some(v);
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §8.3.2/§6.20.2 (issue #388): resolve a WHOLE-COLLECTION reference to a
    /// class-scope ARRAY constant — `pkg::Cls::T`, `Cls::T` from a foreign
    /// class, or bare `T` inside a method of the declaring class — for the
    /// `$size` / `inside` / `foreach` / whole-array-copy contexts. The
    /// element-read arm (`class_param_array_element`) handles one index at a
    /// time; these contexts need the bounds and an element source up front.
    /// Returns None when `expr` does not name such a constant.
    pub(super) fn resolve_class_scope_array_const(
        &mut self,
        expr: &Expression,
    ) -> Option<ClassScopeArrayConst> {
        let mut expr = expr;
        while let ExprKind::Paren(inner) = &expr.kind {
            expr = inner;
        }
        let Some(leaf) = Self::receiver_prop_name(expr) else {
            return None;
        };
        if !self.class_member_names().constant_arrays.contains(leaf) {
            // Qualified package arrays also use this path inside methods.
            // Ordinary literals, ranges, and bare scalar names return here.
            let ExprKind::MemberAccess(_bx_member_access4) = &expr.kind else {
                return None;
            };
        }
        // Peel a `C#(args)` wrapper first, exactly as the element-read arm
        // does, so a qualified `C#(..)::TBL` binds the specialization's cell.
        let (spec, stripped) = if Self::expr_has_specialization(expr) {
            let saved = self.current_spec.clone();
            let sp = self.resolve_call_spec_params(Self::extract_call_spec(expr), &saved);
            if let Some((ref b, ref s)) = sp {
                self.ensure_spec_statics(b, s);
            }
            (sp, Self::strip_spec_shape(expr))
        } else {
            (None, expr.clone())
        };
        let segs = Self::flatten_member_path(&stripped)?;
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
            // Bare `T`: the enclosing specialization (a method of the
            // specialization set it) or class context names the scope. A
            // bare name that resolves to a module-scope array or signal is
            // not class-scope — leave it to the ordinary arms. §23.9: a
            // method local or formal of the same name shadows the class
            // constant (the element arm applies the same rule), so `$size`,
            // `foreach` and a whole-array copy read the local.
            if self.has_array_entry(&leaf) || self.signal_name_to_id.contains_key(&leaf)
            {
                return None;
            }
            if self.dyn_name_lookup(&leaf).is_some()
                || self.local_stack.last().is_some_and(|f| {
                    f.contains_key(&leaf) || f.contains_key(&format!("\u{1}array_formal:{leaf}"))
                })
            {
                return None;
            }
            if let Some((b, s)) = self.current_spec.clone() {
                start = Some((b, Some(s)));
            } else if let Some(cls) = self.class_context_stack.last().cloned().flatten() {
                start = Some((cls, None));
            }
        }
        // §6.20.2/§26.3 (issue #388): a PACKAGE-scope array localparam —
        // `pkg::T`. Inside a class-method body that spelling parses as
        // MemberAccess, so the flat-Ident arms (`array_operand_name`, the
        // Ident/Ident fixed-to-fixed copy) never see it and the whole-array
        // contexts collapsed to zero. The shape row and per-element signals
        // live under the qualified name `pkg::T` exactly like a module
        // array, so mirror the static-fixed element source.
        if start.is_none() && n >= 2 && self.module.packages.contains(&segs[0]) {
            let joined = segs.join("::");
            if !self.has_dynamic_array(&joined) {
                if let Some((lo, hi, _)) = self.array_bounds_opt(&joined) {
                    // Declared order for `$left`/`$right`/`$increment` and the
                    // `foreach` visit order: the `arrays` row is normalized,
                    // so a descending `[5:4]` package array would otherwise
                    // report its bounds flipped.
                    let (left, right) = self
                        .module
                        .unpacked_decl_dims
                        .get(&joined)
                        .and_then(|d| d.first())
                        .copied()
                        .unwrap_or((lo, hi));
                    return Some(ClassScopeArrayConst {
                        key: joined,
                        lo,
                        hi,
                        left,
                        right,
                        param_cell: false,
                    });
                }
            }
        }
        let (start_class, resolved_sig) = start?;
        // The active spec: the peeled `#(...)` wrapper wins; else the
        // arguments a typedef of a specialization carries (§8.25,
        // `typedef C#(5) Alias; Alias::T` — the element arm keeps them the
        // same way); else the enclosing one when it denotes the same class.
        let spec = spec
            .or_else(|| resolved_sig.map(|s| (start_class.clone(), s)))
            .or_else(|| self.current_spec.clone().filter(|(b, _)| *b == start_class))
            // `typedef C #() Alias;`: the default specialization.
            .or_else(|| {
                self.class_is_parameterized(&start_class).then(|| {
                    let sig = self.canonicalize_spec_sig(&start_class, "");
                    (start_class.clone(), sig)
                })
            });
        // Walk the chain for the DECLARING class.
        let mut cur: Option<String> = Some(start_class.clone());
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let (param_arr, static_fixed, extends, reg_name) = {
                let Some(cd) = self.module.classes.get(&cn) else {
                    return None;
                };
                (
                    cd.array_properties.contains_key(&leaf)
                        && (cd.properties.get(&leaf).is_some_and(|s| s.is_const)
                            || cd.param_order.iter().any(|p| *p == leaf)),
                    cd.static_fixed_arrays.iter().any(|(nm, ..)| *nm == leaf),
                    cd.extends.clone(),
                    cd.name.clone(),
                )
            };
            if param_arr {
                let key = self.materialize_class_param_array(&cn, &leaf, spec.as_ref())?;
                let (lo, hi, descending) = self
                    .class_param_arrays
                    .get(&key)
                    .map(|arr| (arr.lo, arr.hi, arr.descending))
                    .unwrap_or((0, -1, false));
                // The materialized cell has this specialization's bounds;
                // the declaration metadata can still carry default parameters.
                let (left, right) = if descending { (hi, lo) } else { (lo, hi) };
                return Some(ClassScopeArrayConst {
                    key,
                    lo,
                    hi,
                    left,
                    right,
                    param_cell: true,
                });
            }
            if static_fixed {
                // Static fixed-array property: per-element signals
                // `Cls::name[i]`, shape row in `module.arrays` under
                // `Cls::name` — the class's REGISTERED name. For a class
                // declared inside a package the `classes` map key is
                // package-qualified (`pkg::Cls`) while the shared store
                // (see the registration in compilation.rs) is keyed by the
                // bare `cd.name`, so building the key from `cn` would miss.
                // §8.25: each specialization has its own store. A bare name
                // in a method is the store its elements use.
                let key = if self.class_is_parameterized(&cn) {
                    if let Some((base, sig)) = &spec {
                        self.ensure_spec_statics(base, sig);
                    }
                    (n == 1)
                        .then(|| self.instance_assoc_member(&leaf))
                        .flatten()
                        .or_else(|| {
                            self.static_fixed_key_in_spec(&start_class, &leaf, spec.as_ref())
                        })?
                } else {
                    format!("{}::{}", reg_name, leaf)
                };
                let (lo, hi) = self.array_bounds_opt(&key).map(|(lo, hi, _)| (lo, hi))?;
                let (left, right) = self
                    .module
                    .unpacked_decl_dims
                    .get(&key)
                    .and_then(|d| d.first())
                    .copied()
                    .unwrap_or((lo, hi));
                return Some(ClassScopeArrayConst {
                    key,
                    lo,
                    hi,
                    left,
                    right,
                    param_cell: false,
                });
            }
            cur = extends;
        }
        None
    }

    /// One element of a resolved class-scope array constant (issue #388):
    /// the materialized `class_param_arrays` cell for a param/localparam
    /// constant, the per-element signal for a static fixed-array property.
    /// None when the index is out of range or the cell is missing.
    pub(super) fn class_scope_array_const_elem(
        &self,
        c: &ClassScopeArrayConst,
        idx: i64,
    ) -> Option<Value> {
        if idx < c.lo || idx > c.hi {
            return None;
        }
        if c.param_cell {
            self.class_param_arrays
                .get(&c.key)
                .and_then(|arr| arr.elems.get((idx - c.lo) as usize).cloned())
        } else {
            self.get_signal_value_by_name(&format!("{}[{}]", c.key, idx))
        }
    }

    /// Read a static class property, lazily seeding its shared cell from
    /// the declaring class's initial value on first access.
    /// For a class that is NOT parameterized itself, the specialization of
    /// its nearest parameterized ancestor it extends (`class d extends
    /// base #(int, 3);` gives `(base, "int,3,6")`): the scope its inherited
    /// parameters take their values from. None for a parameterized class or
    /// a chain without parameters.
    pub(super) fn inherited_param_spec(&self, class_name: &str) -> Option<(String, String)> {
        if self.class_is_parameterized(class_name) {
            return None;
        }
        let mut cur = self.get_class_def(class_name)?.extends.as_deref();
        let mut guard = 0;
        while let Some(anc) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            if self.class_is_parameterized(anc) {
                return self.static_receiver_spec(class_name, anc);
            }
            cur = self.get_class_def(anc)?.extends.as_deref();
        }
        None
    }

    fn iface_or_base_spec_for(&self, start_class: &str, target: &str) -> Option<String> {
        let mut cur = start_class.to_string();
        for _ in 0..32 {
            let cd = self.module.classes.get(&cur)?;
            if let Some(ext) = &cd.extends {
                if ext == target && !cd.extends_type_args.is_empty() {
                    return Some(cd.extends_type_args.join(","));
                }
            }
            if cd.is_interface
                && let Some((_, pvs)) = cd.implements_param_values.iter().find(|(n, _)| n == target)
                && !pvs.is_empty()
            {
                let frags: Vec<String> = pvs
                    .iter()
                    .filter_map(|pv| match pv {
                        crate::ast::decl::ParamValue::Expr(e) => self.expr_to_spec_fragment(e),
                        crate::ast::decl::ParamValue::Type(dt) => {
                            super::elaborate::data_type_to_spec_fragment(dt)
                        }
                    })
                    .collect();
                if !frags.is_empty() {
                    return Some(frags.join(","));
                }
            }
            cur = cd.extends.clone()?;
        }
        None
    }

    pub(super) fn class_static_get(&mut self, start_class: &str, prop: &str) -> Option<Value> {
        // A bare-scope read (`db::cnt`) binds the default specialization
        // (see `bind_bare_scope_spec`): same cell as `db#()::cnt`, with
        // its initializers run.
        let saved = self.bind_bare_scope_spec(start_class);
        let v = self.class_static_get_inner(start_class, prop);
        self.restore_bare_scope_spec(saved);
        v
    }

    fn class_static_get_inner(&mut self, start_class: &str, prop: &str) -> Option<Value> {
        let key = self.static_prop_key(start_class, prop)?;
        if self.sva_sample_depth > 0 && let Some(v) = self.sva_static_before.get(&key) {
            return Some(v.clone());
        }
        if !self.class_statics.contains_key(&key) {
            // Key head is `DeclClass` or `DeclClass#spec`; strip the spec
            // suffix to find the class whose initial value seeds the cell.
            // The class name itself may be qualified (`pkg::C`, a class
            // whose name another package also declares, §26.3).
            let head = key
                .strip_suffix(prop)
                .and_then(|h| h.strip_suffix("::"))
                .unwrap_or(&key);
            let decl_class = head.split('#').next().unwrap_or(head);
            // Collect the initial value: first try `properties` (static
            // class members), then `param_defaults` (class localparam
            // constants, e.g. `localparam string prefix = "..."`).
            // We must extract any expression clone before eval_expr to
            // avoid borrowing self.module and self simultaneously.
            let init_val: Option<Value> = {
                let (sig_val, init_expr, pd_expr): (
                    Option<Value>,
                    Option<Expression>,
                    Option<Expression>,
                ) = match self.module.classes.get(decl_class) {
                    Some(cd) => (
                        cd.properties.get(prop).map(|sig| sig.value.to_value()),
                        cd.property_inits
                            .iter()
                            .find(|(p, _)| p.as_str() == prop)
                            .map(|(_, e)| e.clone()),
                        cd.param_defaults
                            .iter()
                            .find(|(name, _)| name == prop)
                            .and_then(|(_, e)| e.clone()),
                    ),
                    None => (None, None, None),
                };
                // §8.25: a parameter or localparam of the ACTIVE
                // specialization (`vp#(5)::W` with `W = N * 2`, read by a
                // compiled static method, or `prm#(4)::N` read from a module)
                // takes that specialization's value; its per-spec cell must
                // not be seeded from the elaborated default. A body
                // localparam's initializer is evaluated in its class's scope.
                let spec_param = if pd_expr.is_some()
                    && self
                        .current_spec
                        .as_ref()
                        .is_some_and(|(b, _)| self.class_origin(b) == decl_class)
                {
                    self.class_context_stack.push(Some(decl_class.to_string()));
                    self.this_stack.push(None);
                    let v = self.resolve_value_param_in_current(prop);
                    self.this_stack.pop();
                    self.class_context_stack.pop();
                    v
                } else if pd_expr.is_some()
                    && let Some((b, sig)) = self.current_spec.clone()
                    && let origin = self.class_origin(&b)
                    && origin != decl_class
                    && self.class_is_a(&origin, decl_class)
                    && let Some(asig) = self.ancestor_spec(&origin, &sig, decl_class)
                {
                    // §8.25 / §8.13: a constant declared by an ANCESTOR of
                    // the active specialization (`Derived#(10)::LP` with
                    // `LP = P + 1` in `Base`, reached through `extends
                    // Base#(Q)`) is evaluated in the ancestor's own
                    // specialization, mapped through the extends arguments;
                    // the elaborated default (`Base`'s `P = 42`) is not it.
                    let saved = std::mem::replace(
                        &mut self.current_spec,
                        Some((decl_class.to_string(), asig)),
                    );
                    self.class_context_stack.push(Some(decl_class.to_string()));
                    self.this_stack.push(None);
                    let v = self.resolve_value_param_in_current(prop);
                    self.this_stack.pop();
                    self.class_context_stack.pop();
                    self.current_spec = saved;
                    v
                } else if pd_expr.is_some()
                    && start_class != decl_class
                    && self.current_spec.is_none()
                    && let Some(asig) = self.iface_or_base_spec_for(start_class, decl_class)
                {
                    let csig = self.canonicalize_spec_sig(decl_class, &asig);
                    let saved = std::mem::replace(
                        &mut self.current_spec,
                        Some((decl_class.to_string(), csig)),
                    );
                    self.class_context_stack.push(Some(decl_class.to_string()));
                    self.this_stack.push(None);
                    let v = self.resolve_value_param_in_current(prop);
                    self.this_stack.pop();
                    self.class_context_stack.pop();
                    self.current_spec = saved;
                    v
                } else {
                    None
                };
                if spec_param.is_some() {
                    spec_param
                } else if sig_val.is_some() {
                    // §8.25: a parameterized class's static initializer may
                    // reference the class's VALUE parameters (`const static
                    // string type_name = Tname;` — every uvm_object_registry).
                    // The elaboration-time `sig.value` was computed with NO
                    // active specialization, so for such classes it holds the
                    // unresolved default (a blank string) — and every
                    // registry then registered under the same blank name,
                    // corrupting the factory's by-name table. Re-evaluate the
                    // initializer HERE, where the key derivation has already
                    // established the active spec context.
                    if let Some(e) = init_expr {
                        // Cycle-breaker: seed the cell with the elaborated
                        // value BEFORE evaluating — an initializer chain that
                        // reads back through this static (UVM's registries
                        // reference each other during uvm_pkg init) would
                        // otherwise recurse without a base case.
                        self.class_statics
                            .insert(key.clone(), sig_val.clone().unwrap());
                        self.class_context_stack.push(Some(decl_class.to_string()));
                        self.this_stack.push(None);
                        let v = self.eval_expr(&e);
                        self.this_stack.pop();
                        self.class_context_stack.pop();
                        Some(v)
                    } else if let Some((pd, spec)) = pd_expr
                        .clone()
                        .filter(|e| {
                            !matches!(e.kind, ExprKind::Number(_) | ExprKind::StringLiteral(_))
                        })
                        .and_then(|pd| Some((pd, self.inherited_param_spec(decl_class)?)))
                    {
                        // §6.20.2: a class-body localparam of a class that is
                        // not parameterized itself but inherits parameters
                        // (`class d extends base #(int, 3); localparam int L =
                        // D + 1;`) was elaborated without the inherited
                        // values in scope. Evaluate it with the base
                        // specialization this class extends active.
                        self.class_statics
                            .insert(key.clone(), sig_val.clone().unwrap());
                        let saved_spec = std::mem::replace(&mut self.current_spec, Some(spec));
                        let frame = self.take_pooled_frame();
                        self.class_context_stack.push(Some(decl_class.to_string()));
                        self.this_stack.push(None);
                        self.push_local_frame(frame);
                        let v = self.eval_expr(&pd);
                        self.pop_local_frame();
                        self.this_stack.pop();
                        self.class_context_stack.pop();
                        self.current_spec = saved_spec;
                        Some(v)
                    } else if pd_expr
                        .as_ref()
                        .is_some_and(|e| matches!(e.kind, ExprKind::AssignmentPattern(_)))
                        && self.class_param_decl_is_struct(decl_class, prop)
                    {
                        // §6.20.2 / §7.2: a class-body `localparam` of a packed
                        // struct type (`localparam cfg_t LP = '{Member: 45};`).
                        // The elaborator seeds such a constant through its
                        // const evaluator, which has no assignment-pattern
                        // support, so the seeded `sig.value` is all-zero — and
                        // `property_inits` records only the ARRAY form of a
                        // class localparam, so the re-evaluation branch above
                        // never fires for the scalar one. Evaluate the
                        // declaration HERE, where the full evaluator builds
                        // the packed value member by member.
                        let pd = pd_expr.clone().unwrap();
                        self.class_statics
                            .insert(key.clone(), sig_val.clone().unwrap());
                        self.class_context_stack.push(Some(decl_class.to_string()));
                        self.this_stack.push(None);
                        let v = self.eval_expr(&pd);
                        self.this_stack.pop();
                        self.class_context_stack.pop();
                        Some(v)
                    } else {
                        sig_val
                    }
                } else {
                    // Class localparam constants (e.g.
                    // `localparam string prefix = "+set_verbosity="`).
                    pd_expr.map(|init_expr| self.eval_expr(&init_expr))
                }
            };
            let init = init_val.unwrap_or_else(|| Value::zero(32));
            // A static WITHOUT an initializer holds its type's default
            // (x for 4-state, 0 for 2-state) at the cell's own width —
            // widening the default-width seed would zero-fill the new bits.
            let has_init = self.module.classes.get(decl_class).is_some_and(|cd| {
                cd.property_inits.contains_key(prop) || !cd.properties.contains_key(prop)
            });
            // §6.8: a static of a 4-state type without an initializer
            // starts x (an enum or packed struct the elaborator seeded 0).
            let seeds_x = !has_init
                && !init.is_real
                && self
                    .module
                    .classes
                    .get(decl_class)
                    .is_some_and(|cd| self.prop_seeds_x(cd, prop));
            let init = if seeds_x {
                let mut d = Value::new(init.width.max(1));
                d.is_signed = init.is_signed;
                d
            } else {
                init
            };
            let init = match self.static_cell_width(&key, prop) {
                Some((w, signed)) if !has_init && !init.is_real && w != init.width => {
                    let mut d = if init.has_xz() {
                        Value::new(w)
                    } else {
                        Value::zero(w)
                    };
                    d.is_signed = signed;
                    d
                }
                _ => self.fit_static_cell(&key, prop, init),
            };
            self.sync_static_proxy_init(&key, &init);
            self.class_statics.insert(key.clone(), init);
        }
        self.class_statics.get(&key).cloned()
    }

    /// Write a static class property's shared cell. Returns false if
    /// `prop` is not a static property of `start_class` or an ancestor.
    /// LRM §25.8 — try to record an `obj.vif = iface_inst;` binding instead
    /// of doing a Value copy. Returns true if the assignment was handled
    /// (the caller should `return` immediately).
    ///
    /// Recognises two forms:
    ///   - LHS = `name` where `name` is a class-typed local whose class
    ///     declares `name` as virtual-iface (single-segment local var).
    ///   - LHS = `<obj>.<prop>` where `obj`'s class declares `prop` as a
    ///     virtual-iface property.
    /// RHS must be a single-segment Ident — the bound interface instance
    /// name. Other RHS forms fall through to the normal assignment path.
    pub(super) fn try_bind_virtual_iface(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        // §25.9: every form below binds a virtual interface, which needs a
        // declared interface to name. This ran the package-strip, a
        // `var_decl_types` hash lookup and the frame/heap alias scans on
        // EVERY procedural assignment, which is a measurable share of a
        // plain RTL design's write path.
        if !self.any_vif_possible() {
            return false;
        }
        // §25.9 / §26.3: bind a package-qualified variable through the same
        // storage name used by ordinary package reads and writes.
        if !self.module.packages.is_empty()
            && let Some(stripped) = self.strip_package_lvalue(lvalue)
        {
            return self.try_bind_virtual_iface(&stripped, rvalue);
        }
        if self.try_bind_virtual_iface_inner(lvalue, rvalue) {
            return true;
        }
        // LHS is a PLAIN NAME (subroutine local, formal, type-param property):
        // no declared virtual-interface slot exists, so propagate the binding
        // into the frame's alias map (`local_iface_aliases`) or the per-object
        // `prop_vif_bindings` map. Gated on a CONFIDENT vif RHS; ordinary
        // assigns fall through untouched (return false → the normal value assign
        // still runs).
        if let ExprKind::Ident(h) = &lvalue.kind {
            if h.path.len() == 1 {
                // Cheap RHS shape gate FIRST: the strict resolver only ever
                // accepts Ident/MemberAccess/Index (or Null clearing a
                // binding). Everything else — literals, arithmetic, calls —
                // can skip the class-hierarchy classification walk below,
                // which otherwise ran for EVERY plain-name assignment.
                if !matches!(
                    &rvalue.kind,
                    ExprKind::Null
                        | ExprKind::Ident(_)
                        | ExprKind::MemberAccess(_)
                        | ExprKind::Index { .. }
                ) {
                    return false;
                }
                let lname: &str = h.path[0].name.name.as_str();
                // `null` acts only on a vif property of `this`, a frame alias,
                // or a module vif alias. Any other RHS must be able to name an
                // interface instance.
                if matches!(&rvalue.kind, ExprKind::Null) {
                    if !self.vif_prop_name_possible(lname)
                        && !self.this_has_prop_vif(lname)
                        && !self
                            .local_vif_frame()
                            .is_some_and(|f| f.bindings.contains_key(lname))
                        && !self.viface_var_aliases.contains_key(lname)
                    {
                        return false;
                    }
                } else if !self.vif_rhs_possible(rvalue) {
                    return false;
                }
                // A bare name that is a PROPERTY of `this` stores per-instance
                // (each uvm_resource's `val` must keep its own interface);
                // otherwise the frame alias (or module/package var alias).
                let mut is_vif_prop_of: Option<usize> = None;
                let mut is_prop_of: Option<usize> = None;
                // A local or formal of the current frame shadows a property.
                let frame_local = self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(lname));
                if let Some(th) = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .filter(|&th| th != 0 && !frame_local)
                {
                    let mut cur: Option<&str> = self
                        .heap
                        .get(th)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.as_str());
                    while let Some(cn) = cur {
                        let Some(cd) = self.module.classes.get(cn) else {
                            break;
                        };
                        if cd.virtual_iface_properties.contains_key(lname) {
                            is_vif_prop_of = Some(th);
                            break;
                        }
                        if cd.properties.contains_key(lname) {
                            is_prop_of = Some(th);
                            break;
                        }
                        cur = cd.extends.as_deref();
                    }
                }
                if let Some(th) = is_vif_prop_of {
                    if matches!(&rvalue.kind, ExprKind::Null) {
                        self.virtual_iface_bindings.remove(&(th, lname.to_string()));
                        return true;
                    }
                    if let Some(nm) = self.resolve_vif_rhs_name_strict(rvalue) {
                        self.virtual_iface_bindings
                            .insert((th, lname.to_string()), (nm, None));
                        return true;
                    }
                    return false;
                }
                if is_prop_of.is_none() && !frame_local && self.static_vif_key(lvalue).is_some() {
                    return false;
                }
                let clear =
                    matches!(&rvalue.kind, ExprKind::Null) || self.vif_operand(rvalue) == Some(None);
                if let Some(th) = is_prop_of {
                    if clear {
                        if let Some(m) = self.prop_vif_bindings.get_mut(&th) {
                            m.remove(lname);
                            if m.is_empty() {
                                self.prop_vif_bindings.remove(&th);
                            }
                        }
                    } else if let Some(nm) = self.resolve_vif_rhs_name_strict(rvalue) {
                        self.prop_vif_bindings
                            .entry(th)
                            .or_default()
                            .insert(lname.to_string(), nm);
                    }
                } else if frame_local && !self.local_iface_aliases.is_empty() {
                    if clear {
                        if let Some(f) = self
                            .local_iface_aliases
                            .last_mut()
                            .and_then(Option::as_deref_mut)
                            && let Some(bound) = f.bindings.get_mut(lname)
                        {
                            bound.clear();
                        }
                    } else if let Some(nm) = self.resolve_vif_rhs_name_strict(rvalue) {
                        if let Some(f) = self.local_vif_frame_mut() {
                            f.bindings.insert(lname.to_string(), nm);
                        }
                    }
                } else {
                    let storage = self.vif_variable_name(lname).into_owned();
                    if clear {
                        self.viface_var_aliases.remove(&storage);
                    } else if self
                        .module
                        .var_decl_types
                        .get(&storage)
                        .is_some_and(|dt| self.is_virtual_iface_type(dt))
                        && let Some(nm) = self.resolve_vif_rhs_name_strict(rvalue)
                    {
                        self.viface_var_aliases.insert(storage, nm);
                    }
                }
            }
        }
        false
    }

    /// §8.4: is the bare `name` a property of `this` (own or inherited) that
    /// no local of the current frame shadows? It then hides a same-named
    /// variable of an enclosing scope.
    pub(super) fn this_prop_hides(&self, name: &str) -> bool {
        let Some(th) = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0)
        else {
            return false;
        };
        if self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(name))
        {
            return false;
        }
        // §8.4: a COLLECTION local or formal of the current frame (assoc
        // array, queue, dynamic or fixed array — the `local_dyn` rename
        // frames) hides the property just as a scalar local does. It was
        // invisible here, so a method-local `em_t other;` in a class with a
        // same-named property made `other[k][l:r] = v` look like a write to a
        // "hidden packed property"; the write arm then matched neither the
        // property (the assoc store check in `instance_assoc_member` said it
        // was the local) nor the local, and the write was dropped.
        if self.dyn_name_lookup_innermost(name).is_some() {
            return false;
        }
        let mut cur = self
            .heap
            .get(th)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.as_str());
        let mut hops = 0;
        while let Some(cn) = cur {
            hops += 1;
            let Some(cd) = self.module.classes.get(cn).filter(|_| hops < 64) else {
                break;
            };
            if cd.property_types.contains_key(name) && !cd.static_properties.contains(name) {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §8.11, §8.23: is the receiver `name` of a dotted call `name.m(...)`
    /// a property of `this` (own or inherited, instance or static) rather
    /// than a class name? A class scope is selected with `::`; a bare name
    /// in a method is looked up in the method's class before any package or
    /// compilation-unit scope (§26.3), so `scoreboard.add()` on a property
    /// `SB_T scoreboard;` calls through that handle even when a class named
    /// `scoreboard` exists elsewhere in the design. Locals are the callers'
    /// first check.
    pub(super) fn this_prop_names_receiver(&self, name: &str) -> bool {
        let Some(th) = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0)
        else {
            return false;
        };
        let mut cur = self
            .heap
            .get(th)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.as_str());
        let mut hops = 0;
        while let Some(cn) = cur {
            hops += 1;
            let Some(cd) = self.module.classes.get(cn).filter(|_| hops < 64) else {
                break;
            };
            if cd.property_types.contains_key(name) {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §23.9: does a nearer declaration hide a same-named interface instance
    /// or vif alias for a BARE name? A local or formal of the current frame,
    /// or a non-vif property of `this` (§8.5), is found before any enclosing
    /// scope's instance: a class's `bit irq` read as `irq` in its own method
    /// is that bit, whatever instance `irq` the module holds. A vif local or
    /// property is bound through the active frame's alias map / the binding map,
    /// both consulted before this.
    pub(super) fn data_name_shadows_iface(&self, raw: &str) -> bool {
        if self
            .local_vif_frame()
            .is_some_and(|frame| frame.bindings.contains_key(raw))
        {
            return false;
        }
        if self.local_stack.last().is_some_and(|l| l.contains_key(raw)) {
            return true;
        }
        let Some(th) = self.this_stack.last().copied().flatten() else {
            return false;
        };
        let mut cur = self
            .heap
            .get(th)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.as_str());
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if cd.virtual_iface_properties.contains_key(raw) {
                return false;
            }
            if cd.properties.contains_key(raw) {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// Direct recursive-descent Pratt parser for specialization constant
    /// integer expressions (eliminating runtime `Lexer` + `Parser` invocation
    /// in `fold_const_spec_text`). Accepts the exact subset allowed by
    /// `literal_only`: integer literals, `(pkg::|u.)?ident` names, parens,
    /// unary prefix operators, binary operators, and ternary `?:`.
    pub(super) fn parse_const_spec_expr(text: &str) -> Option<Expression> {
        let mut p = ConstSpecExprParser::new(text);
        let expr = p.parse_expr_bp(0).ok()?;
        p.skip_ws_and_comments().ok()?;
        (p.pos == p.bytes.len()).then_some(expr)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct SpecSigCtxKey {
    ctx: String,
    current_spec: Option<(String, String)>,
    lex_spec: Option<(String, String)>,
    name_resolve_hint: Option<String>,
    this_type_bindings: Vec<(String, String)>,
    num_classes: usize,
}

impl SpecSigCtxKey {
    fn new(
        ctx: &str,
        current_spec: Option<(&str, &str)>,
        lex_spec: Option<(&str, &str)>,
        hint: Option<&str>,
        this_bindings: Option<&HashMap<String, String>>,
        num_classes: usize,
    ) -> Self {
        let mut tb = match this_bindings {
            Some(m) => m
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<Vec<_>>(),
            None => Vec::new(),
        };
        if tb.len() > 1 {
            tb.sort();
        }
        Self {
            ctx: ctx.to_string(),
            current_spec: current_spec.map(|(b, s)| (b.to_string(), s.to_string())),
            lex_spec: lex_spec.map(|(b, s)| (b.to_string(), s.to_string())),
            name_resolve_hint: hint.map(str::to_string),
            this_type_bindings: tb,
            num_classes,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn matches(
        &self,
        ctx: &str,
        current_spec: Option<(&str, &str)>,
        lex_spec: Option<(&str, &str)>,
        hint: Option<&str>,
        this_bindings: Option<&HashMap<String, String>>,
        num_classes: usize,
    ) -> bool {
        if self.num_classes != num_classes
            || self.ctx != ctx
            || self.name_resolve_hint.as_deref() != hint
        {
            return false;
        }
        let pair_eq = |a: &Option<(String, String)>, b: Option<(&str, &str)>| match (a, b) {
            (None, None) => true,
            (Some((ab, asig)), Some((bb, bsig))) => ab == bb && asig == bsig,
            _ => false,
        };
        if !pair_eq(&self.current_spec, current_spec) || !pair_eq(&self.lex_spec, lex_spec) {
            return false;
        }
        match this_bindings {
            None => self.this_type_bindings.is_empty(),
            Some(tb) => {
                tb.len() == self.this_type_bindings.len()
                    && self
                        .this_type_bindings
                        .iter()
                        .all(|(k, v)| tb.get(k) == Some(v))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct SpecSigCache {
    no_ctx: HashMap<String, HashMap<String, String>>,
    last_in_ctx: Option<(SpecSigCtxKey, HashMap<String, HashMap<String, String>>)>,
    in_ctx: HashMap<SpecSigCtxKey, HashMap<String, HashMap<String, String>>>,
    /// `default_param_bindings` per class: a pure function of the class
    /// declaration, rebuilt on every bare-scope access before this cache
    /// (a HashMap and a signature per static read of a parameterized
    /// class).
    default_bindings:
        HashMap<String, Option<std::collections::HashMap<String, String>>>,
}

impl SpecSigCache {
    #[allow(clippy::too_many_arguments)]
    fn get_last_in_ctx(
        &self,
        ctx: &str,
        current_spec: Option<(&str, &str)>,
        lex_spec: Option<(&str, &str)>,
        hint: Option<&str>,
        this_bindings: Option<&HashMap<String, String>>,
        num_classes: usize,
        class_name: &str,
        sig: &str,
    ) -> Option<String> {
        let (last_key, last_map) = self.last_in_ctx.as_ref()?;
        if !last_key.matches(
            ctx,
            current_spec,
            lex_spec,
            hint,
            this_bindings,
            num_classes,
        ) {
            return None;
        }
        last_map.get(class_name)?.get(sig).cloned()
    }

    fn promote_and_get(
        &mut self,
        key: &SpecSigCtxKey,
        class_name: &str,
        sig: &str,
    ) -> Option<String> {
        if let Some((ref last_key, ref last_map)) = self.last_in_ctx
            && last_key == key
        {
            return last_map.get(class_name)?.get(sig).cloned();
        }
        let map = self.in_ctx.remove(key)?;
        if let Some((old_key, old_map)) = self.last_in_ctx.take() {
            if self.in_ctx.len() >= 4096 {
                self.in_ctx.clear();
            }
            self.in_ctx.insert(old_key, old_map);
        }
        let hit = map.get(class_name).and_then(|m| m.get(sig)).cloned();
        self.last_in_ctx = Some((key.clone(), map));
        hit
    }

    fn insert_in_ctx(
        &mut self,
        key: SpecSigCtxKey,
        class_name: &str,
        sig: &str,
        res: &str,
    ) {
        if let Some((ref last_key, ref mut last_map)) = self.last_in_ctx {
            if *last_key == key {
                last_map
                    .entry(class_name.to_string())
                    .or_default()
                    .insert(sig.to_string(), res.to_string());
                return;
            }
            if let Some((old_key, old_map)) = self.last_in_ctx.take() {
                if self.in_ctx.len() >= 4096 {
                    self.in_ctx.clear();
                }
                self.in_ctx.insert(old_key, old_map);
            }
        }
        let mut map = self.in_ctx.remove(&key).unwrap_or_default();
        map.entry(class_name.to_string())
            .or_default()
            .insert(sig.to_string(), res.to_string());
        self.last_in_ctx = Some((key, map));
    }
}

struct ConstSpecExprParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ConstSpecExprParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn is_lit_space(b: u8) -> bool {
        matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), ()> {
        loop {
            while self.pos < self.bytes.len() && Self::is_lit_space(self.bytes[self.pos]) {
                self.pos += 1;
            }
            if self.pos + 1 < self.bytes.len() && self.bytes[self.pos] == b'/' {
                if self.bytes[self.pos + 1] == b'/' {
                    self.pos += 2;
                    while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                        self.pos += 1;
                    }
                    continue;
                }
                if self.bytes[self.pos + 1] == b'*' {
                    self.pos += 2;
                    let mut closed = false;
                    while self.pos + 1 < self.bytes.len() {
                        if self.bytes[self.pos] == b'*' && self.bytes[self.pos + 1] == b'/' {
                            self.pos += 2;
                            closed = true;
                            break;
                        }
                        self.pos += 1;
                    }
                    if !closed {
                        return Err(());
                    }
                    continue;
                }
            }
            break;
        }
        Ok(())
    }

    fn is_ident_start(b: u8) -> bool {
        b.is_ascii_alphabetic() || b == b'_'
    }

    fn is_ident_char(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
    }

    fn is_sv_keyword(s: &str) -> bool {
        matches!(
            s,
            "int"
                | "logic"
                | "bit"
                | "reg"
                | "byte"
                | "shortint"
                | "longint"
                | "integer"
                | "time"
                | "real"
                | "shortreal"
                | "realtime"
                | "string"
                | "void"
                | "chandle"
                | "event"
                | "virtual"
                | "signed"
                | "unsigned"
                | "const"
                | "class"
                | "struct"
                | "union"
                | "enum"
                | "typedef"
                | "localparam"
                | "parameter"
                | "type"
                | "static"
                | "automatic"
                | "rand"
                | "randc"
                | "new"
                | "null"
                | "this"
                | "super"
                | "inside"
                | "matches"
                | "dist"
                | "iff"
                | "and"
                | "or"
                | "xor"
                | "not"
                | "implies"
                | "throughout"
                | "within"
                | "until"
                | "until_with"
                | "s_until"
                | "s_until_with"
                | "intersect"
                | "module"
                | "endmodule"
                | "function"
                | "endfunction"
                | "task"
                | "endtask"
                | "begin"
                | "end"
                | "if"
                | "else"
                | "for"
                | "while"
                | "case"
                | "endcase"
                | "return"
                | "import"
                | "export"
                | "package"
                | "endpackage"
                | "interface"
                | "endinterface"
                | "modport"
                | "generate"
                | "endgenerate"
                | "genvar"
                | "tagged"
        )
    }

    fn parse_ident(&mut self) -> Result<String, ()> {
        self.skip_ws_and_comments()?;
        if self.pos >= self.bytes.len() || !Self::is_ident_start(self.bytes[self.pos]) {
            return Err(());
        }
        let start = self.pos;
        self.pos += 1;
        while self.pos < self.bytes.len() && Self::is_ident_char(self.bytes[self.pos]) {
            self.pos += 1;
        }
        let name = &self.src[start..self.pos];
        if Self::is_sv_keyword(name) {
            return Err(());
        }
        Ok(name.to_string())
    }

    fn parse_based_tail(&mut self, size: Option<u32>) -> Result<NumberLiteral, ()> {
        if self.pos >= self.bytes.len() || self.bytes[self.pos] != b'\'' {
            return Err(());
        }
        self.pos += 1;
        let signed = if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b's' | b'S') {
            self.pos += 1;
            true
        } else {
            false
        };
        if self.pos >= self.bytes.len() {
            return Err(());
        }
        let base = match self.bytes[self.pos] {
            b'b' | b'B' => NumberBase::Binary,
            b'o' | b'O' => NumberBase::Octal,
            b'd' | b'D' => NumberBase::Decimal,
            b'h' | b'H' => NumberBase::Hex,
            _ => return Err(()),
        };
        self.pos += 1;
        while self.pos < self.bytes.len() && Self::is_lit_space(self.bytes[self.pos]) {
            self.pos += 1;
        }
        let val_start = self.pos;
        let mut has_digit = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'_' {
                self.pos += 1;
                continue;
            }
            let valid = match base {
                NumberBase::Binary => matches!(b, b'0' | b'1'),
                NumberBase::Octal => matches!(b, b'0'..=b'7'),
                NumberBase::Decimal => b.is_ascii_digit(),
                NumberBase::Hex => b.is_ascii_hexdigit(),
            };
            if valid {
                has_digit = true;
                self.pos += 1;
            } else if b.is_ascii_alphanumeric() || b == b'?' {
                // x/z/? or invalid digit for base -> cannot fold to i64
                return Err(());
            } else {
                break;
            }
        }
        if !has_digit {
            return Err(());
        }
        Ok(NumberLiteral::Integer {
            size,
            signed,
            base,
            value: self.src[val_start..self.pos].to_string(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })
    }

    fn parse_number(&mut self) -> Result<NumberLiteral, ()> {
        if self.bytes[self.pos] == b'\'' {
            if let Ok(lit) = self.parse_based_tail(None) {
                return Ok(lit);
            }
            // Unbased unsized: '0 or '1
            if self.pos + 1 < self.bytes.len() && matches!(self.bytes[self.pos + 1], b'0' | b'1') {
                let ch = self.bytes[self.pos + 1] as char;
                let after = self.pos + 2;
                if after < self.bytes.len()
                    && (self.bytes[after].is_ascii_alphanumeric() || self.bytes[after] == b'_')
                {
                    return Err(());
                }
                self.pos = after;
                return Ok(NumberLiteral::UnbasedUnsized(ch));
            }
            return Err(());
        }

        let start = self.pos;
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'_')
        {
            self.pos += 1;
        }
        let digits_end = self.pos;

        // Probe past literal spaces for <size>'<base><digits>
        let mut probe = self.pos;
        while probe < self.bytes.len() && Self::is_lit_space(self.bytes[probe]) {
            probe += 1;
        }
        if probe < self.bytes.len() && self.bytes[probe] == b'\'' {
            let mut b = probe + 1;
            if b < self.bytes.len() && matches!(self.bytes[b], b's' | b'S') {
                b += 1;
            }
            if b < self.bytes.len()
                && matches!(
                    self.bytes[b],
                    b'b' | b'B' | b'o' | b'O' | b'd' | b'D' | b'h' | b'H'
                )
            {
                let size_str = self.src[start..digits_end].replace('_', "");
                let size = size_str.parse::<u32>().map_err(|_| ())?;
                if size == 0 {
                    return Err(());
                }
                self.pos = probe;
                return self.parse_based_tail(Some(size));
            }
        }

        // Reject real literals (digits.digits or digitsEexp) and time literals
        if self.pos < self.bytes.len()
            && self.bytes[self.pos] == b'.'
            && self.bytes.get(self.pos + 1).is_some_and(u8::is_ascii_digit)
        {
            return Err(());
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            let mut ep = self.pos + 1;
            if ep < self.bytes.len() && matches!(self.bytes[ep], b'+' | b'-') {
                ep += 1;
            }
            if ep < self.bytes.len() && self.bytes[ep].is_ascii_digit() {
                return Err(());
            }
        }
        let rest = &self.bytes[self.pos..];
        for suffix in &[b"ns" as &[u8], b"us", b"ms", b"ps", b"fs", b"s"] {
            if rest.starts_with(suffix)
                && !rest
                    .get(suffix.len())
                    .is_some_and(|c| c.is_ascii_alphanumeric())
            {
                return Err(());
            }
        }
        if self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_alphabetic() || self.bytes[self.pos] == b'_')
        {
            return Err(());
        }

        Ok(NumberLiteral::Integer {
            size: None,
            signed: true,
            base: NumberBase::Decimal,
            value: self.src[start..digits_end].replace('_', ""),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })
    }

    fn parse_prefix(&mut self) -> Result<Expression, ()> {
        self.skip_ws_and_comments()?;
        if self.pos >= self.bytes.len() {
            return Err(());
        }
        let span = crate::ast::Span::dummy();
        let b0 = self.bytes[self.pos];
        let b1 = self.bytes.get(self.pos + 1).copied();
        let unary = match (b0, b1) {
            (b'~', Some(b'&')) => Some((UnaryOp::BitNand, 2)),
            (b'~', Some(b'|')) => Some((UnaryOp::BitNor, 2)),
            (b'~', Some(b'^')) | (b'^', Some(b'~')) => Some((UnaryOp::BitXnor, 2)),
            (b'+', _) => Some((UnaryOp::Plus, 1)),
            (b'-', _) => Some((UnaryOp::Minus, 1)),
            (b'!', _) => Some((UnaryOp::LogNot, 1)),
            (b'~', _) => Some((UnaryOp::BitNot, 1)),
            (b'&', _) => Some((UnaryOp::BitAnd, 1)),
            (b'|', _) => Some((UnaryOp::BitOr, 1)),
            (b'^', _) => Some((UnaryOp::BitXor, 1)),
            _ => None,
        };
        if let Some((op, len)) = unary {
            self.pos += len;
            let operand = self.parse_expr_bp(35)?;
            return Ok(Expression::new(
                ExprKind::Unary {
                    op,
                    operand: Box::new(operand),
                },
                span,
            ));
        }

        if b0 == b'(' {
            self.pos += 1;
            let inner = self.parse_expr_bp(0)?;
            self.skip_ws_and_comments()?;
            if self.pos >= self.bytes.len() || self.bytes[self.pos] != b')' {
                return Err(());
            }
            self.pos += 1;
            return Ok(Expression::new(ExprKind::Paren(Box::new(inner)), span));
        }

        if b0.is_ascii_digit() || b0 == b'\'' {
            let num = self.parse_number()?;
            return Ok(Expression::new(ExprKind::Number(Box::new(num)), span));
        }

        if Self::is_ident_start(b0) {
            let first = self.parse_ident()?;
            let mut path = vec![crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier { name: first, span },
                selects: Vec::new(),
                scoped: false,
            }];
            loop {
                self.skip_ws_and_comments()?;
                if self.pos + 1 < self.bytes.len()
                    && self.bytes[self.pos] == b':'
                    && self.bytes[self.pos + 1] == b':'
                {
                    self.pos += 2;
                    let seg = self.parse_ident()?;
                    path.push(crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier { name: seg, span },
                        selects: Vec::new(),
                        scoped: false,
                    });
                } else {
                    break;
                }
            }
            let ident_expr = Expression::new(
                ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                    root: None,
                    module_scoped: false,
                    path,
                    span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                })),
                span,
            );
            self.skip_ws_and_comments()?;
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
                self.pos += 1;
                let mem = self.parse_ident()?;
                return Ok(Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(ident_expr),
                        member: crate::ast::Identifier { name: mem, span },
                        scoped: false,
                    })),
                    span,
                ));
            }
            return Ok(ident_expr);
        }

        Err(())
    }

    fn peek_infix(&self) -> Option<(BinaryOp, u8, u8, usize)> {
        let rem = &self.bytes[self.pos..];
        if rem.starts_with(b"===") {
            return Some((BinaryOp::CaseEq, 23, 24, 3));
        }
        if rem.starts_with(b"!==") {
            return Some((BinaryOp::CaseNeq, 23, 24, 3));
        }
        if rem.starts_with(b"<<<") {
            return Some((BinaryOp::ArithShiftLeft, 27, 28, 3));
        }
        if rem.starts_with(b">>>") {
            return Some((BinaryOp::ArithShiftRight, 27, 28, 3));
        }
        if rem.starts_with(b"==?") || rem.starts_with(b"!=?") || rem.starts_with(b"<->") {
            return None;
        }
        if rem.starts_with(b"**") {
            return Some((BinaryOp::Power, 33, 34, 2));
        }
        if rem.starts_with(b"<<") {
            return Some((BinaryOp::ShiftLeft, 27, 28, 2));
        }
        if rem.starts_with(b">>") {
            return Some((BinaryOp::ShiftRight, 27, 28, 2));
        }
        if rem.starts_with(b"<=") {
            return Some((BinaryOp::Leq, 25, 26, 2));
        }
        if rem.starts_with(b">=") {
            return Some((BinaryOp::Geq, 25, 26, 2));
        }
        if rem.starts_with(b"==") {
            return Some((BinaryOp::Eq, 23, 24, 2));
        }
        if rem.starts_with(b"!=") {
            return Some((BinaryOp::Neq, 23, 24, 2));
        }
        if rem.starts_with(b"&&") {
            return Some((BinaryOp::LogAnd, 15, 16, 2));
        }
        if rem.starts_with(b"||") {
            return Some((BinaryOp::LogOr, 13, 14, 2));
        }
        if rem.starts_with(b"~^") || rem.starts_with(b"^~") {
            return Some((BinaryOp::BitXnor, 19, 20, 2));
        }
        if rem.starts_with(b"->") {
            return None;
        }
        match *rem.first()? {
            b'*' => Some((BinaryOp::Mul, 31, 32, 1)),
            b'/' => Some((BinaryOp::Div, 31, 32, 1)),
            b'%' => Some((BinaryOp::Mod, 31, 32, 1)),
            b'+' => Some((BinaryOp::Add, 29, 30, 1)),
            b'-' => Some((BinaryOp::Sub, 29, 30, 1)),
            b'<' => Some((BinaryOp::Lt, 25, 26, 1)),
            b'>' => Some((BinaryOp::Gt, 25, 26, 1)),
            b'&' => Some((BinaryOp::BitAnd, 21, 22, 1)),
            b'^' => Some((BinaryOp::BitXor, 19, 20, 1)),
            b'|' => Some((BinaryOp::BitOr, 17, 18, 1)),
            _ => None,
        }
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Result<Expression, ()> {
        let span = crate::ast::Span::dummy();
        let mut lhs = self.parse_prefix()?;
        loop {
            self.skip_ws_and_comments()?;
            if self.pos >= self.bytes.len() {
                break;
            }
            if let Some((op, l_bp, r_bp, len)) = self.peek_infix() {
                if l_bp < min_bp {
                    break;
                }
                self.pos += len;
                let rhs = self.parse_expr_bp(r_bp)?;
                lhs = Expression::new(
                    ExprKind::Binary {
                        op,
                        left: Box::new(lhs),
                        right: Box::new(rhs),
                    },
                    span,
                );
                continue;
            }
            if self.bytes[self.pos] == b'?' {
                if 1 < min_bp {
                    break;
                }
                self.pos += 1;
                let then_expr = self.parse_expr_bp(0)?;
                self.skip_ws_and_comments()?;
                if self.pos >= self.bytes.len() || self.bytes[self.pos] != b':' {
                    return Err(());
                }
                self.pos += 1;
                let else_expr = self.parse_expr_bp(1)?;
                lhs = Expression::new(
                    ExprKind::Conditional {
                        condition: Box::new(lhs),
                        then_expr: Box::new(then_expr),
                        else_expr: Box::new(else_expr),
                    },
                    span,
                );
                continue;
            }
            break;
        }
        Ok(lhs)
    }
}
