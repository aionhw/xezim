//! Signal, parameter, enum and package name lookup.

use super::*;

/// §26.3, §26.6: the table key of the subroutine that `name` names in the code
/// of package `pkg`: the package's own, else one it imports, perhaps through a
/// package that re-exports it. `declared` answers for a `P::name` key.
pub(in crate::compiler) fn package_subroutine_key(
    imports: &HashMap<String, Vec<(String, Option<String>)>>,
    declared: impl Fn(&str) -> bool,
    pkg: &str,
    name: &str,
) -> Option<String> {
    let mut packages = vec![pkg];
    let mut next = 0;
    while let Some(&pkg) = packages.get(next) {
        next += 1;
        let key = format!("{pkg}::{name}");
        if declared(&key) {
            return Some(key);
        }
        let list = imports.get(pkg).map_or(&[][..], Vec::as_slice);
        // An explicit import of the name hides the wildcard ones.
        let explicit = list.iter().find(|(_, item)| item.as_deref() == Some(name));
        let wildcards = list.iter().filter(|(_, item)| explicit.is_none() && item.is_none());
        for (src, _) in explicit.into_iter().chain(wildcards) {
            if !packages.contains(&src.as_str()) {
                packages.push(src);
            }
        }
    }
    None
}

impl<'a> BytecodeCompiler<'a> {
    /// `pkg::member` of a two-segment identifier naming a package enum
    /// member, from either enum table.
    pub(super) fn pkg_enum_const_of(&self, hier: &HierarchicalIdentifier) -> Option<Value> {
        if hier.root.is_some()
            || hier.path.len() != 2
            || hier.path.iter().any(|seg| !seg.selects.is_empty())
        {
            return None;
        }
        let key = format!("{}::{}", hier.path[0].name.name, hier.path[1].name.name);
        self.pkg_enum_consts
            .and_then(|m| m.get(&key))
            .or_else(|| self.pkg_enum_consts_ref.and_then(|m| m.get(&key)))
            .cloned()
    }

    /// The scope that a name of this body is looked up in before the flat
    /// tables. §23.3.3: a rooted name (`mark_actual_rooted` in core) is a port
    /// actual of the parent, so a declaration of the child must not catch it.
    pub(super) fn scope_of(&self, hier: &HierarchicalIdentifier) -> Option<&String> {
        self.scope_hint
            .as_ref()
            .filter(|_| hier.root != Some(crate::ast::expr::HierRoot::Root))
    }

    pub(super) fn lookup_signal_id(&self, hier: &HierarchicalIdentifier) -> Option<usize> {
        // §26.3: package code's own parameter is a constant; its own (or
        // imported) variable is that package's signal.
        if let Some(key) = self.own_pkg_key(hier) {
            return self.signal_name_to_id.get(key.as_str()).copied();
        }
        let raw = Self::hier_raw_cow(hier);
        let raw: &str = &raw;
        // Targeted override for for-loop variables — see for_loop_var_ids
        // doc + compile_for's comment for the c910 motivation.
        if !self.for_loop_var_ids.is_empty() && hier.path.len() == 1 && !raw.contains('.') {
            if let Some(&id) = self.for_loop_var_ids.get(raw) {
                return Some(id);
            }
        }
        // Scope-first for SINGLE-SEGMENT bare names — LRM §22.4 / §23.6: a
        // local declaration shadows a same-named wildcard-imported member.
        // Without this, a module's local anon-enum FINISH=2 resolves to
        // pkg mult_state_e::FINISH=4 because the flat signal_name_to_id
        // registers BOTH `FINISH` (pkg) and `<scope>.FINISH` (local).
        // A parent-rooted ident (substituted expression port actual) is an
        // absolute name — the block's child scope hint must not qualify it.
        let rooted = hier.root.is_some();
        if !raw.contains('.') && !rooted {
            if let Some(scope) = &self.scope_hint {
                if let Some(id) = with_dotted(scope, raw, |k| {
                    let id = self.signal_name_to_id.get(k).copied();
                    if id.is_none() {
                        // The instance's own port net, left out as
                        // unobserved, would have been found right here.
                        self.signal_name_to_id.check_miss(k);
                    }
                    id
                }) {
                    return Some(id);
                }
            }
        }
        if let Some(&id) = self.signal_name_to_id.get(raw) {
            return Some(id);
        }
        if !rooted {
            if let Some(scope) = &self.scope_hint {
                if let Some(id) =
                    with_dotted(scope, raw, |k| self.signal_name_to_id.get(k).copied())
                {
                    return Some(id);
                }
            }
        }
        if hier.path.len() == 1 {
            let leaf = &hier.path[0].name.name;
            if let Some(&id) = self.signal_name_to_id.get(leaf.as_str()) {
                return Some(id);
            }
        }
        // Top-prefix strip: `<top>.<rest>` → `<rest>` for cross-hierarchical
        // refs whose absolute path was baked in by xezim's port-rewriting
        // (top-level instances have no prefix in signal_name_to_id).
        if let Some(top) = &self.top_module_name {
            if let Some(stripped) = raw
                .strip_prefix(top.as_str())
                .and_then(|rest| rest.strip_prefix('.'))
            {
                if let Some(&id) = self.signal_name_to_id.get(stripped) {
                    return Some(id);
                }
            }
        }
        self.signal_name_to_id.check_miss(raw);
        None
    }

    pub(super) fn lookup_signal_id_by_name(&self, name: &str) -> Option<usize> {
        self.signal_name_to_id.get(name).copied()
    }

    /// The parameter value behind a signal-table TWIN: the elaborator gives
    /// an instance parameter a placeholder signal so it is readable
    /// hierarchically, and the identifier path resolved `hier` to that
    /// signal `id`. Returns the parameter's value only when one of the
    /// exact keys (raw name, scope-qualified, bare single segment) names
    /// that very signal — never the leaf-suffix index, which can match a
    /// same-named parameter of another scope.
    pub(super) fn param_twin_value(
        &self,
        hier: &HierarchicalIdentifier,
        id: usize,
    ) -> Option<Value> {
        let params = self.params?;
        let raw = Self::hier_raw_cow(hier);
        // The exact keys, in order: scope-qualified, raw, bare single
        // segment. The first one naming signal `id` decides.
        let check = |k: &str| -> Option<Option<Value>> {
            (self.signal_name_to_id.get(k).copied() == Some(id))
                .then(|| params.get(k).filter(|v| !v.is_real).cloned())
        };
        // A parent-rooted ident (a substituted port actual) is absolute:
        // `lookup_signal_id` never qualifies it with the scope, and neither
        // does this check.
        if let (Some(scope), None) = (&self.scope_hint, &hier.root) {
            if let Some(r) = with_dotted(scope, &raw, check) {
                return r;
            }
        }
        if let Some(r) = check(&raw) {
            return r;
        }
        if hier.path.len() == 1 {
            if let Some(r) = check(&hier.path[0].name.name) {
                return r;
            }
        }
        None
    }

    pub(super) fn method_enum_constant(&self, hier: &HierarchicalIdentifier) -> Option<Value> {
        if !self.method_mode
            || hier.root.is_some()
            || hier.path.len() != 1
            || !hier.path[0].selects.is_empty()
        {
            return None;
        }
        let name = hier.path[0].name.name.as_str();
        if self.local_var_regs.contains_key(name) || self.local_array_regs.contains_key(name) {
            return None;
        }
        self.method_enum_constants.get(name).cloned()
    }

    /// Method mode: `C::M` naming an enum literal of class `C` — parsed as
    /// a member access on the bare name `C`, which no local, member or
    /// signal of that name may claim.
    pub(super) fn class_scoped_enum(&self, base: &Expression, member: &str) -> Option<Value> {
        if !self.method_mode {
            return None;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let class = h.path[0].name.name.as_str();
        if self.local_var_regs.contains_key(class)
            || self.method_handle_names.contains(class)
            || self.bare_member_names.contains(class)
            || self.string_member_names.contains(class)
            || self.lookup_signal_id(h).is_some()
        {
            return None;
        }
        self.class_scoped_enums
            .as_ref()?
            .get(&format!("{class}::{member}"))
            .cloned()
    }

    /// §26.3: a bare name in a body declared in package P that neither the
    /// frame nor the class declares names P's own parameter or variable,
    /// else one P imports (an explicit import, or the one wildcard import
    /// that supplies it), ahead of a same-named one of the design (the
    /// interpreter's `resolve_hier_name` order): its qualified key. Inside
    /// an inlined callee P is the callee's package, also when the caller is
    /// module code, and a callee declared outside a package resolves as
    /// before.
    pub(super) fn own_pkg_key(&self, hier: &HierarchicalIdentifier) -> Option<String> {
        let (pkg, params) = self.own_pkg_scope()?;
        let [seg] = hier.path.as_slice() else {
            return None;
        };
        let n = seg.name.name.as_str();
        if hier.root.is_some()
            || n.contains("::")
            || self.local_var_regs.contains_key(n)
            || self.local_array_regs.contains_key(n)
            || self.local_coll_names.contains(n)
            || self.local_const_vars.contains_key(n)
            || self.method_bound_names.contains(n)
            || self.class_shadow_names.contains(n)
            || self.bare_member_names.contains(n)
            || self.string_member_names.contains(n)
            || self.class_const_names.contains(n)
        {
            return None;
        }
        let has = |q: &str| params.contains_key(q) || self.signal_name_to_id.contains_key(q);
        // Only where the bare name names something else: an uncontested
        // package parameter is also registered bare with its own value, and
        // that spelling keeps its packed shape (`C[i]` of a `[3:0][7:0]`
        // parameter selects an element).
        let contested = |q: String| -> Option<String> {
            match params.get(q.as_str()) {
                Some(v) => match params.get(n) {
                    Some(bare) => (bare != v).then_some(q),
                    // No bare parameter: only a same-named signal contests.
                    None => self.signal_name_to_id.contains_key(n).then_some(q),
                },
                // A package variable keeps its `pkg::name` spelling only
                // when another declaration took the bare name.
                None => Some(q),
            }
        };
        let key = format!("{pkg}::{n}");
        if has(&key) {
            return contested(key);
        }
        // §26.3: a name `pkg` imports (`import gp::*;` inside `pkg`).
        let imports = self.method_pkg_imports?.get(pkg)?;
        let mut wildcard: Option<String> = None;
        for (src, item) in imports {
            let q = format!("{src}::{n}");
            match item.as_deref() {
                Some(leaf) if leaf == n && has(&q) => return contested(q),
                None if has(&q) => {
                    // Two wildcard imports supplying it: no guess.
                    if wildcard.is_some() {
                        return None;
                    }
                    wildcard = Some(q);
                }
                _ => {}
            }
        }
        wildcard.and_then(contested)
    }

    /// §26.3: the package that declares the subroutine `name` being inlined
    /// (`None` for a subroutine declared outside a package): `P` of a
    /// `P::name` call, else the package whose `P::name` entry is this very
    /// declaration (a bare call in package code). A bare call in module code
    /// outside any package callee keeps `None`.
    pub(super) fn inlined_callee_pkg(
        &self,
        name: &str,
        span: crate::ast::Span,
        task: bool,
    ) -> Option<String> {
        if let Some(pkg) = self.owner_of_callee(name, span, task) {
            return Some(pkg);
        }
        if self.method_pkg.is_none() && !self.inline_pkg_stack.iter().any(Option::is_some) {
            return None;
        }
        let suffix = format!("::{name}");
        let owner = |k: &String| k.strip_suffix(suffix.as_str()).map(str::to_string);
        if task {
            let t = self.tasks?;
            t.iter()
                .find(|(k, td)| k.ends_with(suffix.as_str()) && td.span == span)
                .and_then(|(k, _)| owner(k))
        } else {
            let f = self.functions?;
            f.iter()
                .find(|(k, fd)| k.ends_with(suffix.as_str()) && fd.span == span)
                .and_then(|(k, _)| owner(k))
        }
    }

    /// §26.3: the part of `inlined_callee_pkg` that searches no table: `P` of
    /// a `P::name` key, or the package that owns the bare name, when its
    /// `P::name` entry is this very declaration.
    pub(super) fn owner_of_callee(
        &self,
        name: &str,
        span: crate::ast::Span,
        task: bool,
    ) -> Option<String> {
        if let Some((pkg, _)) = name.rsplit_once("::") {
            return Some(pkg.to_string());
        }
        let pkg = self.pkg_callee_owners?.get(name)?;
        let key = format!("{pkg}::{name}");
        let declared = if task {
            self.tasks?.get(&key)?.span
        } else {
            self.functions?.get(&key)?.span
        };
        (declared == span).then(|| pkg.clone())
    }

    /// §26.3: is `n`, read bare in the package body that `fn_is_pure_in_ext`
    /// is walking, that package's own parameter? The inlined body reads it so
    /// (`own_pkg_key`).
    pub(super) fn purity_pkg_param(&self, n: &str) -> bool {
        let pkg = self.purity_pkg.borrow();
        let params = self.method_pkg.as_ref().map(|(_, p)| *p).or(self.params);
        pkg.as_deref()
            .zip(params)
            .is_some_and(|(pkg, params)| params.contains_key(format!("{pkg}::{n}").as_str()))
    }

    /// §13.4, §23.6: whether `name`, a bare name in the body of a module-scope
    /// helper compiled in free-function mode, is a variable of the helper's
    /// own instance (or of the instance of a helper inlined into it). The
    /// elaborator materializes such a body with every name its module
    /// declares spelled with the instance path (`top.u.cnt`), the spelling
    /// the interpreter resolves too, so the exact signal-table key names the
    /// very storage the interpreted body would use.
    /// Top-level helpers also admit unqualified signals when the declaration
    /// confirms a supported type. Package functions keep their own storage.
    pub(super) fn module_helper_owns(&self, name: &str) -> bool {
        use crate::ast::types::DataType;
        // §7.4.1: a plain signal load lacks the element stride of a
        // multidimensional packed array or a typedef with packed dimensions.
        let plain_signal = match self.root_helper_decls.and_then(|decls| decls.get(name)) {
            Some(DataType::IntegerAtom { .. }) => true,
            Some(DataType::IntegerVector { dimensions, .. }) => dimensions.len() <= 1,
            _ => false,
        };
        if plain_signal
            && self.inlining_stack.is_empty()
            && !name.contains(['.', ':'])
            && self.signal_name_to_id.contains_key(name)
            && !self.is_dynamic_collection(name)
            && !self.assoc_arrays.is_some_and(|m| m.contains_key(name))
        {
            return true;
        }
        let Some(own) = self
            .module_helper_scope
            .as_deref()
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        if self.method_class.as_deref() != Some("__free_fn__")
            || name.contains("::")
            || self.inline_pkg_stack.iter().any(Option::is_some)
        {
            return false;
        }
        let Some((scope, leaf)) = name.rsplit_once('.') else {
            return false;
        };
        if leaf.is_empty() {
            return false;
        }
        let owner = scope == own
            || self
                .inlining_stack
                .iter()
                .any(|callee| callee.rsplit_once('.').is_some_and(|(s, _)| s == scope));
        owner && self.signal_name_to_id.get(name).is_some()
    }

    /// §23.8: the function-table key of a hierarchical call `u.f(...)` (or
    /// `u.v.f(...)`) made directly in the body of a module-scope helper: a
    /// subroutine of an instance below the helper's. Resolved in the order
    /// the interpreter's scoped dispatch uses: the path as written, then
    /// under the helper's scope and each enclosing one. A first segment
    /// naming a local, a formal or a class handle stays with the interpreter.
    pub(super) fn module_helper_callee(&self, func: &Expression) -> Option<String> {
        fn segments<'e>(e: &'e Expression, out: &mut Vec<&'e str>) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => {
                    if h.root.is_some()
                        || h.path
                            .iter()
                            .any(|s| !s.selects.is_empty() || s.name.name.contains("::"))
                    {
                        return false;
                    }
                    out.extend(h.path.iter().map(|s| s.name.name.as_str()));
                    true
                }
                ExprKind::MemberAccess(m) => {
                    if !segments(&m.expr, out) || m.member.name.contains("::") {
                        return false;
                    }
                    out.push(m.member.name.as_str());
                    true
                }
                _ => false,
            }
        }
        // §23.8: class methods may name a fully qualified module function.
        // Only module helpers have a relative instance scope.
        let own = self.module_helper_scope.as_deref().unwrap_or("");
        if !self.method_mode
            || (self.free_function_mode && self.method_class.as_deref() != Some("__free_fn__"))
            || !self.inlining_stack.is_empty()
        {
            return None;
        }
        let mut path = Vec::new();
        if !segments(func, &mut path) || path.len() < 2 {
            return None;
        }
        let first = path[0];
        if self.class_shadow_names.contains(first)
            || self.local_var_regs.contains_key(first)
            || self.local_array_regs.contains_key(first)
            || self.local_var_array.contains_key(first)
            || self.method_bound_names.contains(first)
            || self.method_handle_names.contains(first)
            || self.string_formal_names.contains(first)
        {
            return None;
        }
        let functions = self.functions?;
        let joined = path.join(".");
        if functions.contains_key(joined.as_str()) {
            return Some(joined);
        }
        if path.len() > 2 && self.top_module_name.as_deref() == Some(first) {
            let suffix = path[1..].join(".");
            if functions.contains_key(suffix.as_str()) {
                return Some(suffix);
            }
        }
        let mut scope = own;
        while !scope.is_empty() {
            let key = format!("{scope}.{joined}");
            if functions.contains_key(key.as_str()) {
                return Some(key);
            }
            scope = scope.rsplit_once('.').map_or("", |(p, _)| p);
        }
        None
    }

    /// §26.3: the package whose names a bare name in the code being
    /// compiled resolves in first, and the table holding its `pkg::name`
    /// parameters: the innermost inlined callee's package, else the package
    /// of the method-mode body. `None` in module code and in a callee
    /// declared outside a package.
    fn own_pkg_scope(&self) -> Option<(&str, &'a HashMap<String, Value>)> {
        let params = match &self.method_pkg {
            Some((_, params)) => *params,
            None => self.params?,
        };
        let pkg = match self.inline_pkg_stack.last() {
            Some(callee_pkg) => callee_pkg.as_deref()?,
            None => self.method_pkg.as_ref()?.0.as_str(),
        };
        Some((pkg, params))
    }

    /// `own_pkg_key` when it names a parameter: its key and value.
    fn own_pkg_param(&self, hier: &HierarchicalIdentifier) -> Option<(String, &'a Value)> {
        let key = self.own_pkg_key(hier)?;
        let (_, params) = self.own_pkg_scope()?;
        let value = params.get(key.as_str())?;
        Some((key, value))
    }

    /// `e` with its root spelled `P::name` when `own_pkg_key` answers it, so
    /// a select or member of the parameter takes the qualified name's shape.
    pub(super) fn own_pkg_qualified(&self, e: &Expression) -> Option<Expression> {
        self.own_pkg_scope()?;
        let mut root = e;
        loop {
            match &root.kind {
                ExprKind::Index { expr, .. } => root = expr,
                ExprKind::RangeSelect(__z) => root = &__z.expr,
                ExprKind::MemberAccess(__z) => root = &__z.expr,
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &root.kind else {
            return None;
        };
        let key = self.own_pkg_key(h)?;
        let mut q = e.clone();
        let mut root = &mut q;
        loop {
            root = match &mut root.kind {
                ExprKind::Index { expr, .. } => { &mut **expr },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &mut bx_range_select.expr; &mut **expr },
            ExprKind::MemberAccess(bx_member_access) => { let expr = &mut bx_member_access.expr; &mut **expr },
                ExprKind::Ident(h) => {
                    h.path[0].name.name = key;
                    h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    h.cached_resolved_name = crate::ast::cache::NameCache::new();
                    h.bound = crate::ast::binding::Bound::UNSET;
                    return Some(q);
                }
                _ => return None,
            };
        }
    }

    /// Whether `name` is a variable or net of the design, or an array of them,
    /// and not the placeholder signal that a parameter has.
    fn is_design_variable(&self, name: &str) -> bool {
        (self.signal_name_to_id.contains_key(name)
            || self.arrays.contains_key(name)
            || self.multi_dim_arrays.is_some_and(|m| m.contains(name)))
            && !self.params.is_some_and(|p| p.contains_key(name))
    }

    /// §23.9: what `raw`, a name without a root mark, is in the scope of the
    /// code itself, which comes before every scope farther out:
    /// - `Some(Some(value))`: a constant of the scope;
    /// - `Some(None)`: a variable or net of the scope, which hides a parameter
    ///   of the same name in the top module, a package or another instance;
    /// - `None`: neither, or the code has no scope of its own. Also None in
    ///   package code (§26.3), which does not see the names of the scope that
    ///   it is compiled in.
    fn own_scope_constant(&self, raw: &str) -> Option<Option<&'a Value>> {
        let params = self.params?;
        let scope = self.scope_hint.as_ref().filter(|s| !s.is_empty())?;
        if self.own_pkg_scope().is_some() {
            return None;
        }
        with_dotted(scope, raw, |key| match params.get(key) {
            Some(value) => Some(Some(value)),
            None => self.is_design_variable(key).then_some(None),
        })
    }

    /// Whether `name` is a formal, a local or a loop variable of the code
    /// being compiled, or a property of its class. The body of an inlined call
    /// has formals and locals of its own; the other tables are its caller's.
    pub(super) fn frame_hides(&self, name: &str) -> bool {
        self.local_var_regs.contains_key(name)
            || self.local_var_array.contains_key(name)
            || self.local_array_regs.contains_key(name)
            || self.local_var_struct.contains_key(name)
            || self.local_var_struct_elems.contains_key(name)
            || self.decl_local_regs.contains(name)
            || (self.inlining_stack.is_empty()
                && (self.for_loop_var_ids.contains_key(name) || self.frame_binds(name)))
    }

    /// §23.9: whether `hier` names a variable, or a member of one, that hides
    /// the constants declared farther out: a name of the compiled frame
    /// (`frame_hides`), or a variable or net of the code's own scope.
    pub(super) fn names_closer_variable(&self, hier: &HierarchicalIdentifier) -> bool {
        let Some(first) = hier.path.first().filter(|_| hier.root.is_none()) else {
            return false;
        };
        let first = first.name.name.as_str();
        if !hier.module_scoped && self.frame_hides(first) {
            return true;
        }
        // A constant of the whole name (`u1.P`) comes before a variable `u1`.
        match self.own_scope_constant(&Self::hier_raw_cow(hier)) {
            Some(constant) => constant.is_none(),
            None => matches!(self.own_scope_constant(first), Some(None)),
        }
    }

    /// The value of the parameter, enum label or other constant that `hier`
    /// names. None when it names no constant, and when a variable or net that
    /// is declared closer to the code hides the constant (§23.9): the name is
    /// then read at run time.
    pub(super) fn lookup_param_value(&self, hier: &HierarchicalIdentifier) -> Option<Value> {
        // §23.9: a loop-local index hides a module parameter of the same name.
        // Only the typed loop binding may supply its value during unrolling.
        if hier.root.is_none()
            && let [seg] = hier.path.as_slice()
            && self.local_const_vars.contains_key(&seg.name.name)
        {
            return None;
        }
        if let Some(value) = self.method_enum_constant(hier) {
            return Some(value);
        }
        if self.names_closer_variable(hier) {
            return None;
        }
        if let Some((_, value)) = self.own_pkg_param(hier)
            && hier.path[0].selects.is_empty()
        {
            return Some(value.clone());
        }
        let params = self.params?;
        let raw = Self::hier_raw_cow(hier);
        let raw: &str = &raw;
        if hier.root.is_none()
            && let Some(Some(own)) = self.own_scope_constant(raw)
        {
            return Some(own.clone());
        }
        if let Some(v) = params.get(raw) {
            return Some(v.clone());
        }
        // §26.3: in the body of an inlined `pkg::f`, a bare name with no bare
        // parameter entry is `pkg`'s own parameter.
        if hier.root.is_none()
            && let [seg] = hier.path.as_slice()
            && seg.selects.is_empty()
            && let Some((pkg, _)) = self.inlining_stack.last().and_then(|n| n.rsplit_once("::"))
            && let Some(v) = params.get(format!("{pkg}::{}", seg.name.name).as_str())
        {
            return Some(v.clone());
        }
        // §26.3: `pkg::P` (a two-segment path) is the package's own
        // parameter, keyed `pkg::P`; the suffix match below would take any
        // bare `P` — another package's, imported here.
        if hier.root.is_none()
            && hier.path.len() == 2
            && hier.path.iter().all(|s| s.selects.is_empty())
        {
            let q = format!("{}::{}", hier.path[0].name.name, hier.path[1].name.name);
            if let Some(v) = params.get(q.as_str()) {
                return Some(v.clone());
            }
            // §26.3: a package ENUM member has no parameter entry under its
            // qualified spelling; take it from the enum table before any
            // bare fallback can pick another package's member.
            if let Some(v) = self.pkg_enum_const_of(hier) {
                return Some(v);
            }
        }
        if let Some(scope) = &self.scope_hint {
            if let Some(v) = with_dotted(scope, raw, |k| params.get(k).cloned()) {
                return Some(v);
            }
        }
        if hier.path.len() == 1 {
            if let Some(v) = params.get(&hier.path[0].name.name) {
                return Some(v.clone());
            }
        }
        // A variable that the name spells in full, or a member of one, is not
        // a parameter of another instance, which the match below would find.
        if self.is_design_variable(raw)
            || (hier.path.len() > 1 && self.is_design_variable(&hier.path[0].name.name))
        {
            return None;
        }
        // Suffix-match: bare `CARRY_CHAIN` may be stored as
        // `top.uut.picorv32_core.pcpi_mul.CARRY_CHAIN`. Only accept if a
        // single param key matches — multiple matches are ambiguous.
        //
        // Any match in either direction shares the LAST dotted segment with
        // `raw`, so the leaf index narrows the scan to same-leaf keys.
        let is_match = |name: &str| -> bool {
            let raw_has_key_suffix = raw.len() >= name.len()
                && raw.ends_with(name)
                && (raw.len() == name.len() || raw.as_bytes()[raw.len() - name.len() - 1] == b'.');
            let key_has_raw_suffix = name.len() >= raw.len()
                && name.ends_with(raw)
                && (name.len() == raw.len() || name.as_bytes()[name.len() - raw.len() - 1] == b'.');
            raw_has_key_suffix || key_has_raw_suffix
        };
        let mut found: Option<&Value> = None;
        if let Some(idx) = self.param_leaf_idx {
            let leaf = raw.rsplit('.').next().unwrap_or(raw);
            for name in idx.get(leaf).map(|v| v.as_slice()).unwrap_or(&[]) {
                if is_match(name) {
                    if found.is_some() {
                        return None;
                    }
                    found = params.get(name);
                }
            }
        } else {
            for (name, value) in params {
                if is_match(name) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(value);
                }
            }
        }
        found.cloned()
    }

    /// Whether the code being compiled is the body of a subroutine, inlined or
    /// compiled on its own.
    pub(super) fn in_subroutine(&self) -> bool {
        self.method_mode || !self.inlining_stack.is_empty()
    }

    /// §7.2, §23.6: the signal, and its name, that a member access in a
    /// subroutine body names: a member of an unpacked-struct variable (`lv.f`)
    /// or a signal of an instance or interface (`bus.data`). Other code has the
    /// dotted identifier, which `lookup_signal_id` finds. None when the
    /// subroutine binds the base name.
    pub(super) fn member_signal(&self, e: &Expression) -> Option<(usize, String)> {
        let ExprKind::MemberAccess(m) = &e.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &m.expr.kind else {
            return None;
        };
        let [base] = h.path.as_slice() else {
            return None;
        };
        if self.in_subroutine() && self.frame_binds(&base.name.name) {
            return None;
        }
        let name = cat_dot(&base.name.name, &m.member.name);
        self.lookup_signal_id_by_name(&name).map(|id| (id, name))
    }

    pub(super) fn expr_to_signal_id(&self, expr: &Expression) -> Option<usize> {
        if let Some(k) = self.own_package_var(expr, false) {
            return self.lookup_signal_id_by_name(&k);
        }
        match &expr.kind {
            ExprKind::Ident(hier) => {
                // class-perf method mode, §8.10 scope order: a bare Ident in
                // a method body resolves in the CLASS scope first — it must
                // never name a module signal behind the method's back (a
                // `c++` on a class member once silently incremented a
                // same-named module variable instead). Class-scope names
                // take their own Load/StoreClassMember paths; shadow names
                // without a loadable path keep the all-or-nothing bail.
                if self.method_mode
                    && hier.root.is_none()
                    && hier.path.len() == 1
                    && hier.path[0].selects.is_empty()
                    && self
                        .class_shadow_names
                        .contains(hier.path[0].name.name.as_str())
                {
                    return None;
                }
                self.lookup_signal_id(hier)
            }
            ExprKind::Paren(inner) => self.expr_to_signal_id(inner),
            _ => None,
        }
    }
}

impl BytecodeCompiler<'_> {
    // §26.3: elaboration retains a qualified key on collisions. Only
    // consult a bare key for the declaring package of the active method.
    pub(super) fn own_package_var(&self, e: &Expression, array: bool) -> Option<String> {
        if !self.method_mode || !self.inlining_stack.is_empty() {
            return None;
        }
        let ExprKind::MemberAccess(m) = &e.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &m.expr.kind else {
            return None;
        };
        let (pkg, params) = self.method_pkg.as_ref()?;
        if !m.scoped
            || h.path.len() != 1
            || !h.path[0].selects.is_empty()
            || &h.path[0].name.name != pkg
        {
            return None;
        }
        let name = &m.member.name;
        let qualified = format!("{pkg}::{name}");
        if params.contains_key(&qualified) {
            return None;
        }
        [qualified, name.clone()].into_iter().find(|k| {
            if array {
                self.assoc_arrays.is_some_and(|a| a.contains_key(k))
                    && self.assoc_elem_widths.is_some_and(|a| a.contains_key(k))
            } else {
                self.lookup_signal_id_by_name(k).is_some()
                    && !self.assoc_arrays.is_some_and(|a| a.contains_key(k))
            }
        })
    }
}
