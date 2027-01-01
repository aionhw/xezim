//! Simulator compiled methods.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// Direct calls omit the method frame. In particular, %m must see
/// the callee's own lexical scope, even after the direct-call cache warms.
fn needs_method_frame(insn: &super::bytecode::Insn) -> bool {
    use super::bytecode::{FmtSeg, Insn};
    match insn {
        Insn::CallStaticScoped(call) => matches!(
            call.receiver, super::bytecode::StaticReceiver::SpecializedMembers(..)
        ),
        Insn::EvalExprFallback(..)
        | Insn::StmtFallback(..)
        | Insn::TriggerMember(..)
        | Insn::ConcatMemberQueues(..)
        | Insn::StoreDynElem(..)
        | Insn::LoadProcessLocal(..)
        // §6.21: frame arrays belong to the full activation route.
        | Insn::FrameArray(..)
        | Insn::Cast(..) => true,
        Insn::Format(_, fmt) => fmt.segs.iter().any(|seg| matches!(seg, FmtSeg::Scope)),
        _ => false,
    }
}

/// Name prefix of a compiled caller's frame temp bound to a non-input
/// `string` formal (`vm_args_with_writeback`); other temps are `\0vmarg<i>`.
pub(super) const VM_STRING_TEMP: &str = "\u{0}vmstr";

/// The argument positions `vm_args_with_writeback` bound as frame temps, and
/// which of those are `string` temps, for `vm_drain_arg_temps`. A position
/// past 63 sets `wide`, and the drain looks its temp up by name.
#[derive(Clone, Copy, Default)]
pub(super) struct VmArgTemps {
    temps: u64,
    strings: u64,
    wide: bool,
}

impl VmArgTemps {
    pub(super) fn any(self) -> bool {
        self.temps != 0 || self.wide
    }
}

impl Simulator {
    pub(super) fn class_value_param_names(&self, cname: &str) -> Vec<String> {
        let mut out = Vec::new();
        let cd = match self.module.classes.get(cname) {
            Some(cd) => cd,
            None => return out,
        };
        for p in cd.param_order.iter() {
            if !cd.type_param_names.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }
    pub(super) fn class_scoping_shadow_names(&self, cname: &str) -> HashSet<String> {
        let mut names = HashSet::default();
        let mut seen = HashSet::default();
        // Walk the method-class + enclosing chain, then their extends chains.
        let mut chain: Vec<String> = Vec::new();
        let mut cur = cname.to_string();
        loop {
            let Some(cd) = self.module.classes.get(&cur) else {
                break;
            };
            chain.push(cur.clone());
            match &cd.enclosing {
                Some(e) => cur = e.clone(),
                None => break,
            }
            if !seen.insert(cur.clone()) {
                break;
            }
        }
        // Also fold in each class's `extends` base chain (base members are
        // visible and could shadow a module name too).
        let mut all = chain.clone();
        let mut i = 0;
        while i < all.len() {
            let cn = all[i].clone();
            if let Some(cd) = self.module.classes.get(&cn) {
                if let Some(b) = &cd.extends {
                    if !seen.contains(b) && !all.contains(b) {
                        all.push(b.clone());
                    }
                }
            }
            i += 1;
        }
        for cn in &all {
            if let Some(cd) = self.module.classes.get(cn) {
                names.extend(cd.properties.keys().cloned());
            }
        }
        names
    }

    /// §8.14: a bare property must have one instance declaration on
    /// the chain and no redeclaration in any possible derived receiver.
    /// Unrelated classes with the same spelling do not affect its slot.
    fn bare_class_member_names(
        &self,
        cname: &str,
        loadable: &HashSet<String>,
        subclasses: &HashMap<String, Vec<String>>,
    ) -> HashSet<String> {
        let mut seen = HashSet::default();
        let mut names = HashSet::default();
        let mut declared = HashSet::default();
        let mut cur = Some(cname);
        while let Some(name) = cur {
            let Some(cd) = self.module.classes.get(name) else { break };
            if !seen.insert(name) {
                break;
            }
            for p in cd.properties.keys() {
                if !loadable.contains(p) {
                    continue;
                }
                if !declared.insert(p.as_str()) {
                    names.remove(p);
                } else if !cd.static_properties.contains(p) {
                    names.insert(p.clone());
                }
            }
            cur = cd.extends.as_deref();
        }
        if names.is_empty() || !subclasses.contains_key(cname) {
            return names;
        }
        let mut stack = vec![cname];
        while let Some(parent) = stack.pop() {
            let Some(children) = subclasses.get(parent) else { continue };
            for child in children {
                if !seen.insert(child.as_str()) {
                    continue;
                }
                for p in self.module.classes[child].properties.keys() {
                    names.remove(p);
                }
                if names.is_empty() {
                    return names;
                }
                stack.push(child);
            }
        }
        names
    }

    pub(super) fn resolve_type_param_class_for(
        &self,
        handle: usize,
        cname: &str,
        dt: &DataType,
    ) -> Option<String> {
        let crate::ast::types::DataType::TypeReference {
            name, dimensions, ..
        } = dt
        else {
            return None;
        };
        if !dimensions.is_empty() {
            return None;
        }
        let tp = &name.name.name;
        let mut cur = Some(cname.to_string());
        let mut seen = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn.clone()) {
                break;
            }
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            if cd.type_param_names.iter().any(|p| p == tp) {
                let bound = if handle != 0 {
                    self.obj_type_param(handle, &cn, tp)
                } else {
                    self.resolve_type_param_binding(tp)
                };
                if let Some(b) = bound {
                    let b = b.trim();
                    if self.module.classes.contains_key(b) {
                        return Some(b.to_string());
                    }
                    if let Some((_, rhs)) = b.rsplit_once("::")
                        && self.module.classes.contains_key(rhs)
                    {
                        return Some(rhs.to_string());
                    }
                    if let Some((base, _)) = b.split_once('#') {
                        let base = base.trim();
                        if self.module.classes.contains_key(base) {
                            return Some(base.to_string());
                        }
                    }
                }
            }
            cur = cd.extends.clone();
        }
        None
    }

    pub(super) fn instance_prop_is_vif_capable(
        &self,
        handle: usize,
        cd: &xezim_core::elaborate::ElaboratedClass,
        cur_class: &str,
        p: &str,
    ) -> bool {
        if !Self::static_is_vif_capable(cd, p) {
            return false;
        }
        if handle == 0 || cd.static_properties.contains(p) || cd.virtual_iface_properties.contains_key(p) {
            return true;
        }
        if let Some(crate::ast::types::DataType::TypeReference {
            name, dimensions, ..
        }) = cd.property_types.get(p)
            && dimensions.is_empty()
            && cd.type_param_names.contains(&name.name.name)
            && let Some(bound) = self.obj_type_param(handle, cur_class, &name.name.name)
        {
            let b = bound.trim();
            if b.starts_with("virtual") {
                return true;
            }
            let base = b.split('#').next().unwrap_or(b).trim();
            if self.module.interfaces.contains(base) {
                return true;
            }
            return false;
        }
        true
    }

    /// class-perf: chain property names the compiled path must NOT lower to
    /// LoadClassMember/StoreClassMember. The heap only faithfully holds plain
    /// integral scalars and class handles; array/queue/assoc properties are
    /// keyed in their own tables, and unpacked-struct/string/real members
    /// need element-wise or text semantics the bytecode lacks. Loading such
    /// a member compiled to a bare-key heap read returned garbage (regression:
    /// array_equality_class — every `sa == rhs.sa` compared two zeros "equal").
    /// The caller merges these into the shadow-bail set so any reference bails
    /// to the AST path.
    pub(super) fn class_nonloadable_member_names_for(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let mut bad: HashSet<String> = HashSet::default();
        let mut seen: HashSet<String> = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.properties.keys().chain(cd.static_properties.iter()) {
                // Statics/localparams: per-class (or per-specialization)
                // cells the compiled path cannot address — always bail.
                // Arrays/queues/assoc: keyed in their own tables, not the
                // heap slot a bare-key LoadClassMember would read.
                let unpacked = cd.static_properties.contains(p)
                    || cd.array_properties.contains_key(p)
                    || cd.queue_properties.contains_key(p)
                    || cd.assoc_properties.contains_key(p);
                let integral_or_handle = cd
                    .property_types
                    .get(p)
                    .map(|dt| {
                        // Named events must never lower to LoadClassMember/StoreClassMember.
                        !self.class_dt_is_event(&cur, dt)
                            && !self.event_param_prop(&cur, p, dt)
                            && (
                                // Step 6: enum-typed properties are integral heap
                                // Values (width of the enum's base) — loadable.
                                self.scalar_formal_integral(dt).is_some()
                                    || self.typeref_names_class(dt)
                                    || self.typeref_names_enum(dt)
                                    // class-perf (uvm_lru_cache::get): a member typed
                                    // by a TypeReference that plan time cannot resolve
                                    // (a TYPE PARAMETER — `DATA_T data;` in
                                    // uvm_lru_cache_node — or a parameterized-class
                                    // alias) is still a plain heap slot.
                                    || matches!(dt, crate::ast::types::DataType::TypeReference { .. })
                            )
                    })
                    // Unknown type (missing property_types entry): assume the
                    // safe side and refuse to lower.
                    .unwrap_or(false);
                // Virtual interfaces carry an instance-name binding outside
                // the heap Value. A typedef or type parameter may hide that
                // shape; copying the numeric cell alone loses the binding.
                // This admission set is shared across specializations, so a
                // type parameter that may carry a vif must keep the AST path.
                let vif_capable = self.instance_prop_is_vif_capable(handle, cd, &cur, p);
                // §7.2.2, §8.5: an unpacked struct named through a typedef
                // (or a type parameter bound to one) is a TypeReference the
                // arm above admits, but its members are separate cells only
                // the interpreter gathers and spreads; one heap slot moved
                // nothing on `dst = src;`.
                let struct_typed = integral_or_handle
                    && matches!(
                        cd.property_types.get(p),
                        Some(crate::ast::types::DataType::TypeReference { .. })
                    )
                    && self.prop_type_is_unpacked_struct(handle, cd, &cur, p);
                if unpacked || vif_capable || !integral_or_handle || struct_typed {
                    bad.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        bad
    }

    /// §7.2.2, §8.5: whether property `p` of `cd` (a class of `cur_class`'s
    /// chain) is an unpacked struct, or a collection of them: its declared
    /// type through the class's own typedefs, then the design's, and for a
    /// type parameter the binding of the object `handle` (0: no object, the
    /// parameter stays unknown and is not claimed).
    pub(super) fn prop_type_is_unpacked_struct(
        &self,
        handle: usize,
        cd: &xezim_core::elaborate::ElaboratedClass,
        cur_class: &str,
        p: &str,
    ) -> bool {
        let Some(dt) = self.class_prop_decl_type(cd, p) else {
            return false;
        };
        let is_struct = |dt: &DataType| matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if Self::spreads_member_wise(su));
        if let DataType::TypeReference {
            name, dimensions, ..
        } = dt
            && dimensions.is_empty()
            && !name.has_scope()
            && cd.type_param_names.contains(&name.name.name)
        {
            if handle == 0 {
                return false;
            }
            return self
                .obj_type_param(handle, cur_class, &name.name.name)
                .and_then(|b| self.module.typedef_types.get(b.trim()))
                .is_some_and(is_struct);
        }
        is_struct(dt)
    }

    /// The properties of `cname`'s chain, static or not, scalar or
    /// collection, whose type is an unpacked struct
    /// (`prop_type_is_unpacked_struct`).
    pub(super) fn class_unpacked_struct_member_names(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut cur = Some(cname.to_string());
        let mut guard = 0;
        while let Some(cn) = cur
            && guard < 64
        {
            guard += 1;
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            for p in cd.property_types.keys() {
                if !out.contains(p) && self.prop_type_is_unpacked_struct(handle, cd, &cn, p) {
                    out.insert(p.clone());
                }
            }
            cur = cd.extends.clone();
        }
        out
    }

    /// Widths of each integral member cell (`<prop>.<member>`) of the
    /// UNPACKED-STRUCT instance properties declared by `cname`'s chain, for
    /// the struct-member fast path (`p.a` → `ClassMemberRef::struct_cell`).
    /// Only members with a fully static, integral width are admitted: the
    /// width drives the aggregate-cell `resize_for_assign`, so a string,
    /// real, class-handle, unpacked (array or struct) or parameter-sized
    /// member (whose width depends on an instance's type binding) is
    /// excluded — those stay on the AST path.
    pub(super) fn struct_cell_widths(
        &self,
        cname: &str,
    ) -> HashMap<String, (u32, bool)> {
        use crate::ast::types::DataType;
        let mut out = HashMap::default();
        // §8.25: these facts serve every specialization, and a member typed
        // or sized by a class parameter has each specialization's width
        // (`struct { T a; }`, `logic [W-1:0] a`); the AST path lays the
        // struct out per object.
        let mut chain = Some(cname);
        for _ in 0..64 {
            let Some(cd) = chain.and_then(|c| self.module.classes.get(c)) else {
                break;
            };
            if !cd.param_order.is_empty() || !cd.type_param_names.is_empty() {
                return out;
            }
            chain = cd.extends.as_deref();
        }
        let mut cur = Some(cname.to_string());
        let mut guard = 0;
        while let Some(cn) = cur
            && guard < 64
        {
            guard += 1;
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            for (p, dt) in cd.property_types.iter() {
                // Statics live in the class-static store, not an instance's
                // unslotted side map — a struct-cell read/write through `this`
                // would miss them. Exclude (`cd.static_properties`).
                if cd.static_properties.contains(p) {
                    continue;
                }
                // Only the DECLARING class admits a cell; a derived shadow
                // with the same `<prop>.<member>` key is skipped by the
                // `contains_key` guard below.
                let resolved = self.resolve_dt_ref(dt);
                let DataType::Struct(su) = resolved else {
                    continue;
                };
                if !Self::spreads_member_wise(su) {
                    continue; // packed structs / unions are not member cells
                }
                for m in &su.members {
                    for d in &m.declarators {
                        let mname = d.name.name.as_str();
                        let key = format!("{}.{}", p, mname);
                        if out.contains_key(&key) {
                            continue;
                        }
                        // An integral scalar only (§7.2): a member with
                        // unpacked dimensions, its own or a typedef's, or of
                        // an unpacked struct, class, string or real type is
                        // not one cell.
                        if !d.dimensions.is_empty()
                            || self.type_is_unpacked_collection(&m.data_type)
                            || !Self::integral_dt(self.resolve_dt_ref(&m.data_type))
                        {
                            continue;
                        }
                        let w = super::elaborate::resolve_type_width(
                            &m.data_type,
                            Some(&self.module.parameters),
                            Some(&self.module.typedefs),
                        );
                        if w > 0 {
                            let signed = super::elaborate::is_type_signed_resolved(
                                &m.data_type,
                                &self.module.typedef_types,
                            );
                            out.insert(key, (w, signed));
                        }
                    }
                }
            }
            cur = cd.extends.clone();
        }
        out
    }

    /// §8.25: when `dt` names a TYPE parameter of `cname` (`KEY`, `T`), what
    /// the active specialization binds it to — a `string` or a class — or
    /// None (unbound, integral, or not a type parameter). A compiled-method
    /// plan is keyed by specialization, so the binding is fixed for it.
    pub(super) fn type_param_binding_kind(
        &self,
        cname: &str,
        dt: &DataType,
    ) -> Option<TypeParamKind> {
        let DataType::TypeReference {
            name, dimensions, ..
        } = dt
        else {
            return None;
        };
        if !dimensions.is_empty() || !name.scopes.is_empty() {
            return None;
        }
        let base = cname.split('#').next().unwrap_or(cname);
        let cd = self.module.classes.get(base)?;
        if !cd.type_param_names.iter().any(|t| *t == name.name.name) {
            return None;
        }
        let bound = self.resolve_type_param_binding(&name.name.name)?;
        let bound = bound.trim();
        if bound == "string" {
            return Some(TypeParamKind::Str);
        }
        let class = bound.split('#').next().unwrap_or(bound).trim();
        self.module
            .classes
            .contains_key(class)
            .then_some(TypeParamKind::Class)
    }

    /// §13.5.1, §13.5.2: does `body` use the formal `name` only as a bare,
    /// whole argument of subroutine calls (`f(t)`, `h.m(t)`), and declare
    /// nothing of that name? Such a formal never has to live in a register:
    /// each call's binder reads it from the activation frame by name.
    /// Anything the scan cannot account for (a member select, an
    /// assignment, a `with` clause, ...) answers no.
    pub(super) fn formal_only_passed_whole(body: &[Statement], name: &str) -> bool {
        let mut scan = crate::compiler::fb_scan::FbScan::new(None);
        scan.reads_returns = true;
        scan.count_uses = true;
        for st in body {
            scan.stmt(st);
        }
        scan.bad.is_none()
            && !scan.decls.iter().any(|d| d == name)
            && scan
                .uses
                .iter()
                .find(|u| u.0 == name)
                .is_none_or(|u| u.1 == u.2)
    }

    /// §7.2, §13.5.2: the scalar leaves of the unpacked struct `su` bound
    /// member-wise to the formal `prefix`, as (frame key, kind), spelled as
    /// the binder keys them (`bind_unpacked_struct_arg`: `t.a`, nested
    /// `t.inner.a`). A leaf is a `real`/`realtime`, a `string`, an integer
    /// atom, an integer vector with at most one `[N-1:0]` range, or a class
    /// handle (§8.4; only compared, see `struct_formal_leaves`). Anything
    /// else (an unpacked or dynamic member, an enum, a packed struct or
    /// union, a `shortreal`) is left out, so a body that reads it keeps the
    /// interpreter.
    pub(super) fn struct_formal_scalar_leaves(
        &self,
        prefix: &str,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
        out: &mut Vec<(String, super::bytecode::LocalKind)>,
    ) {
        if depth > 8 {
            return;
        }
        for m in &su.members {
            let nested = self.unpacked_struct_of(&m.data_type);
            for md in &m.declarators {
                if !self.member_dims(&m.data_type, &md.dimensions).is_empty() {
                    continue;
                }
                let key = format!("{prefix}.{}", md.name.name);
                match &nested {
                    Some(inner) => self.struct_formal_scalar_leaves(&key, inner, depth + 1, out),
                    None => {
                        if let Some(kind) = self.struct_leaf_kind(&m.data_type) {
                            out.push((key, kind));
                        }
                    }
                }
            }
        }
    }

    /// The register kind of a struct leaf of type `dt` (see
    /// `struct_formal_scalar_leaves`), or None when it is not a scalar the
    /// method compiler types. The width is the binder's
    /// (`resolve_type_width`); a resolved type whose own width disagrees
    /// (dimensions on a typedef use) is refused.
    fn struct_leaf_kind(&self, dt: &DataType) -> Option<super::bytecode::LocalKind> {
        use super::bytecode::LocalKind;
        use crate::ast::types::{
            IntegerAtomType as A, IntegerVectorType as V, PackedDimension as P, RealType as R,
            Signing as Sg, SimpleType as St,
        };
        // §8.4: a class handle. Checked before `resolve_dt_ref`, which a
        // forward typedef (`typedef class c;`) would send elsewhere.
        if self.typeref_names_class(dt) {
            return Some(LocalKind::Handle);
        }
        let width = resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        match self.resolve_dt_ref(dt) {
            DataType::Real {
                kind: R::Real | R::RealTime,
                ..
            } => Some(LocalKind::Real),
            DataType::Simple {
                kind: St::String, ..
            } => Some(LocalKind::Str),
            DataType::IntegerAtom { kind, signing, .. } => {
                let own = match kind {
                    A::Byte => 8,
                    A::ShortInt => 16,
                    A::Int | A::Integer => 32,
                    A::LongInt | A::Time => 64,
                };
                (width == own).then_some(LocalKind::Int {
                    width,
                    // §6.11: the atoms are signed by default, `time` is not.
                    signed: match signing {
                        Some(Sg::Signed) => true,
                        Some(Sg::Unsigned) => false,
                        None => !matches!(kind, A::Time),
                    },
                    // §6.11: `integer` and `time` are the 4-state atoms.
                    two_state: !matches!(kind, A::Integer | A::Time),
                })
            }
            DataType::IntegerVector {
                kind,
                signing,
                dimensions,
                ..
            } => {
                let c = |e| {
                    super::elaborate::const_eval_i64_with_params(e, Some(&self.module.parameters))
                };
                // §7.4.1: one `[N-1:0]` range at most, so a compiled select
                // of the leaf counts from bit 0 as the declared range does.
                let own = match dimensions.as_slice() {
                    [] => 1,
                    [P::Range { left, right, .. }] if c(right) == Some(0) => {
                        u32::try_from(c(left)?).ok()?.checked_add(1)?
                    }
                    _ => return None,
                };
                (width == own).then_some(LocalKind::Int {
                    width,
                    signed: matches!(signing, Some(Sg::Signed)),
                    two_state: matches!(kind, V::Bit),
                })
            }
            _ => None,
        }
    }

    /// §7.2, §13.5.1, §13.5.2: can the input formal `port`, bound
    /// member-wise as the unpacked struct `su`, live in the activation frame
    /// of a compiled body? Returns the leaves the body reads (empty when it
    /// only passes the formal whole to calls), or the decline reason.
    ///
    /// The binder fills one frame entry per leaf before the body runs, and
    /// the frame stays the method's own while it runs. A body that reads
    /// members (`t.a`, rewritten to the leaf keys by `struct_formal_leaves`)
    /// gets one register per leaf seeded from those entries; a write to a
    /// member then stays in its register, which is the callee's own copy
    /// (pass by value). A class-handle member is taken only as an equality
    /// operand (`t.h != null`), so its register is never written and never
    /// the base of a member access. Such a body may not also name the
    /// formal whole: a call binding it by name from the frame (`frame_args`)
    /// would see the entries, not the registers. A body that only passes the formal
    /// whole keeps the `frame_args` route alone.
    fn admit_struct_frame_formal(
        &self,
        cname: &str,
        spec_id: u32,
        port: &crate::ast::decl::FunctionPort,
        su: &crate::ast::types::StructUnionType,
        body: &[Statement],
    ) -> Result<Vec<(String, super::bytecode::LocalKind)>, &'static str> {
        let name = port.name.name.as_str();
        if port.direction != crate::ast::types::PortDirection::Input {
            return Err("formal_struct_dir");
        }
        let mut leaves = Vec::new();
        self.struct_formal_scalar_leaves(name, su, 0, &mut leaves);
        let keys: HashSet<String> = leaves.iter().map(|l| l.0.clone()).collect();
        let handles = Self::handle_leaf_keys(&leaves);
        let Some((rewritten, reads)) =
            crate::compiler::struct_formal_leaves::rewrite(body, name, &keys, &handles)
        else {
            return Err("formal_struct_key");
        };
        let mut scan = crate::compiler::fb_scan::FbScan::new(None);
        scan.reads_returns = true;
        scan.count_uses = true;
        for st in &rewritten {
            scan.stmt(st);
        }
        if scan.bad.is_some() || scan.decls.iter().any(|d| d == name) {
            return Err("formal_struct_use");
        }
        let (any, whole) = scan
            .uses
            .iter()
            .find(|u| u.0 == name)
            .map_or((0, 0), |u| (u.1, u.2));
        if any != whole || (reads > 0 && any > 0) {
            return Err("formal_struct_use");
        }
        // §8.25: subclasses without parameters of their own share
        // specialization 0 (`instance_spec_id`), so their plans could bind
        // the same formal to different structs.
        if reads > 0 && spec_id == 0 && self.class_is_parameterized(cname) {
            return Err("formal_struct_shared_spec");
        }
        Ok(leaves
            .into_iter()
            .filter(|(k, _)| {
                let local = crate::compiler::struct_formal_leaves::leaf_local_name(k);
                scan.names.iter().any(|(n, _)| *n == local)
            })
            .collect())
    }

    /// The class-handle leaves among `leaves` (frame key, kind), which the
    /// leaf rewrite takes only as equality operands.
    pub(super) fn handle_leaf_keys(
        leaves: &[(String, super::bytecode::LocalKind)],
    ) -> HashSet<String> {
        leaves
            .iter()
            .filter(|(_, kind)| matches!(kind, super::bytecode::LocalKind::Handle))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// §8.25 / §7.2: does `dt` name a TYPE parameter of `cname` that the
    /// active specialization binds to an UNPACKED struct (or tagged union),
    /// i.e. one stored member-wise? A compiled-method plan is keyed by
    /// specialization, so the answer is fixed for it.
    pub(super) fn type_param_binds_unpacked_struct(&self, cname: &str, dt: &DataType) -> bool {
        let DataType::TypeReference {
            name, dimensions, ..
        } = dt
        else {
            return false;
        };
        if !dimensions.is_empty() || !name.scopes.is_empty() {
            return false;
        }
        let base = cname.split('#').next().unwrap_or(cname);
        let Some(cd) = self.module.classes.get(base) else {
            return false;
        };
        if !cd.type_param_names.iter().any(|t| *t == name.name.name) {
            return false;
        }
        let Some(bound) = self.resolve_type_param_binding(&name.name.name) else {
            return false;
        };
        self.resolve_type_binding_dt(&bound).is_some_and(|ty| {
            matches!(self.resolve_dt_ref(&ty), DataType::Struct(su) if Self::spreads_member_wise(su))
        })
    }

    /// class-perf: does the declared return type name a CLASS type parameter
    /// (bare `T`) whose concrete binding on this specialization is `real`?
    /// The width-0 passthrough that serves class handles and generic type-
    /// parameter returns must ALSO be used for a real-bound parameter —
    /// otherwise `resolve_type_width` treats the bare `T` as an unknown
    /// typedef (width 32) and the compiled `return e` truncates a real value
    /// to int (the `P#(real)::get()` regression: 2.5 -> 3.0). The interpreter
    /// routes the same case through `concrete_ret_conv` to `RetConv::Real`.
    pub(super) fn dt_is_plain_real(dt: &DataType) -> bool {
        matches!(
            dt,
            DataType::Real {
                kind: crate::ast::types::RealType::Real | crate::ast::types::RealType::RealTime,
                ..
            }
        )
    }

    pub(super) fn param_result_is_real(&self, cname: &str, dt: &DataType) -> bool {
        let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            ..
        } = dt
        else {
            return false;
        };
        if !dimensions.is_empty() || !type_args.is_empty() || !name.scopes.is_empty() {
            return false;
        }
        let tn = name.name.name.as_str();
        let base = cname.split('#').next().unwrap_or(cname);
        let Some(cd) = self.module.classes.get(base) else {
            return false;
        };
        if !cd.type_param_names.iter().any(|t| t == tn) {
            return false;
        }
        matches!(
            self.resolve_type_param_binding(tn).as_deref(),
            Some("real") | Some("shortreal")
        )
    }

    /// §8.25 (#1824): whether type parameter `tp` on `cname` (or an ancestor)
    /// is bound on this object/specialization to `string`, `real`, `shortreal`,
    /// or `realtime` (so locals/formals of type `tp` must NOT be recorded as
    /// class-handle roots).
    fn type_param_bound_non_integral(&self, handle: usize, cname: &str, tp: &str) -> bool {
        let mut cur = Some(cname.to_string());
        let mut guard = 0;
        while let Some(cn) = cur
            && guard < 64
        {
            guard += 1;
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            if cd.type_param_names.iter().any(|p| p == tp) {
                let binding = if handle != 0 {
                    self.obj_type_param(handle, &cn, tp)
                } else {
                    self.resolve_type_param_binding(tp)
                };
                if let Some(b) = binding
                    && self.bound_non_integral_dt(&b).is_some()
                {
                    return true;
                }
            }
            cur = cd.extends.clone();
        }
        false
    }

    /// An enum-bound type parameter holds an integral enumerator value, not a
    /// heap handle, so its formals/locals must not be recorded as class-handle
    /// roots.
    fn type_param_bound_enum(&self, handle: usize, cname: &str, tp: &str) -> bool {
        let mut cur = Some(cname.to_string());
        let mut guard = 0;
        while let Some(cn) = cur
            && guard < 64
        {
            guard += 1;
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            if cd.type_param_names.iter().any(|p| p == tp) {
                let binding = if handle != 0 {
                    self.obj_type_param(handle, &cn, tp)
                } else {
                    self.resolve_type_param_binding(tp)
                };
                if let Some(b) = binding {
                    let base = b.split('#').next().unwrap_or(&b);
                    if self.module.enum_members.contains_key(base)
                        || self
                            .module
                            .typedef_types
                            .get(base)
                            .is_some_and(|dt| self.typeref_names_enum(dt))
                    {
                        return true;
                    }
                }
            }
            cur = cd.extends.clone();
        }
        false
    }

    /// §8.25: whether a function's return type is a class TYPE parameter of
    /// `cname` whose binding on the active specialization is `string`. A
    /// type parameter bound to a string is a width-0 passthrough (like a
    /// real or a class handle): its value is a byte vector whose carried
    /// width is the string length, and clamping it to the bare `T` default
    /// width (32) would truncate a compiled `return` to the trailing bytes
    /// (the `resource#(string)::read() -> ell//o` loss).
    pub(super) fn param_result_is_string(&self, cname: &str, dt: &DataType) -> bool {
        let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            ..
        } = dt
        else {
            return false;
        };
        if !dimensions.is_empty() || !type_args.is_empty() || !name.scopes.is_empty() {
            return false;
        }
        let tn = name.name.name.as_str();
        let base = cname.split('#').next().unwrap_or(cname);
        let Some(cd) = self.module.classes.get(base) else {
            return false;
        };
        if !cd.type_param_names.iter().any(|t| t == tn) {
            return false;
        }
        let Some(binding) = self.resolve_type_param_binding(tn) else {
            return false;
        };
        self.bound_type_name_is_string(binding.trim(), cd)
    }

    /// class-perf: does `dt` (a TypeReference, possibly through a typedef
    /// chain) name a CLASS in `module.classes`? Unlike `resolve_dt_ref` + a
    /// TypeReference test, this survives FORWARD typedefs (`typedef class
    /// uvm_component;` — UVM's forward declarations), which put a non-class
    /// placeholder in `typedef_types` and made `resolve_dt_ref` erase the
    /// class identity: every uvm_component/uvm_phase-returning getter then
    /// looked non-class and was skip-cached as non_scalar_ret. Each step of
    /// the walk checks the class table FIRST, so a class name short-circuits
    /// before its (placeholder) typedef entry can hide it.
    pub(super) fn typeref_names_class(&self, dt: &DataType) -> bool {
        self.typeref_class_name(dt).is_some()
    }

    /// class-perf Step 9e: the STATIC CLASS a class-typed reference names
    /// (through typedef chains), or None. Companion of `typeref_names_class`
    /// that keeps the resolved NAME so handle chains can walk it link by
    /// link.
    pub(super) fn typeref_class_name(&self, dt: &DataType) -> Option<String> {
        let mut cur = dt;
        for _ in 0..16 {
            let crate::ast::types::DataType::TypeReference { name: tn, .. } = cur else {
                return None;
            };
            // A typedef of an unpacked collection of class handles is a
            // collection, not a handle to its element class. Following only
            // typedef_types discards those unpacked dimensions.
            if self.fn_ret_coll_dims(cur).is_some() {
                return None;
            }
            if self.module.classes.contains_key(&tn.name.name) {
                return Some(tn.name.name.clone());
            }
            // class-perf P2: a PACKAGE-qualified class handle type
            // (`uvm_pkg::uvm_report_object` — the report macros' local
            // `_local_report_object_` declaration) resolves by its
            // rightmost segment against the class table.
            if let Some((_, base)) = tn.name.name.rsplit_once("::") {
                if self.module.classes.contains_key(base) {
                    return Some(base.to_string());
                }
            }
            // class-perf: a parameterized-class typedef target hoisted from a
            // class-local alias (`typedef uvm_lru_cache_node#(KEY_T,DATA_T)
            // node_type;` — the UVM LRU cache's `m_hash`/`m_begin`/`node`
            // declarations) carries its spec-args in the NAME at plan time
            // (no specialization context exists yet). The member reads off
            // such a handle (`node.data`, `node.prev.next`) only need the
            // member ADMISSION sets of the defining class, which are
            // per-class-name and inheritance-safe — strip the `#(...)`
            // fragment and resolve to the base class.
            if let Some((base, _)) = tn.name.name.split_once('#') {
                if self.module.classes.contains_key(base) {
                    return Some(base.to_string());
                }
            }
            match self.module.typedef_types.get(&tn.name.name) {
                Some(next) => cur = next,
                None => return None,
            }
        }
        None
    }

    /// class-perf Step 9e: per-class map of member name -> the member's
    /// static class type (extends-chain walked, leaf-most declarer wins).
    /// Drives TYPED handle-chain admission in the compiler: a dispatch
    /// receiver chain (`m_cb.cnt.num()`) must prove every link is
    /// class-typed. The untyped shadow-only check admitted COLLECTION
    /// members of other classes (`cnt` is inner's assoc, invisible in
    /// outer's shadow sets), lowering to a garbage LoadClassMember handle —
    /// the heartbeat regression (`uvm_heartbeat::remove` never deleted mc1).
    /// class-perf P2: method names whose return type is `string` in EVERY
    /// class that declares them (unanimous, name-global). Lets the bytecode
    /// compiler type `obj.get_full_name()` as a string CONCAT operand
    /// without per-receiver type knowledge. A name declared anywhere with a
    /// non-string return (or as a task, which has none) stays OUT — unknown,
    /// conservative, never a wrong byte-level join. Covers in-class
    /// prototypes (extern bodies match them) at any virtual level; nested
    /// classes are not walked (none in the UVM library).
    pub(super) fn class_unanimous_string_methods(&self) -> HashSet<String> {
        use crate::ast::types::DataType as DT;
        use crate::ast::types::SimpleType;
        let mut rets: HashMap<&str, bool> = HashMap::default();
        for (_, cd) in self.module.classes.iter() {
            for (_, m) in cd.methods.iter() {
                let (name, is_str) = match &m.kind {
                    crate::ast::decl::ClassMethodKind::Function(f)
                    | crate::ast::decl::ClassMethodKind::Extern(f) => (
                        f.name.name.name.as_str(),
                        matches!(
                            &f.return_type,
                            DT::Simple {
                                kind: SimpleType::String,
                                ..
                            }
                        ),
                    ),
                    // Task or pure-virtual prototype: a task has no return
                    // value, disqualify the name outright.
                    crate::ast::decl::ClassMethodKind::Task(t) => (t.name.name.name.as_str(), false),
                    crate::ast::decl::ClassMethodKind::PureVirtual(f) => {
                        (f.name.name.name.as_str(), false)
                    }
                };
                rets.entry(name)
                    .and_modify(|v| *v &= is_str)
                    .or_insert(is_str);
            }
        }
        rets.into_iter()
            .filter(|(_, v)| *v)
            .map(|(k, _)| k.to_owned())
            .collect()
    }

    /// See `class_scoped_enum_cache`.
    pub(super) fn class_scoped_enums(&self) -> HashMap<String, Value> {
        let mut out: HashMap<String, Value> = HashMap::default();
        for cn in self.module.classes.keys() {
            let mut seen = HashSet::default();
            let mut cur = Some(cn.clone());
            while let Some(c) = cur {
                if !seen.insert(c.clone()) {
                    break;
                }
                let Some(cd) = self.module.classes.get(&c) else {
                    break;
                };
                for (td_name, dt) in cd.typedef_targets.iter() {
                    if !matches!(dt, DataType::Enum(_)) {
                        continue;
                    }
                    for (member, _) in self.module.enum_members.get(td_name).into_iter().flatten() {
                        let key = format!("{cn}::{member}");
                        if out.contains_key(&key) {
                            continue;
                        }
                        if let Some(v) = self.class_scoped_enum_literal(cn, member) {
                            out.insert(key, v);
                        }
                    }
                }
                // §6.19: anonymous-enum property members are class-scope
                // constants too (`Cls::LOW` in compiled code).
                for (member, v) in self.property_enum_members(cd) {
                    out.entry(format!("{cn}::{member}")).or_insert(v);
                }
                cur = cd.extends.clone();
            }
        }
        out
    }

    pub(super) fn class_handle_member_types(&mut self) -> HashMap<String, HashMap<String, String>> {
        let mut out: HashMap<String, HashMap<String, String>> = HashMap::default();
        for (cn, _) in self.module.classes.iter() {
            let mut members: HashMap<String, String> = HashMap::default();
            let mut declared: HashSet<String> = HashSet::default();
            let mut seen = HashSet::default();
            let mut cur = cn.clone();
            while let Some(c) = self.module.classes.get(&cur) {
                if !seen.insert(cur.clone()) {
                    break;
                }
                for (p, dt) in c.property_types.iter() {
                    // The most-derived declaration wins, even one left out
                    // below; ancestors only contribute undeclared names.
                    if !declared.insert(p.clone()) {
                        continue;
                    }
                    // §7.4.4: an element of a multidimensional member
                    // (`c m[int][$]`, `c a[2][3]`) is a subarray, not a
                    // handle.
                    if c.prop_coll_shapes.contains_key(p) || c.array_nd_properties.contains_key(p) {
                        continue;
                    }
                    // Step 9e: collection members (queue/dyn-array/assoc)
                    // whose ELEMENT type is a class also land here so the
                    // compiler can tell a HANDLE element read from an
                    // integral one — `LoadCollElem` must then never Resize
                    // to the context width (a 1-bit if-context destroyed
                    // uvm_packer::pack_object_with_meta's cycle-detection
                    // handle, infinite recursion in pack_object, 6693).
                    // The compiler's scalar-vs-collection paths consult the
                    // collection-name sets FIRST, so this entry is only
                    // visible to element-typed logic.
                    let member_class = {
                        let mut r = self.typeref_class_name(dt);
                        // If `dt` is a TypeReference whose leaf is a
                        // class-local typedef of the declaring class `cur`
                        // (e.g. `this_type`, declared in every
                        // parameterized UVM class), resolve it IN `cur`'s
                        // scope. The module-level `typedef_types` table
                        // clobbers same-named class-local typedefs — the
                        // LAST class processed wins arbitrarily — so the
                        // bare `typeref_class_name` above would resolve
                        // `uvm_callbacks.m_t_inst` (`this_type`) against
                        // some unrelated class (uvm_component_registry) and
                        // bake a wrong static-owner into `m_get_q`.
                        if let crate::ast::types::DataType::TypeReference {
                            name: tn,
                            dimensions,
                            ..
                        } = dt
                            && dimensions.is_empty()
                        {
                            let leaf = tn.name.name.as_str();
                            let is_class_local = {
                                let mut cname = Some(cur.clone());
                                let mut s = HashSet::default();
                                let mut found = false;
                                while let Some(cn) = cname {
                                    if !s.insert(cn.clone()) {
                                        break;
                                    }
                                    if let Some(cd) = self.module.classes.get(&cn) {
                                        if cd.typedef_targets.contains_key(leaf) {
                                            found = true;
                                            break;
                                        }
                                        cname = cd.extends.clone();
                                    } else {
                                        break;
                                    }
                                }
                                found
                            };
                            if is_class_local {
                                self.class_context_stack.push(Some(cur.clone()));
                                let cr = self.resolve_typeref_class_name(tn);
                                self.class_context_stack.pop();
                                if cr.is_some() {
                                    r = cr;
                                }
                            }
                        }
                        r
                    };
                    if let Some(t) = member_class {
                        members.entry(p.clone()).or_insert(t);
                    }
                }
                // class-perf P2: METHOD return classes join the same
                // per-class map (a property of the same name wins, see
                // `declared`): a dispatch chain may continue through a
                // method RESULT — `uvm_get_report_object().
                // uvm_get_report_object().get_report_...` (the report
                // macros' default RO). Tasks and non-class returns stay
                // out; parameterized specializations are not plain class
                // names and typeref_class_name declines them.
                for (m, cm) in c.methods.iter() {
                    if let crate::ast::decl::ClassMethodKind::Function(f) = &cm.kind {
                        if let Some(t) = self.typeref_class_name(&f.return_type) {
                            if !t.contains('#') && !declared.contains(m) {
                                members.entry(m.clone()).or_insert(t);
                            }
                        }
                    }
                }
                match &c.extends {
                    Some(b) => cur = b.clone(),
                    None => break,
                }
            }
            out.insert(cn.clone(), members);
        }
        out
    }

    /// class-perf Step 6: does `dt` (possibly through a typedef chain)
    /// resolve to an ENUM type? Enum properties are integral heap Values
    /// (the interpreter stores them width-of-base), so they load/store like
    /// scalars; enum-RETURNING getters (uvm_phase::get_phase_type) were
    /// skip-cached non_scalar_ret because scalar_formal_integral excludes
    /// enums (its formals were never width-adapted — a RETURN has no such
    /// history).
    pub(super) fn typeref_names_enum(&self, dt: &DataType) -> bool {
        use crate::ast::types::DataType as DT;
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DT::Enum(_) => return true,
                DT::TypeReference { name: tn, .. } => {
                    match self.module.typedef_types.get(&tn.name.name) {
                        Some(next) => cur = next,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    /// (width, signed) of an enum type reached through typedefs; None when
    /// `dt` is not an enum. Width is the enum's BASE width (§6.19).
    pub(super) fn enum_type_info(&self, dt: &DataType) -> Option<(u32, bool)> {
        if !self.typeref_names_enum(dt) {
            return None;
        }
        let resolved = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        let crate::ast::types::DataType::Enum(_) = &resolved else {
            return None;
        };
        let w = super::elaborate::resolve_type_width(
            &resolved,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        if w == 0 {
            return None;
        }
        let signed =
            super::elaborate::is_type_signed_resolved(&resolved, &self.module.typedef_types);
        Some((w, signed))
    }

    /// class-perf Step 6: names of body VarDecls whose type is a CLASS
    /// (through typedefs), found recursively through nested statements.
    /// A class-typed local holds a heap HANDLE in a VM register — like a
    /// class formal — so `.member` on it lowers to a heap access.
    pub(super) fn class_typed_local_names(&self, body: &[Statement]) -> HashSet<String> {
        self.class_typed_local_types(body)
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    }

    /// class-perf P2: child statements of `st`, for full-body walks
    /// (foreach loop-var typing walks into if/else/case/loop bodies the
    /// same as the VarDecl walk above).
    pub(super) fn sub_stmts(st: &Statement) -> Vec<&Statement> {
        use crate::ast::stmt::StatementKind as SK;
        let mut out: Vec<&Statement> = Vec::new();
        match &st.kind {
            SK::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                out.push(then_stmt);
                if let Some(e) = else_stmt {
                    out.push(e);
                }
            }
            SK::Case { items, .. } => out.extend(items.iter().map(|it| &it.stmt)),
            SK::ForeachTail(ft) => out.push(&ft.body),
            SK::For { body, .. }
            | SK::Foreach { body, .. }
            | SK::While { body, .. }
            | SK::DoWhile { body, .. }
            | SK::Repeat { body, .. }
            | SK::Forever { body, .. }
            | SK::ForeverTail { body, .. }
            | SK::TimingControl { stmt: body, .. }
            | SK::Wait { stmt: body, .. } => out.push(body),
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => out.extend(stmts.iter()),
            _ => {}
        }
        out
    }

    /// class-perf P2 (typed handle roots): the declared CLASS of each
    /// class-typed body local (`Node n;` -> `Node`), declaration order,
    /// outer scopes first (`entry().or_insert` mirrors shadowing). Feeds
    /// `method_handle_chain_class` so dispatch chains rooted at a LOCAL
    /// resolve statically instead of declining as untyped roots, and the
    /// `lhs = new` target map (`ctxt = new;` inside `else begin…end`,
    /// uvm_objection::m_drop). VarDecls at ANY statement nesting depth
    /// count (if/else/case/loop/timing-control bodies included).
    /// Does any statement of `body`, at any nesting depth, loop?
    fn stmts_have_loop(body: &[Statement]) -> bool {
        fn walk(st: &Statement) -> bool {
            use crate::ast::stmt::StatementKind as SK;
            match &st.kind {
                SK::For { .. }
                | SK::Foreach { .. }
                | SK::ForeachTail(_)
                | SK::While { .. }
                | SK::DoWhile { .. }
                | SK::Repeat { .. }
                | SK::Forever { .. }
                | SK::ForeverTail { .. } => true,
                SK::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => walk(then_stmt) || else_stmt.as_deref().is_some_and(walk),
                SK::Case { items, .. } => items.iter().any(|it| walk(&it.stmt)),
                SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => stmts.iter().any(walk),
                SK::TimingControl { stmt, .. } | SK::Wait { stmt, .. } => walk(stmt),
                _ => false,
            }
        }
        body.iter().any(walk)
    }

    pub(super) fn class_typed_local_types(&self, body: &[Statement]) -> Vec<(String, String)> {
        fn walk(st: &Statement, sim: &Simulator, out: &mut Vec<(String, String)>) {
            use crate::ast::stmt::StatementKind as SK;
            match &st.kind {
                SK::VarDecl {
                    data_type,
                    declarators,
                    ..
                }
                | SK::ParamDecl {
                    data_type,
                    declarators,
                    ..
                } => {
                    if let Some(cls) = sim.typeref_class_name(data_type) {
                        for d in declarators {
                            out.push((d.name.name.clone(), cls.clone()));
                        }
                    }
                }
                SK::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    walk(then_stmt, sim, out);
                    if let Some(e) = else_stmt {
                        walk(e, sim, out);
                    }
                }
                SK::Case { items, .. } => {
                    for it in items {
                        walk(&it.stmt, sim, out);
                    }
                }
                SK::ForeachTail(ft) => walk(&ft.body, sim, out),
                SK::For { body, .. }
                | SK::Foreach { body, .. }
                | SK::While { body, .. }
                | SK::DoWhile { body, .. }
                | SK::Repeat { body, .. }
                | SK::Forever { body, .. }
                | SK::ForeverTail { body, .. }
                | SK::TimingControl { stmt: body, .. }
                | SK::Wait { stmt: body, .. } => walk(body, sim, out),
                SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                    for s in stmts {
                        walk(s, sim, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for st in body {
            walk(st, self, &mut out);
        }
        out
    }

    fn walk_type_param_locals(
        st: &Statement,
        cd: &xezim_core::elaborate::ElaboratedClass,
        out: &mut HashMap<String, String>,
    ) {
        use crate::ast::stmt::StatementKind as SK;
        match &st.kind {
            SK::VarDecl {
                data_type,
                declarators,
                ..
            }
            | SK::ParamDecl {
                data_type,
                declarators,
                ..
            } => {
                if let crate::ast::types::DataType::TypeReference { name, .. } = data_type {
                    if cd.type_param_names.iter().any(|p| p == &name.name.name) {
                        for d in declarators {
                            out.entry(d.name.name.clone()).or_insert_with(|| name.name.name.clone());
                        }
                    }
                }
            }
            SK::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::walk_type_param_locals(then_stmt, cd, out);
                if let Some(e) = else_stmt {
                    Self::walk_type_param_locals(e, cd, out);
                }
            }
            SK::Case { items, .. } => {
                for it in items {
                    Self::walk_type_param_locals(&it.stmt, cd, out);
                }
            }
            SK::ForeachTail(ft) => Self::walk_type_param_locals(&ft.body, cd, out),
            SK::For { body, .. }
            | SK::Foreach { body, .. }
            | SK::While { body, .. }
            | SK::DoWhile { body, .. }
            | SK::Repeat { body, .. }
            | SK::Forever { body, .. }
            | SK::ForeverTail { body, .. }
            | SK::TimingControl { stmt: body, .. }
            | SK::Wait { stmt: body, .. } => Self::walk_type_param_locals(body, cd, out),
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                for s in stmts {
                    Self::walk_type_param_locals(s, cd, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn class_typed_member_names_for(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for (p, dt) in cd.property_types.iter() {
                if self.typeref_names_class(dt)
                    || self.resolve_type_param_class_for(handle, &cur, dt).is_some()
                {
                    out.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// class-perf Step 6: members that a DOTTED member access (`base.m`)
    /// may lower to a bare-key heap access. The interpreter's dotted read
    /// AND write use the instance's runtime key (`properties["m"]`) — the
    /// same key LoadClassMember/StoreClassMember use — so ANY instance
    /// property of the method-class's extends chain is faithful, even a
    /// shadowed one (the leaf-most declarer owns the bare key both ways).
    /// NOT safe: statics/localparams (per-class cells), non-loadable types
    /// (arrays/queues/assoc/structs/strings/reals), and enclosing-class
    /// members (not instantiated on a nested-class instance).
    pub(super) fn class_member_access_safe_names(&self, cname: &str) -> HashSet<String> {
        self.class_member_access_safe_names_for(0, cname)
    }

    pub(super) fn class_member_access_safe_names_for(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let nonloadable = self.class_nonloadable_member_names_for(handle, cname);
        self.loadable_class_members(cname, &nonloadable)
    }

    fn loadable_class_members(&self, cname: &str, nonloadable: &HashSet<String>) -> HashSet<String> {
        let mut safe = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        loop {
            let Some(cd) = self.module.classes.get(&cur) else {
                break;
            };
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.properties.keys() {
                if !nonloadable.contains(p) {
                    safe.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        safe
    }

    /// class-perf Step 9a: string-typed instance members of `cname`'s chain.
    /// The heap stores a string property as a plain byte-vector Value and the
    /// interpreter's dotted read passes it through verbatim (`fit_class_prop`
    /// never resizes — `class_prop_width_impl` returns None for strings), so
    /// a bare/dotted READ lowers to LoadClassMember like an integral member.
    /// Statics are excluded (per-class cells), and so are names some class
    /// redeclares (§8.14): a base class's copy is stored under a qualified
    /// key the bare `StoreClassMember`/`LoadClassMember` spelling misses.
    pub(super) fn class_string_member_names(&self, cname: &str) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.string_properties.iter().chain(cd.property_types.keys()) {
                if !cd.string_properties.contains(p) && !self.class_prop_typedef_is_string(cd, p) {
                    continue;
                }
                // §6.16, §7: `string_properties` lists every property declared
                // `string`, collections of strings too (`string q[$]`); only a
                // scalar is a string member. A collection of strings
                // (`class_string_coll_member_names`) is read and written
                // element-wise, never as one packed value.
                let unpacked = cd.queue_properties.contains_key(p)
                    || cd.assoc_properties.contains_key(p)
                    || cd.array_properties.contains_key(p)
                    || cd.array_nd_properties.contains_key(p)
                    || cd.array_of_coll_properties.contains_key(p)
                    || cd.prop_coll_shapes.contains_key(p);
                if !unpacked
                    && !cd.static_properties.contains(p)
                    && !self.shadowed_prop_names.contains(p)
                {
                    out.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// §6.16, §6.18, §8.25 (#1793): scalar string members of `cname` for a
    /// live instance `handle`, including properties typed by a class type
    /// parameter bound to `string` (or a typedef of `string`) on this object.
    pub(super) fn class_string_member_names_for(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let mut out = self.class_string_member_names(cname);
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.property_types.keys() {
                if out.contains(p) || cd.static_properties.contains(p) || self.shadowed_prop_names.contains(p) {
                    continue;
                }
                let unpacked = cd.queue_properties.contains_key(p)
                    || cd.assoc_properties.contains_key(p)
                    || cd.array_properties.contains_key(p)
                    || cd.array_nd_properties.contains_key(p)
                    || cd.array_of_coll_properties.contains_key(p)
                    || cd.prop_coll_shapes.contains_key(p);
                if !unpacked && self.class_prop_param_is_string(handle, p) {
                    out.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// §6.16, §7.10, §8.25 (#1793): instance-member string collections of
    /// `cname` for a live instance `handle` (including type-parameter element
    /// types bound to `string`).
    pub(super) fn class_string_coll_member_names_for(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let mut out = self.class_string_coll_member_names(cname);
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.queue_properties.keys().chain(cd.assoc_properties.keys()) {
                if out.contains(p) || cd.static_properties.contains(p) || self.shadowed_prop_names.contains(p) {
                    continue;
                }
                if self.class_prop_param_is_string(handle, p) {
                    out.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// §6.16 / §7.10: instance-member queues, dynamic and associative arrays
    /// of `cname`'s chain whose ELEMENT type is `string` — declared
    /// `string m[$]` or through a typedef (`typedef string q_t[$]; q_t m;`).
    /// An element read (`m[i]`) is a string operand in a compiled body.
    /// Statics and names some class redeclares are left out, as in
    /// `class_string_member_names`.
    pub(super) fn class_string_coll_member_names(&self, cname: &str) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.queue_properties.keys().chain(cd.assoc_properties.keys()) {
                if cd.static_properties.contains(p) || self.shadowed_prop_names.contains(p) {
                    continue;
                }
                if cd.string_properties.contains(p)
                    || cd
                        .property_types
                        .get(p)
                        .is_some_and(|dt| self.dt_names_string(dt, cd))
                {
                    out.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// Is `dt` `string`, directly or through a typedef chain (the class's
    /// own and ancestor typedefs first)?
    pub(super) fn dt_names_string(
        &self,
        dt: &DataType,
        cd: &super::elaborate::ElaboratedClass,
    ) -> bool {
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::String,
                    ..
                } => return true,
                DataType::TypeReference { name: tn, .. } => {
                    let next = if tn.scopes.is_empty() {
                        let mut found = None;
                        let mut c_opt = Some(cd);
                        for _ in 0..32 {
                            let Some(c) = c_opt else {
                                break;
                            };
                            if let Some(t) = c.typedef_targets.get(&tn.name.name) {
                                found = Some(t);
                                break;
                            }
                            c_opt = c
                                .extends
                                .as_deref()
                                .and_then(|b| self.module.classes.get(b).map(|v| v.as_ref()));
                        }
                        found
                    } else {
                        None
                    }
                    .or_else(|| {
                        super::elaborate::lookup_scoped_type(tn, &self.module.typedef_types)
                    });
                    match next {
                        Some(n) => cur = n,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    /// class-perf Step 9b: member-collection names callable with a value-
    /// arg builtin in a method body of `cname`. The UNION of
    /// `assoc_properties`/`queue_properties` keys over the extends chain —
    /// instance stores (`<h>#member`), always runtime-resolvable. Statics
    /// (`static_collections`) are deliberately EXCLUDED here: a bare
    /// receiver resolves them through the interpreter's §8.10 rewrite (see
    /// the compiler field doc), and a dotted receiver must stay AST (it
    /// otherwise reaches `exec_method_call`'s broken zero path) — so a
    /// static name may only join the set at the CALL SITE, and only for a
    /// bare receiver. Fixed arrays (`array_properties`) DELIBERATELY stay
    /// OUT of this builtin-call set: they have no legal value-arg builtin
    /// methods (`hist.size()`, `push_back`, ...), so adding them here would
    /// wrongly admit such calls to `CallCollMethod`. Fixed arrays DO
    /// participate in ELEMENT access (`hist[i]`), and their names are added
    /// specifically to `class_coll_elem_member_names` (not here), so a bare
    /// element read/write lowers to `LoadCollElem`/`StoreCollElem` while
    /// builtin-call admission is untouched. Type-param-bound collections
    /// (`prop_bound_collection`) are instance-dependent and cannot join a
    /// plan set — the runtime bare path still resolves them through
    /// `instance_assoc_member`.
    pub(super) fn class_coll_member_names(&self, cname: &str) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            out.extend(cd.assoc_properties.keys().cloned());
            out.extend(cd.queue_properties.keys().cloned());
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// §8.14: `names` without the ones a derived class redeclares when either
    /// declaration is a collection. The store such a name means depends on
    /// the object and on the class that names it, which the interpreter
    /// settles; compiled code does not admit it.
    fn without_hidden_colls(&self, mut names: HashSet<String>) -> HashSet<String> {
        let hidden = &self.class_member_names().hidden_colls;
        if !hidden.is_empty() {
            names.retain(|n| !hidden.contains(n));
        }
        names
    }

    /// class-perf Step 9b: the `static_collections` names of `cname`'s
    /// chain — bare-receiver admission only (see
    /// `PreboundCompiledMethod::static_coll_members`).
    pub(super) fn class_static_coll_member_names(&self, cname: &str) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            out.extend(cd.static_collections.iter().map(|(n, _, _)| n.clone()));
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// class-perf Step 9e: METHOD names visible on `cname`'s chain — the
    /// admission set for bare this-bounded calls (`helper(2)`) in compiled
    /// bodies. Runtime re-enters the dispatcher, so any kind (functions,
    /// ctors included) is safe to admit: §13.3 keeps task calls out of
    /// function bodies, and a prototype/missing method resolves exactly as
    /// the AST funnel would.
    pub(super) fn class_method_name_set(&self, cname: &str) -> HashSet<String> {
        let mut out = HashSet::default();
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            out.extend(cd.methods.keys().cloned());
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        // CONSTRUCTORS are excluded: `new(...)` parses as a call to the
        // name `new`, but it means ALLOCATE A FRESH OBJECT and run its
        // ctor — never `this.new` (a bare this-bounded call). Admitting it
        // would compile `m = new;` into `CallMethod(this, "new")`, which
        // recursively re-runs the ctor on the CURRENT instance and leaves
        // the target handle null (caught by the virtual-method-in-binary
        // regression: pre=0, post=0).
        out.remove("new");
        out
    }

    /// LRM 11.6 / 11.8.2: the declared input-port widths of every method
    /// visible from `cname`, keyed by method name.
    ///
    /// A call ACTUAL is CONTEXT-determined by the callee's declared formal,
    /// exactly like the operand of a comparison: with
    /// `function bit wide9(logic [8:0] v)`, the call site `wide9(a + b)`
    /// must evaluate `a + b` at 9 bits (300), not at its 8-bit self width
    /// (44).  The inline path already binds actuals with
    /// `port_effective_width`; the `CallMethod` / `CallScopedMethod`
    /// lowerings have no class table in scope and compiled every actual
    /// against `ctx_width = 0`, so the widths have to be resolved here.
    ///
    /// Non-input, dimensioned, or non-scalar-integral ports contribute 0,
    /// which is the "keep the source width" sentinel the compiler already
    /// uses — those calls behave exactly as before this resolution existed.
    /// First definition in the lexical chain wins: §8.20 binds a non-virtual
    /// bare call to the first defining class, and a virtual override may only
    /// redeclare the same prototype.
    pub(super) fn class_method_formal_widths(&self, cname: &str) -> HashMap<String, Vec<u32>> {
        let mut out = self.chain_method_formal_widths(cname);
        // `super.m` calls the PARENT's `m`, so its widths come from the
        // parent's chain, kept under `super.<m>` apart from an `m` this class
        // hides (§13.5.1).
        if let Some(parent) = self
            .module
            .classes
            .get(cname)
            .and_then(|cd| cd.extends.as_deref())
        {
            for (m, w) in self.chain_method_formal_widths(parent) {
                out.insert(format!("super.{m}"), w);
            }
        }
        out
    }

    /// `class_method_formal_widths` of the class chain from `cname` up.
    fn chain_method_formal_widths(&self, cname: &str) -> HashMap<String, Vec<u32>> {
        use crate::ast::decl::ClassMethodKind as Kind;
        use crate::ast::types::PortDirection;
        let mut out: HashMap<String, Vec<u32>> = HashMap::default();
        let mut seen: HashSet<String> = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for (mname, md) in cd.methods.iter() {
                if out.contains_key(mname.as_str()) {
                    continue;
                }
                let ports = match &md.kind {
                    Kind::Function(f) | Kind::Extern(f) | Kind::PureVirtual(f) => &f.ports,
                    Kind::Task(t) => &t.ports,
                };
                let widths = ports
                    .iter()
                    .map(|p| {
                        if p.direction == PortDirection::Input && p.dimensions.is_empty() {
                            self.port_integral(p).map(|(w, _)| w).unwrap_or(0)
                        } else {
                            0
                        }
                    })
                    .collect();
                out.insert(mname.clone(), widths);
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// class-perf Step 9f: the `super.m(...)` admission set — method
    /// names visible in the PARENT chain of `cname` (the class lexically
    /// containing the call), plus `new` (super.new is ctor chaining, always
    /// routed). Mirrors the interpreter's `routed` gate: `super.m` where
    /// only `cname` itself defines `m` does NOT route statically (the AST
    /// funnel falls through to virtual dispatch on `this`), so it must not
    /// compile here.
    pub(super) fn super_method_name_set(&self, cname: &str) -> HashSet<String> {
        let mut out = HashSet::default();
        let Some(mut cur) = self
            .module
            .classes
            .get(cname)
            .and_then(|cd| cd.extends.clone())
        else {
            return out;
        };
        let mut seen = HashSet::default();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            out.extend(cd.methods.keys().cloned());
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out.insert("new".to_string());
        out
    }

    /// class-perf Step 9b-ii: the BARE element-access admission set —
    /// `class_coll_member_names ∪ class_static_coll_member_names` MINUS
    /// every module-scope collection-table name. The AST write funnel
    /// probes the module queue/array/assoc tables BEFORE its class-member
    /// arm, so a bare name that is also a module collection must keep its
    /// element accesses on the AST path (see
    /// `PreboundCompiledMethod::coll_elem_members`).
    /// class-perf Step 9b (+ class-perf task a): the plan set for ELEMENT
    /// read/write (`fine[i]`, `aa[k]`, `this.m[j]`, `obj.m[k]`) in a method
    /// body of `cname`. Built on the collection-element names, PLUS the
    /// class's own single-dimension FIXED-ARRAY members (`array_properties`,
    /// walked over the extends chain). Fixed arrays are deliberately NOT in
    /// `class_coll_member_names` (they have no builtin methods), but a bare
    /// or dotted element access `hist[i]` on one IS lowerable: the
    /// `LoadCollElem`/`StoreCollElem` exec arms resolve the store through
    /// `instance_assoc_member`, which — because `build_class_coll_index`
    /// already includes `array_properties` — returns the SAME `<handle>#hist`
    /// store the AST interpreter's `expr_assoc_name` uses, and read/write
    /// `signals["<handle>#hist[i]"]` byte-identically. Without this, the
    /// element-select forced a whole-method `method_class_shadow` fallback to
    /// the AST interpreter for every array-member method (measured 83% of a
    /// customer run's wall time).
    pub(super) fn class_coll_elem_member_names(
        &self,
        handle: usize,
        cname: &str,
    ) -> HashSet<String> {
        let mut out = self.class_coll_member_names(cname);
        out.extend(self.class_static_coll_member_names(cname));
        // Fixed-size instance array members (single dimension, the hist[4]
        // shape) join the ELEMENT set only — never the builtin-call set.
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for p in cd.array_properties.keys() {
                // Leave static fixed arrays on their class-qualified store
                // path (handled by class_static_coll_member_names); here we
                // admit only INSTANCE fixed-array members (a bare read
                // resolves `<handle>#p` for an instance, a static resolves a
                // different key and must keep its own admission).
                if !cd.static_properties.contains(p) {
                    out.insert(p.clone());
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out.retain(|n| {
            !self.has_array_entry(n)
                && !self.has_array_2d_or_nd(n)
                && !self.has_dynamic_array(n)
                && !self.has_assoc_entry(n)
                && !self.has_queue_var(n)
        });
        // §7.2.2: an element of a collection of unpacked structs is a set of
        // member cells, not the one element slot `LoadCollElem` reads.
        for n in self.class_unpacked_struct_member_names(handle, cname) {
            out.remove(&n);
        }
        out
    }

    /// issue-301: element packed dims for members whose ELEMENT type is a
    /// MULTI-dimensional packed array (`bit [8:0][7:0] arr[3]`, and the
    /// same element shape behind queues/dynamic/associative members). A
    /// further select on a loaded element (`arr[j][2]`) is a packed
    /// ELEMENT select — the compiled lowering needs the dims to slice the
    /// right ew bits instead of taking one bit. `packed_full_dims_chained`
    /// reports None for single-vector/scalar elements (and struct
    /// elements), which keep the old lowering.
    pub(super) fn class_coll_elem_packed_dims(
        &self,
        cname: &str,
    ) -> HashMap<String, Vec<(i64, i64)>> {
        let mut out = HashMap::default();
        if cname.starts_with("__free_fn__") {
            return out;
        }
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            for (p, dt) in cd.property_types.iter() {
                if let Some(dims) = super::elaborate::packed_full_dims_chained(
                    dt,
                    &self.module.parameters,
                    &self.module.typedef_types,
                ) {
                    out.insert(p.clone(), dims);
                }
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// Declared ELEMENT widths of `cname`'s element-access plan members
    /// (`class_coll_elem_member_names` set), walked over the extends
    /// chain: fixed arrays record the element width in
    /// `array_properties`, queues in `queue_properties`; associative
    /// members take the property's declared width. Mirrored into the
    /// bytecode compiler as a plan fact — its width inference has no
    /// other table for a member element select, and sized one at 1 bit
    /// when every table missed (a `(base[i] < base[j])` condition in a
    /// compiled method then compared the elements' LSBs).
    pub(super) fn class_coll_elem_widths(&self, cname: &str) -> HashMap<String, u32> {
        let mut out = HashMap::default();
        if cname.starts_with("__free_fn__") {
            return out;
        }
        let mut seen = HashSet::default();
        let mut cur = cname.to_string();
        // §8.14: a property a derived class redeclares is a separate
        // variable — the LEAF-MOST declarer on the chain owns the name.
        // Record widths only for names no more-derived class declares
        // (as ANY kind of property: a scalar redeclaration must also
        // mask an ancestor's collection width for the same name).
        let mut declared = HashSet::default();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            // String collections have no integral element width (their
            // reads lower outside the element path entirely).
            let strings = self.class_string_coll_member_names(&cur);
            for (p, &(_, _, w)) in cd.array_properties.iter() {
                if w > 0 && !declared.contains(p) && !strings.contains(p) {
                    out.insert(p.clone(), w);
                }
            }
            for (p, &(w, _)) in cd.queue_properties.iter() {
                if w > 0 && !declared.contains(p) && !strings.contains(p) {
                    out.insert(p.clone(), w);
                }
            }
            for p in cd.assoc_properties.keys() {
                if !declared.contains(p)
                    && !strings.contains(p)
                    && let Some(Some(w)) = self.class_prop_width_fixed(&cur, p)
                    && w > 0
                {
                    out.insert(p.clone(), w);
                }
            }
            // Mask by every table's keys, not only `properties`: the
            // leaf-most-wins invariant must hold even for a name the
            // class records solely as a collection (and a leaf
            // collection skipped for `w == 0` must still mask an
            // ancestor's width for the same name).
            declared.extend(cd.properties.keys().cloned());
            declared.extend(cd.array_properties.keys().cloned());
            declared.extend(cd.queue_properties.keys().cloned());
            declared.extend(cd.assoc_properties.keys().cloned());
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        out
    }

    /// Persistent method keys include the complete elaborated design context,
    /// the compiler version salt, and the method's resolved width signature.
    /// The shared context digest is lazy: disk caching pays once per simulator,
    /// while ordinary in-memory method caching never serializes the design.
    pub(super) fn persisted_method_key(
        &mut self,
        handle: usize,
        cname: &str,
        method_name: &str,
        formal_widths: &[u32],
        result_width: u32,
    ) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        METHOD_CACHE_COMPILER_SALT.hash(&mut h);
        // A declined statement compiles as a fallback only when this is on.
        super::bytecode::method_stmt_fallback_enabled().hash(&mut h);
        // Methods embed package constants, typedef targets, foreign class
        // metadata and signal IDs, not just their own class declaration.
        // Hash the elaborated context once, only when disk caching is used.
        // Stream serialization into the hasher to avoid a design-sized buffer.
        let context = if let Some(context) = self.persisted_method_context_hash {
            context
        } else {
            struct HashWriter(std::collections::hash_map::DefaultHasher);
            impl std::io::Write for HashWriter {
                fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                    self.0.write(bytes);
                    Ok(bytes.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut writer = HashWriter(std::collections::hash_map::DefaultHasher::new());
            bincode::serde::encode_into_std_write(
                &self.module,
                &mut writer,
                xezim_core::xez_bincode_config(),
            )
            .ok()?;
            let mut signals: Vec<_> = self.signal_name_to_id.iter().collect();
            signals.sort_unstable_by(|a, b| a.0.cmp(b.0));
            signals.hash(&mut writer.0);
            self.signal_widths.hash(&mut writer.0);
            self.signal_signed.hash(&mut writer.0);
            let context = writer.0.finish();
            self.persisted_method_context_hash = Some(context);
            context
        };
        context.hash(&mut h);
        // §8.25: identical formal widths can still have different local T types.
        if let Some(inst) = self.heap.get(handle).and_then(|inst| inst.as_ref()) {
            inst.spec().hash(&mut h);
            let mut bindings: Vec<_> = inst.type_bindings().iter().collect();
            bindings.sort_unstable_by(|a, b| a.0.cmp(b.0));
            bindings.hash(&mut h);
        }
        self.current_spec.hash(&mut h);
        cname.hash(&mut h);
        method_name.hash(&mut h);
        formal_widths.hash(&mut h);
        result_width.hash(&mut h);
        Some(h.finish())
    }

    /// Disk probe for one method-cache entry. Any error (missing file,
    /// truncated/garbage payload, deserialization mismatch after a compiler
    /// change) is a MISS: the caller recompiles and overwrites.
    pub(super) fn load_persisted_method(
        &self,
        key: u64,
    ) -> Option<super::bytecode::PersistedMethodOutcome> {
        let dir = method_cache_dir()?;
        let bytes = std::fs::read(dir.join(format!("m{:016x}.bin", key))).ok()?;
        super::bytecode::decode_persisted_method_outcome(&bytes)
    }

    /// Best-effort atomic store (tmp file + rename; the pid suffix keeps
    /// concurrent workers from clobbering each other's tmp files). A failed
    /// write NEVER fails the simulation — the next run just recompiles.
    pub(super) fn store_persisted_method(
        &self,
        key: u64,
        outcome: &super::bytecode::PersistedMethodOutcome,
    ) {
        let Some(dir) = method_cache_dir() else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let Ok(bytes) = bincode::serde::encode_to_vec(outcome, xezim_core::xez_bincode_config())
        else {
            return;
        };
        let tmp = dir.join(format!("m{:016x}.tmp.{}", key, std::process::id()));
        let path = dir.join(format!("m{:016x}.bin", key));
        if std::fs::write(&tmp, &bytes)
            .and_then(|_| std::fs::rename(&tmp, &path))
            .is_err()
        {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Wait-free compiled execution of a task-method body dispatched from a
    /// process statement runner. The caller has already bound the task frame
    /// (`bind_task_frame` + method-this context) exactly as the scheduled
    /// path would. If the body compiles — the compiler declines every timing
    /// control — it can only run to completion synchronously, so the
    /// scheduling machinery is skipped entirely and the caller continues as
    /// if the scheduled frame had finished. Returns `None` when the body does
    /// not (yet) compile; the caller falls back to the scheduled path.
    pub(super) fn try_compiled_task_body(
        &mut self,
        handle: usize,
        mclass: &str,
        mname: &str,
        td: &TaskDeclaration,
    ) -> Option<Value> {
        if !compiled_methods_enabled() || handle == 0 {
            return None;
        }
        // A task already known never to compile (it can suspend, or its body
        // does not lower) returns before any frame bookkeeping.
        let spec_id = self.instance_spec_id(handle);
        let ids = &self.compiled_class_method_ids;
        if let (Some(&cid), Some(&mid)) = (ids.get(mclass), ids.get(mname))
            && self.compiled_method_skip.contains(&(cid, mid, spec_id))
        {
            return None;
        }
        let sync_name = self.sync_frame_name(mname);
        self.static_local_syncs.push((sync_name, Vec::new()));
        let saved_meth = if SAMPLER_READY.load(std::sync::atomic::Ordering::Relaxed) {
            sampler_register_name(fnv_name(mname), mname);
            Some(CUR_METHOD_HASH.swap(fnv_name(mname), std::sync::atomic::Ordering::Relaxed))
        } else {
            None
        };
        let saved_compiled = if SAMPLER_READY.load(std::sync::atomic::Ordering::Relaxed) {
            Some(CUR_METHOD_COMPILED.swap(false, std::sync::atomic::Ordering::Relaxed))
        } else {
            None
        };
        let r = self.try_run_compiled_method(
            handle,
            mclass,
            mname,
            &td.ports,
            &td.items,
            None,
            false,
            None,
            CompiledBodyKind::Task(td),
        );
        if let Some(prev) = saved_meth {
            CUR_METHOD_HASH.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(prev) = saved_compiled {
            CUR_METHOD_COMPILED.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
        if r.is_some() {
            // Persist static locals seeded by the block (mirrors the
            // interpreter epilogue's sync pass).
            self.sync_static_locals();
        } else if let Some((name, _)) = self.static_local_syncs.pop()
            && self.sync_name_pool.len() < 64
        {
            self.sync_name_pool.push(name);
        }
        r
    }

    /// The synthetic class name a free function compiles under:
    /// `__free_fn__<pkg>`, or `__free_fn__` for a `$unit`/module-scope
    /// function. Interned once per package, so the per-call hook below
    /// allocates nothing.
    pub(super) fn free_fn_class_name(&mut self, pkg: Option<&str>) -> std::rc::Rc<str> {
        let pkg = pkg.unwrap_or("");
        if let Some(c) = self.free_fn_class_names.get(pkg) {
            return c.clone();
        }
        let c: std::rc::Rc<str> = std::rc::Rc::from(format!("__free_fn__{pkg}"));
        self.free_fn_class_names.insert(pkg.to_string(), c.clone());
        c
    }

    /// §26.3: the package a compiled `CallFreeFunction` callee runs in. The
    /// compiler names a contested callee `P::name` (the calling package's
    /// own subroutine); any other callee runs in its declaring scope, as
    /// `exec_function_call` derives it. Memoized per call name.
    pub(super) fn free_call_pkg(
        &mut self,
        call_name: &str,
        fd: &crate::ast::decl::FunctionDeclaration,
    ) -> Option<std::rc::Rc<str>> {
        if let Some(p) = self.free_call_pkgs.get(call_name) {
            return p.clone();
        }
        let p: Option<std::rc::Rc<str>> = match call_name.rsplit_once("::") {
            Some((pkg, _)) => Some(std::rc::Rc::from(pkg)),
            None => self
                .subroutine_decl_scope(&fd.name.name.name, fd.span, false)
                .map(std::rc::Rc::from),
        };
        self.free_call_pkgs.insert(call_name.to_string(), p.clone());
        p
    }

    fn compiled_vif_name<'a>(&'a self, dt: &'a DataType) -> Option<&'a str> {
        let resolved = match dt {
            DataType::TypeReference { .. } => {
                super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types)
            }
            _ => dt,
        };
        match resolved {
            DataType::Interface { name, .. } => Some(&name.name),
            DataType::TypeReference { name, .. }
                if !name.has_scope()
                    && self.module.interfaces.contains(name.name.name.as_str()) =>
            {
                Some(&name.name.name)
            }
            _ => None,
        }
    }

    // The compiled representation holds an interface identity token. Admit
    // control flow, returns, and member reads through `vif` formals/locals
    // as long as no `vif` variable is directly assigned or returned by value
    // (which would bypass `virtual_iface_bindings`), and rely on the
    // post-compile `StmtFallback`/`EvalExprFallback` filter for anything
    // `BytecodeCompiler` cannot lower natively.
    fn simple_vif_body(&self, cname: &str, ports: &[crate::ast::decl::FunctionPort], body: &[Statement]) -> bool {
        use crate::ast::stmt::StatementKind as S;
        let mut vif_names: Vec<&str> = ports
            .iter()
            .filter(|p| self.compiled_vif_name(&p.data_type).is_some())
            .map(|p| p.name.name.as_str())
            .collect();
        if let Some(cd) = self.module.classes.get(cname) {
            for prop in cd.virtual_iface_properties.keys() {
                vif_names.push(prop.as_str());
            }
        }
        fn is_bare_vif(e: &Expression, vif_names: &[&str]) -> bool {
            matches!(&e.kind, ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() && vif_names.contains(&h.path[0].name.name.as_str()))
        }
        fn ok<'a>(me: &Simulator, s: &'a Statement, vif_names: &mut Vec<&'a str>) -> bool {
            match &s.kind {
                S::VarDecl {
                    data_type,
                    declarators,
                    lifetime,
                } => {
                    if me.decl_is_virtual_iface(data_type) {
                        if matches!(lifetime, Some(crate::ast::types::Lifetime::Static))
                            || !declarators
                                .iter()
                                .all(|d| d.dimensions.is_empty() && d.init.is_none())
                        {
                            return false;
                        }
                        for d in declarators {
                            vif_names.push(d.name.name.as_str());
                        }
                        true
                    } else {
                        !matches!(lifetime, Some(crate::ast::types::Lifetime::Static))
                    }
                }
                S::BlockingAssign { lvalue, rvalue } => {
                    // A vif local bound from a member (`v = c.vif`) is a
                    // legitimate compiled binding (compile_vif_copy), as is a
                    // plain read through a vif (`x = v.a`). Only a bare vif
                    // BY-VALUE move (`v = u`) is declined (it would bypass
                    // virtual_iface_bindings); the integral-register model
                    // cannot represent it.
                    let is_vif_binding = is_bare_vif(lvalue, vif_names)
                        && matches!(rvalue.kind, ExprKind::MemberAccess(_));
                    (is_vif_binding || !is_bare_vif(lvalue, vif_names))
                        && !is_bare_vif(rvalue, vif_names)
                }
                S::Return(opt_e) => opt_e.as_ref().is_none_or(|e| !is_bare_vif(e, vif_names)),
                S::Null => true,
                S::SeqBlock { .. }
                | S::If { .. }
                | S::For { .. }
                | S::While { .. }
                | S::DoWhile { .. }
                | S::Repeat { .. }
                | S::Case { .. } => Simulator::sub_stmts(s)
                    .into_iter()
                    .all(|st| ok(me, st, vif_names)),
                _ => false,
            }
        }
        body.iter().all(|s| ok(self, s, &mut vif_names))
    }

    fn declares_vif_local(&self, body: &[Statement]) -> bool {
        use crate::ast::stmt::StatementKind;
        body.iter().any(|s| match &s.kind {
            StatementKind::VarDecl { data_type, .. } => self.decl_is_virtual_iface(data_type),
            _ => self.declares_vif_local_in(&Self::sub_stmts(s)),
        })
    }

    /// Does `body` declare, at any depth, an `event` local (including typedefs)?
    fn declares_event_local(&self, handle: usize, cname: &str, body: &[Statement]) -> bool {
        use crate::ast::stmt::StatementKind;
        body.iter().any(|s| match &s.kind {
            StatementKind::VarDecl { data_type, .. } => self.method_dt_is_event(handle, cname, data_type),
            _ => self.declares_event_local_in(handle, cname, &Self::sub_stmts(s)),
        })
    }

    fn declares_event_local_in(&self, handle: usize, cname: &str, stmts: &[&Statement]) -> bool {
        stmts
            .iter()
            .any(|s| self.declares_event_local(handle, cname, std::slice::from_ref(*s)))
    }

    fn declares_vif_local_in(&self, stmts: &[&Statement]) -> bool {
        stmts
            .iter()
            .any(|s| self.declares_vif_local(std::slice::from_ref(*s)))
    }

    /// Standalone method bytecode binds locals and formals as flat registers.
    /// Only a single zero-based descending packed dimension has the same
    /// index mapping as the declared type.
    fn declares_unsupported_packed_range(
        &self,
        result: Option<&crate::ast::types::DataType>,
        ports: &[crate::ast::decl::FunctionPort],
        body: &[crate::ast::stmt::Statement],
    ) -> bool {
        use crate::ast::stmt::StatementKind;
        use crate::ast::types::{DataType, PackedDimension};
        let unsupported = |dt: &DataType| {
            let mut current = dt;
            let mut rank = 0;
            // Dimensions on a typedef use surround the target's dimensions.
            for _ in 0..64 {
                let dims = match current {
                    DataType::IntegerVector { dimensions, .. }
                    | DataType::Implicit { dimensions, .. }
                    | DataType::TypeReference { dimensions, .. } => dimensions,
                    // An integer atom or packed aggregate supplies its own
                    // element width below any dimensions on the typedef use.
                    DataType::IntegerAtom { .. } | DataType::Struct(_) | DataType::Enum(_) => {
                        return rank != 0;
                    }
                    _ => return false,
                };
                rank += dims.len();
                let offset = dims.iter().any(|d| match d {
                    PackedDimension::Range { left, right, .. } => {
                        let c = |e| {
                            super::elaborate::const_eval_i64_with_params(
                                e,
                                Some(&self.module.parameters),
                            )
                        };
                        // `[W-1:0]` keeps compiling whatever `W` is.
                        c(right) != Some(0) || c(left).is_some_and(|l| l < 0)
                    }
                    PackedDimension::Unsized(_) => false,
                });
                if rank > 1 || offset {
                    return true;
                }
                let DataType::TypeReference { name, .. } = current else {
                    return false;
                };
                let Some(target) =
                    super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)
                else {
                    return false;
                };
                current = target;
            }
            true
        };
        fn walk(s: &crate::ast::stmt::Statement, f: &dyn Fn(&DataType) -> bool) -> bool {
            match &s.kind {
                StatementKind::VarDecl { data_type, .. }
                | StatementKind::ParamDecl { data_type, .. } => f(data_type),
                _ => Simulator::sub_stmts(s)
                    .into_iter()
                    .any(|child| walk(child, f)),
            }
        }
        result.is_some_and(unsupported)
            || ports.iter().any(|p| unsupported(&p.data_type))
            || body.iter().any(|s| walk(s, &unsupported))
    }

    /// Whether `fd`, a function lowered from VHDL, or any function it calls,
    /// at any depth, works on an unpacked struct or an array sized at run
    /// time. The lowering passes such an array as a struct of its bounds and a
    /// dynamic array (`vh_a_u8`). A compiled call hands a struct on as flat
    /// bits, without the array, and a compiled function in an instance can
    /// lose the copy of a whole struct variable.
    ///
    /// The functions it calls count, because the compiled tier runs a callee's
    /// body as part of its caller. This function has no array itself:
    ///
    /// ```text
    /// function automatic bit [31:0] vh_f152(bit [31:0] l, bit [31:0] r);
    ///   vh_f405_divmod(l, r, quot, remain);      // slices num(7 downto j)
    /// ```
    ///
    /// Compiled, it stopped the run with a false "slice direction mismatch".
    ///
    /// Anything the walk doesn't know (a statement kind, a type, a callee
    /// without a declaration here such as a method or an import) counts as
    /// such a struct.
    fn generated_function_reaches_struct(
        &mut self,
        fd: &crate::ast::decl::FunctionDeclaration,
    ) -> bool {
        let own = &fd.name.name.name;
        if let Some(&known) = self.generated_struct_functions.get(own) {
            return known;
        }
        let mut seen: HashSet<String> = HashSet::default();
        let mut todo: Vec<String> = Vec::new();
        seen.insert(own.clone());
        let mut found = self.scan_generated_function(fd, &mut todo);
        while !found && let Some(name) = todo.pop() {
            if seen.contains(&name) {
                continue;
            }
            found = match self.generated_struct_functions.get(&name) {
                Some(&known) => known,
                None => {
                    let itself = match self.fn_decl_rc(&name) {
                        Some(callee) => self.scan_generated_function(&callee, &mut todo),
                        None => true,
                    };
                    if itself {
                        self.generated_struct_functions.insert(name.clone(), true);
                    }
                    itself
                }
            };
            seen.insert(name);
        }
        if found {
            self.generated_struct_functions.insert(own.clone(), true);
        } else {
            // Nothing that `fd` reaches reaches one.
            for name in seen {
                self.generated_struct_functions.insert(name, false);
            }
        }
        found
    }

    /// Whether `fd` itself takes, returns, holds or names an unpacked struct
    /// or an array sized at run time. The functions it calls go to `calls`.
    fn scan_generated_function(
        &self,
        fd: &crate::ast::decl::FunctionDeclaration,
        calls: &mut Vec<String>,
    ) -> bool {
        self.type_is_unpacked(&fd.return_type, &[])
            || fd
                .ports
                .iter()
                .any(|p| self.type_is_unpacked(&p.data_type, &p.dimensions))
            || fd.items.iter().any(|s| self.scan_generated_stmt(s, calls))
    }

    /// A dynamic array, queue, associative array or unpacked struct of type
    /// `dt[dims]`. A type name without a declaration counts too.
    fn type_is_unpacked(
        &self,
        dt: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> bool {
        Self::has_coll_dim(&self.member_dims(dt, dims))
            || match self.resolve_dt_ref(dt) {
                DataType::TypeReference { .. } => true,
                DataType::Struct(su) => !su.packed,
                _ => false,
            }
    }

    fn scan_generated_stmt(
        &self,
        s: &crate::ast::stmt::Statement,
        calls: &mut Vec<String>,
    ) -> bool {
        use crate::ast::stmt::{ForInit, StatementKind as SK};
        match &s.kind {
            SK::Null | SK::Break | SK::Continue | SK::Return(None) => false,
            SK::Expr(e) | SK::Return(Some(e)) => self.scan_generated_expr(e, calls),
            SK::BlockingAssign { lvalue, rvalue } => {
                self.scan_generated_expr(lvalue, calls) || self.scan_generated_expr(rvalue, calls)
            }
            SK::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.scan_generated_expr(condition, calls)
                    || self.scan_generated_stmt(then_stmt, calls)
                    || else_stmt
                        .as_deref()
                        .is_some_and(|s| self.scan_generated_stmt(s, calls))
            }
            SK::Case { expr, items, .. } => {
                self.scan_generated_expr(expr, calls)
                    || items.iter().any(|i| {
                        i.pattern.is_some()
                            || i.patterns
                                .iter()
                                .any(|e| self.scan_generated_expr(e, calls))
                            || self.scan_generated_stmt(&i.stmt, calls)
                    })
            }
            SK::For {
                init,
                condition,
                step,
                body,
            } => {
                init.iter().any(|i| match i {
                    ForInit::VarDecl {
                        data_type, init, ..
                    } => {
                        self.type_is_unpacked(data_type, &[])
                            || self.scan_generated_expr(init, calls)
                    }
                    ForInit::Assign { lvalue, rvalue } => {
                        self.scan_generated_expr(lvalue, calls)
                            || self.scan_generated_expr(rvalue, calls)
                    }
                }) || condition
                    .as_ref()
                    .is_some_and(|e| self.scan_generated_expr(e, calls))
                    || step.iter().any(|e| self.scan_generated_expr(e, calls))
                    || self.scan_generated_stmt(body, calls)
            }
            SK::While { condition, body } | SK::DoWhile { body, condition } => {
                self.scan_generated_expr(condition, calls) || self.scan_generated_stmt(body, calls)
            }
            SK::Repeat { count, body } => {
                self.scan_generated_expr(count, calls) || self.scan_generated_stmt(body, calls)
            }
            SK::Forever { body } => self.scan_generated_stmt(body, calls),
            SK::SeqBlock { stmts, .. } => stmts.iter().any(|s| self.scan_generated_stmt(s, calls)),
            SK::VarDecl {
                data_type,
                declarators,
                ..
            } => declarators.iter().any(|d| {
                self.type_is_unpacked(data_type, &d.dimensions)
                    || d.init
                        .as_deref()
                        .is_some_and(|e| self.scan_generated_expr(e, calls))
            }),
            _ => true,
        }
    }

    /// Whether `e` names an unpacked struct variable of the module or calls
    /// something that has no declaration here. The functions it calls go to
    /// `calls`.
    fn scan_generated_expr(&self, e: &Expression, calls: &mut Vec<String>) -> bool {
        let mut found = false;
        crate::type_lint::visit_expr(e, &mut |x| {
            if found {
                return;
            }
            match &x.kind {
                ExprKind::Call(call) if !matches!(call.func.kind, ExprKind::Ident(_)) => {
                    found = true;
                }
                ExprKind::Call(call) => {
                    let ExprKind::Ident(h) = &call.func.kind else {
                        return;
                    };
                    let names: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                    let name = names.join(".");
                    if self.module.functions.get(&name).is_some() {
                        calls.push(name);
                    } else {
                        found = true;
                    }
                }
                ExprKind::Ident(h) => {
                    let mut name = String::new();
                    for seg in &h.path {
                        if !name.is_empty() {
                            name.push('.');
                        }
                        name.push_str(&seg.name.name);
                        found |= self.names_unpacked_struct(&name);
                    }
                    // A call without parentheses (§13.4.1).
                    if self.module.functions.get(&name).is_some() {
                        calls.push(name);
                    }
                }
                _ => {}
            }
        });
        found
    }

    /// Whether `name` is an unpacked struct variable of the design.
    fn names_unpacked_struct(&self, name: &str) -> bool {
        self.signal_name_to_id
            .get(name)
            .is_some_and(|id| self.unpacked_struct_leaves.contains_key(id))
            || self.module.var_decl_types.get(name).is_some_and(
                |dt| matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if !su.packed),
            )
    }

    /// class-perf free-function tier: run a package/module-scope FUNCTION
    /// body as bytecode, reusing `try_run_compiled_method`'s entire plan +
    /// admission + block-cache machinery under a SYNTHETIC class name. The
    /// interpreter's frame for this call already holds the bound formals and
    /// the implicit return cell; the callee runs with `this == 0` (pushed
    /// null by the caller), so any member access degrades exactly as the interpreter
    /// would — and a body that touches `this`-relative names was never
    /// compilable anyway (the compiler's handle-chain gates require a
    /// class-typed root, which no free-function frame provides).
    pub(super) fn try_run_compiled_free_function(
        &mut self,
        fd: &crate::ast::decl::FunctionDeclaration,
        pkg_scope: Option<&str>,
    ) -> Option<Value> {
        if !self.hoisted_static_subroutines.is_empty()
            && self.hoisted_static_subroutines.contains(&fd.name.name.name)
        {
            return None;
        }
        // A failed VHDL check ends the run, and the interpreter runs no further
        // statement. A compiled check later in the same expression would
        // report a second failure.
        if self.finished
            && xezim_core::vhdl::enabled()
            && xezim_core::vhdl::is_generated_span(fd.name.name.span)
        {
            return None;
        }
        let cname = self.free_fn_class_name(pkg_scope);
        let ret_is_string = Self::is_string_data_type(&fd.return_type);
        self.try_run_compiled_method(
            0,
            &cname,
            &fd.name.name.name,
            &fd.ports,
            &fd.items,
            Some(&fd.name.name.name),
            ret_is_string,
            None,
            CompiledBodyKind::Function(fd),
        )
    }

    pub(super) fn try_run_compiled_method(
        &mut self,
        handle: usize,
        cname: &str,
        method_name: &str,
        ports: &[crate::ast::decl::FunctionPort],
        body: &[crate::ast::stmt::Statement],
        fn_ret_name: Option<&str>,
        ret_is_string: bool,
        // §8.25: the width of the type bound to a type-parameter return.
        type_param_width: Option<u32>,
        kind: CompiledBodyKind<'_>,
    ) -> Option<Value> {
        use super::bytecode::BytecodeCompiler;
        use crate::ast::types::PortDirection;
        // COLD-PATH FIRST (class-perf P0 + adaptive tiering): the tier
        // counter used to run before the skip cache — every class-function
        // call paid an inline FNV hash + HashMap probe even for the ~90% of
        // UVM methods that are skip-cached (task-form, string/void/non-scalar
        // return, ref/output formal, ...) and can NEVER run as bytecode.
        // Adaptive tiering inverts that: we intern (cid, mid) and consult the
        // skip cache FIRST (cheap u32 interner lookups + a HashSet probe, no
        // allocation on hit), so a permanently-interpreted method returns
        // before the tier bookkeeping ever runs. Only methods that are
        // plausibly compilable (not skip-cached today) reach the tier
        // counter — a much smaller, genuinely-hot set, so the counter is a
        // no-op for the long tail of cold/never-compiling methods.
        //
        // The tier key is the interned (cid, mid) pair rather than an inline
        // FNV hash: cid/mid are needed anyway for the skip + block caches,
        // so interning once removes a redundant hash-and-probe per call AND
        // drops the (harmless but present) collision approximation.
        let ids = &mut self.compiled_class_method_ids;
        let cid = match ids.get(cname) {
            Some(&id) => id,
            None => {
                let next = ids.len() as u32;
                *ids.entry(cname.to_string()).or_insert(next)
            }
        };
        let mid = match ids.get(method_name) {
            Some(&id) => id,
            None => {
                let next = ids.len() as u32;
                *ids.entry(method_name.to_string()).or_insert(next)
            }
        };
        // Phase 2: specialization id. A parameterized class's methods get a
        // per-spec plan/skip/fast key so `Cache#(string)::getv` is never
        // confused with `Cache#(int)::getv`. Non-parameterized methods always
        // yield 0 (untouched behavior).
        let spec_id = self.instance_spec_id(handle);
        // Fast decision cache: a (class, method) already decided it can never
        // run as bytecode is looked up BEFORE re-running the whole gate +
        // type-resolution (and, with adaptive tiering, before the tier
        // counter). Every decision memoized here is instance-independent
        // (scalar_formal_integral reads module scope), so a skip can never
        // flip with the instance. Without this, the THOUSANDS of negative-
        // cached UVM calls re-paid the full re-validation per call (the
        // dominant cost on the hier-gen perf workload even though the block
        // cache hits).
        if self.compiled_method_skip.contains(&(cid, mid, spec_id)) {
            return None;
        }
        // Adaptive tier counter: only reached by methods that passed the skip
        // cache, so it counts toward compilation for exactly the set that
        // might benefit. A (cid, mid) that crossed compiles (and thereafter
        // misses HM catch below is zero-cost); one that never crosses pays
        // the counter only while below the threshold, and the count is
        // keyed by u32 ids (the same key the block cache uses).
        // LOOP-HEAT BOOST (measured heat / pass C): instead of treating any
        // wait-free loop body as hot on its FIRST call — which compiles
        // short-loop UVM bodies the compiler never pays back (the maintainer's
        // measured reference-workload cost) — the boost keys off ACTUAL loop
        // heat: while a loop-candidate method (see `is_loop_candidate`) runs
        // on the AST interpreter, its loop back-edges accumulate into
        // `compiled_method_loop_heat`. A body becomes loop-hot only once
        // measured iterations reach the tier threshold. The per-call check is
        // a single HashMap lookup (same cost as the call counter) — no
        // structural statement walk on the hot path. `is_loop_candidate`
        // (pass B, memoized) confines heat-tracking to genuinely compilable
        // wait-free loop bodies. Opt-in via method_boost_enabled() (an
        // explicitly-set `XEZIM_METHOD_TIER`); the default remains the pure
        // call-count tier (flat within ±0.1% on the reference workloads).
        let tier = method_tier_threshold();
        let loop_hot = method_boost_enabled()
            && self
                .compiled_method_loop_heat
                .get(&(cid, mid, spec_id))
                .copied()
                .unwrap_or(0)
                >= tier as u64;
        let has_loop = method_tier_default()
            && *self
                .compiled_method_has_loop
                .entry((cid, mid, spec_id))
                .or_insert_with(|| Self::stmts_have_loop(body));
        if tier > 0 && !loop_hot && !has_loop {
            let calls = self
                .compiled_method_call_counts
                .entry((cid, mid, spec_id))
                .or_insert(0);
            if *calls < tier {
                *calls += 1;
                return None;
            }
        }
        // Step 7b: PREBOUND gate. Everything between the skip cache and the
        // block cache is a pure function of the class declaration + module
        // scope, so it runs once per (cid, mid) at plan creation. The only
        // per-instance input — the result width of a param-bounded packed
        // return — is flagged in the plan and re-resolved below.
        let pre = if let Some(p) = self.compiled_method_plans.get(&(cid, mid, spec_id)) {
            p.clone()
        } else {
            // Census aid: XEZIM_FALLBACK_SITES=1 also prints PLAN-phase
            // declines (these never reach BytecodeCompiler's tracer), so a
            // hot decliner can be attributed by method name.
            let trace_decline = |reason: &str| -> bool {
                method_trace_enabled() && {
                    eprintln!(
                        "[FALLBACK] plan-decline reason={reason} scope={cname}.{method_name}"
                    );
                    true
                }
            };
            // §23.8: a class declared inside a non-top module resolves its
            // bare names in the instance each call runs for; capture that
            // declaring instance scope in `spec_id` and pass it as
            // `scope_hint` to `BytecodeCompiler`. Only decline when the
            // declaring instance scope cannot be disambiguated.
            let is_mod_class = self
                .module
                .classes
                .get(cname)
                .and_then(|cd| cd.declaring_module.as_deref())
                .is_some_and(|m| m != self.module.name);
            if is_mod_class && self.module_class_instance_scope(cname, handle).is_none() {
                trace_decline("module-class");
                self.compiled_method_skip.insert((cid, mid, spec_id));
                return None;
            }
            // A function lowered from VHDL that works on an unpacked struct,
            // or calls one that does, stays in the interpreter. SV functions
            // of the same design keep the tiers they have without VHDL.
            if let CompiledBodyKind::Function(f) = &kind
                && xezim_core::vhdl::enabled()
                && xezim_core::vhdl::is_generated_span(f.name.name.span)
                && self.generated_function_reaches_struct(f)
            {
                trace_decline("reaches-struct");
                self.compiled_method_skip.insert((cid, mid, spec_id));
                return None;
            }
            // §7.4.1, §11.5.1: a formal or local declared with a packed range
            // that is not `[N-1:0]` (`input logic [12:1] a`) is selected by
            // its labels, which the compiled selects do not rebase: `a[i]`
            // read bit i, so a hot function read the wrong bit or x (#650).
            // §13.4.1. The implicit result variable uses its declared
            // labels too. Use the existing range-aware interpreter path.
            let result = match &kind {
                CompiledBodyKind::Function(f) => Some(&f.return_type),
                _ => None,
            };
            if self.declares_unsupported_packed_range(result, ports, body) {
                trace_decline("packed-index-layout");
                self.compiled_method_skip.insert((cid, mid, spec_id));
                return None;
            }
            // §25.9, Table 6-7: a virtual-interface local starts null and an
            // assignment binds it to an interface instance, both through the
            // interpreter's declaration and assignment arms. Compiled it was
            // an integral register: `v == null` read 0 before any
            // assignment, and an assignment bound nothing.
            if self.declares_vif_local(body) && !self.simple_vif_body(cname, ports, body) {
                trace_decline("vif-local");
                self.compiled_method_skip.insert((cid, mid, spec_id));
                return None;
            }
            if ports.iter().any(|p| self.method_dt_is_event(handle, cname, &p.data_type))
                || self.declares_event_local(handle, cname, body)
                || matches!(&kind, CompiledBodyKind::Function(f) if self.method_dt_is_event(handle, cname, &f.return_type))
            {
                trace_decline("event-subroutine");
                self.compiled_method_skip.insert((cid, mid, spec_id));
                return None;
            }
            // A wait-free TASK compiles exactly like a `function void`: the
            // compiler bails on any timing control (allow_waits=false), so a
            // task whose body compiles is purely sequential and the
            // interpreter's scheduling machinery is never needed. Tasks
            // carrying waits simply fail to compile here and keep the AST
            // path. Synthesize a void `FunctionDeclaration` so every
            // downstream decision (result-width, writeback, plan, compiler)
            // sees the ordinary function shape.
            let task_fd_storage;
            let _f = match kind {
                CompiledBodyKind::Function(f) => f,
                CompiledBodyKind::Task(t) => {
                    // A compiled task runs synchronously inside `exec_insns`;
                    // if its body (or any transitively reached callee) can
                    // park the process, the suspension can never resume into
                    // the compiled frame. Decline on the real-suspension
                    // analysis — NOT the tier counter, which measures call
                    // frequency and says nothing about this.
                    if self.method_body_can_suspend(cname, &t.ports, &t.items) {
                        trace_decline("task-suspends");
                        self.compiled_method_skip.insert((cid, mid, spec_id));
                        return None;
                    }
                    task_fd_storage = crate::ast::decl::FunctionDeclaration {
                        default_args_pos: None,
                        lifetime: t.lifetime.clone(),
                        specifier: t.specifier.clone(),
                        return_type: crate::ast::types::DataType::Void(crate::ast::Span::dummy()),
                        name: t.name.clone(),
                        ports: t.ports.clone(),
                        items: Default::default(),
                        endlabel: t.endlabel.clone(),
                        strict_body_ports: Vec::new(),
                        decl: t.decl,
                        span: t.span,
                    };
                    &task_fd_storage
                }
                CompiledBodyKind::Other => {
                    trace_decline("kind");
                    self.compiled_method_skip.insert((cid, mid, spec_id));
                    return None;
                }
            };
            // Step 8: a STRING return compiles like a class handle — the
            // result Value is a byte-vector register passed through untouched
            // (width 0, no signedness). The interpreter seeds the implicit
            // return cell to `""` and returns the local's bytes verbatim;
            // the register does the same. (The signal-store fallback below
            // only services interpreter concat writes — the block computes
            // the identical bytes in-register.)
            let is_string_result = ret_is_string;
            // Tasks and plain `function void` bodies have no implicit result
            // cell; the empty name gives the plan/compiler a void shape
            // (never a live local name).
            let rname = fn_ret_name.map(str::to_string).unwrap_or_default(); // class-perf row 2: NON-INPUT formals (output / inout / ref) are
            // admitted as plain scalars (integral / string / enum / class
            // handle, `dimensions.is_empty()`): the interpreter implements
            // exactly these as copy-in/copy-out through `output_bindings`
            // (bind the actual's entry value, `assign_value` the frame local
            // back on return), and the compiled path mirrors that — seed the
            // register from the frame, copy it back at exit so the epilogue
            // write-back runs unchanged. Identity-bound aggregates (ref
            // queues/arrays/structs, and anything with dimensions) keep
            // declining: their alias semantics cannot be mirrored by a
            // register.
            let mut writeback_formals: Vec<String> = Vec::new();
            // §13.5: a free function's unpacked array formals of a shape
            // frame arrays take run in the activation's frame arrays.
            // §6.21: only an automatic function's formals are per call.
            let automatic_fn = matches!(kind, CompiledBodyKind::Function(f)
                if matches!(f.lifetime, Some(crate::ast::types::Lifetime::Automatic)));
            let frame_array_formals: Vec<(usize, PortDirection)> = ports
                .iter()
                .enumerate()
                .filter(|(_, p)| automatic_fn && self.frame_array_formal_ok(cname, p))
                .map(|(i, p)| (i, p.direction))
                .collect();
            let is_frame_array_formal =
                |i: usize| frame_array_formals.iter().any(|&(k, _)| k == i);
            for (pi, port) in ports.iter().enumerate() {
                if port.direction == PortDirection::Input || is_frame_array_formal(pi) {
                    continue;
                }
                // §13.5.2: an automatic free function's flat unpacked-struct
                // output, inout or ref formal is written back from its leaves.
                if automatic_fn
                    && cname.starts_with("__free_fn__")
                    && port.dimensions.is_empty()
                    && self.flat_struct_of(&port.data_type).is_some()
                {
                    continue;
                }
                let shape_ok = port.dimensions.is_empty()
                    && (self.typeref_names_class(&port.data_type)
                        || self
                            .resolve_type_param_class_for(handle, cname, &port.data_type)
                            .is_some()
                        || Self::is_string_data_type(&port.data_type)
                        || self.enum_type_info(&port.data_type).is_some()
                        || self.scalar_formal_integral(&port.data_type).is_some()
                        // §13.5.2: a `real` output / inout is copied in and
                        // out through the frame like an integral scalar; the
                        // interpreter's epilogue converts it to the actual.
                        || Self::dt_is_plain_real(&port.data_type));
                if !shape_ok {
                    trace_decline("noninput_formal_shape");
                    self.compiled_method_skip.insert((cid, mid, spec_id));
                    return None;
                }
                writeback_formals.push(port.name.name.clone());
            }
            // Step 9e: a VOID function (`function void f();` — DataType::
            // Void) or a CONSTRUCTOR (`function new(...)` — parsed as
            // Implicit with no dimensions) has no observable return VALUE:
            // the interpreter's epilogue reads back the implicit return
            // cell's SEED (`return_value.or(implicit)`) and callers discard
            // it. Compile with a passthrough result cell: width 0 (keep
            // source, like a string return), no resize, no signedness
            // stamp; the runtime seeds the register from the frame's
            // implicit local so a never-written cell reads back exactly the
            // AST value, and an (illegal-SV) `f = x` write even mirrors
            // last-write-wins.
            // §7.2, §13.4.1: a free function's unpacked-struct locals and
            // result run as leaf locals over a rewritten body
            // (`struct_results.rs`); a shape the rewrite does not take keeps
            // the decisions below as they were.
            let struct_body: Option<std::rc::Rc<super::struct_results::StructBodyPlan>> =
                match kind {
                    CompiledBodyKind::Function(f)
                        if cname.starts_with("__free_fn__")
                            && matches!(f.lifetime, Some(crate::ast::types::Lifetime::Automatic)) =>
                    {
                        self.struct_body_plan(f, body).ok().flatten().map(std::rc::Rc::new)
                    }
                    _ => None,
                };
            let is_struct_result =
                struct_body.as_ref().is_some_and(|p| !p.result_leaves.is_empty());
            let body: &[crate::ast::stmt::Statement] =
                struct_body.as_ref().map_or(body, |p| p.body.as_slice());
            let is_void_result = matches!(&_f.return_type, crate::ast::types::DataType::Void(_))
                || (_f.name.name.name == "new"
                    && matches!(
                        &_f.return_type,
                        crate::ast::types::DataType::Implicit { dimensions, .. }
                            if dimensions.is_empty()
                    ));
            // Determine the return "kind". Either a SCALAR-INTEGRAL result (the
            // original pilot surface), a CLASS-HANDLE result (a TypeReference
            // naming a class: the value is a heap index passed through untouched),
            // or a bail. A class-handle return must NOT be resized or signedness-
            // stamped — the interpreter never touches a non-`plainly_integral`
            // (Typeref) return, so a handle must round-trip unchanged.
            let is_class_result = self.typeref_names_class(&_f.return_type)
                || self.type_param_binding_kind(cname, &_f.return_type)
                    == Some(TypeParamKind::Class);
            // class-perf collection-return: the return type resolves to a
            // queue / unsized dynamic array. The body returns via the
            // `pending_ret_collection` side channel (the compiler admits
            // ONLY collection literals); the result cell is a width-0
            // passthrough (like a class handle).
            let is_collection_result = !is_class_result
                && !is_string_result
                && !is_void_result
                && self.fn_returns_collection(&_f.return_type);
            let cd_type_params: Option<Vec<String>> = self
                .module
                .classes
                .get(cname)
                .map(|cd| (*cd.type_param_names).clone());
            let returns_type_param =
                cd_type_params
                    .as_ref()
                    .is_some_and(|tp| match &_f.return_type {
                        crate::ast::types::DataType::TypeReference { name, .. } => {
                            tp.iter().any(|p| p == &name.name.name)
                        }
                        _ => false,
                    });
            let is_type_param_result = !is_class_result && returns_type_param;
            // §13.4.1: a `real` result is a width-0 passthrough cell the
            // compiled `return` converts to real; the interpreter's epilogue
            // converts the value again exactly as after an interpreted body.
            let is_real_result = !is_class_result
                && !is_string_result
                && !is_void_result
                && Self::dt_is_plain_real(&_f.return_type);
            let (static_result_width, result_signed) = if is_string_result {
                (0u32, false)
            } else if is_class_result || is_type_param_result {
                // class handle or type parameter (e.g. CB in uvm_callbacks):
                // width meaningless; pass through untouched.
                (0u32, false)
            } else if is_void_result {
                // Step 9e: void / ctor — passthrough result cell.
                (0u32, false)
            } else if is_collection_result {
                // Collection return: the VALUE leaves via the side channel;
                // the result register is never consumed by the caller.
                (0u32, false)
            } else if is_real_result {
                (0u32, false)
            } else if let Some(pair) = self.scalar_integral_in(
                &_f.return_type,
                self.method_typedef_types(),
                self.method_typedef_widths(),
            ) {
                pair
            } else if let Some(pair) = self.enum_type_info(&_f.return_type) {
                // Step 6: an enum RETURN is integral — width of the enum's base
                // type. The Return handler resizes to it like any scalar.
                pair
            } else if is_struct_result {
                // §13.4.1: the result leaves carry the value.
                (0u32, false)
            } else {
                trace_decline("ret_type");
                self.compiled_method_skip.insert((cid, mid, spec_id));
                return None;
            };
            // Build the formal list: (name, width) plus a class-handle set. A
            // class-typed formal must be positively identified as a class before
            // we treat `.member` on it as heap access; any doubt keeps the whole
            // method on the AST path (safe).
            let mut formals: Vec<(String, u32)> = Vec::with_capacity(ports.len());
            let mut class_formals: HashSet<String> = Default::default();
            let mut string_formals: HashSet<String> = Default::default();
            let mut frame_formals: HashSet<String> = Default::default();
            let mut frame_leaves: Vec<(String, super::bytecode::LocalKind)> = Vec::new();
            // Indices into `frame_leaves` of the leaves of non-input struct
            // formals, written back to the frame at exit.
            let mut writeback_leaves: Vec<usize> = Vec::new();
            for (pi, port) in ports.iter().enumerate() {
                // §13.5: a frame-array formal has a placeholder register.
                if is_frame_array_formal(pi) {
                    formals.push((port.name.name.clone(), 0));
                    continue;
                }
                // An unpacked formal (`input bit [7:0] data[]`) is a whole
                // array; its packed type alone passed the scalar gate below,
                // so the register held no elements and `data[0]` read 0. So is
                // a formal of a typedef of such an array (§6.18).
                if !port.dimensions.is_empty()
                    || (self.named_type_unpacked_dims(&port.data_type))
                        .is_some_and(|dims| !dims.is_empty())
                {
                    trace_decline("formal_unpacked");
                    self.compiled_method_skip.insert((cid, mid, spec_id));
                    return None;
                }
                // Forward typedefs (`typedef class uvm_component;`) make
                // resolve_dt_ref erase the class identity, so the OLD check saw
                // every UVM class formal as non-class and skip-cached the method
                // as non-scalar. The walk checks the class table first.
                // A TYPE-PARAMETER formal (`KEY key`) takes the binding of the
                // specialization this plan is keyed by.
                let tp = self.type_param_binding_kind(cname, &port.data_type);
                let is_class =
                    self.typeref_names_class(&port.data_type) || tp == Some(TypeParamKind::Class);
                // Step 8: a STRING formal binds the actual UNRESIZED in the
                // interpreter (no branch of the binding matches Simple{String})
                // — seed width 0 (keep source) and record the name so the
                // compiler bails on every non-pass-through use.
                let is_string =
                    Self::is_string_data_type(&port.data_type) || tp == Some(TypeParamKind::Str);
                if is_string {
                    string_formals.insert(port.name.name.clone());
                }
                let w = if is_class {
                    0 // class handle formal; width irrelevant (heap member access)
                } else if Self::dt_is_plain_real(&port.data_type) {
                    // §13.5: a `real` formal: the binder has converted the
                    // actual, so the register keeps the frame's value
                    // (width 0); the compiler types it real.
                    0
                } else if is_string {
                    0 // string formal; raw byte-vector actual, keep source width
                } else if self.enum_type_info(&port.data_type).is_some() {
                    // An ENUM formal (uvm_severity-style typedef). The
                    // interpreter's TypeReference binding branch never
                    // width-adapts one (`scalar_formal_integral` fails, the
                    // actual keeps the caller's width; only signedness may
                    // be stamped via type_is_signed_concrete), and it
                    // records the enum typedef so runtime name/%p lookups
                    // work — all of that happens in the binding loop BEFORE
                    // this method runs, so the register just needs to keep
                    // the frame-bound value: seed width 0 (keep source),
                    // exactly like a string formal but scalar-typed.
                    0
                } else {
                    // Scalar-integral GATE (bail to AST if not): the type must be
                    // a compile-able integer vector/atom. (String formals are
                    // handled above — allowed, not skipped.)
                    use crate::ast::types::DataType as DT;
                    let is_type_param_formal = cd_type_params.as_ref().is_some_and(|tp| {
                        match &port.data_type {
                            DT::TypeReference { name, .. } => {
                                tp.iter().any(|p| p == &name.name.name)
                            }
                            _ => false,
                        }
                    });
                    // §7.2 / §13.5.2: a TYPE-PARAMETER formal bound, in this
                    // specialization, to an UNPACKED struct is stored member-
                    // wise (`t.a`, `t.v` leaves), which only the interpreter's
                    // binder fills. The width-0 register below held the
                    // argument but none of its leaves, so the body read every
                    // member as 0 -- and forwarded zeros: a struct written
                    // through `uvm_analysis_port#(T)::write`, which loops
                    // over its imps, reached every subscriber zeroed. A
                    // formal DECLARED as the struct already declines through
                    // the scalar gate; decline the type-parameter route too.
                    //
                    // The interpreter's binder has filled those leaves in
                    // the activation frame before the block runs, and the
                    // frame stays the method's own while it runs. An input
                    // formal the body only hands WHOLE to subroutine calls
                    // (`foreach (s[i]) s[i].write(t)`) therefore compiles:
                    // each such call binds its actual from the frame by
                    // name, exactly as the interpreted call would, so the
                    // callee receives its own copy of every member (§13.5.1
                    // pass by value). Any other use still declines.
                    if is_type_param_formal
                        && self.type_param_binds_unpacked_struct(cname, &port.data_type)
                    {
                        if port.direction == PortDirection::Input
                            && Self::formal_only_passed_whole(body, &port.name.name)
                        {
                            frame_formals.insert(port.name.name.clone());
                            formals.push((port.name.name.clone(), 0));
                            continue;
                        }
                        // A body that reads members of the formal: see
                        // `admit_struct_frame_formal`.
                        if let Some(su) =
                            self.method_struct_formal_type(&port.data_type, Some(handle))
                            && let Ok(leaves) =
                                self.admit_struct_frame_formal(cname, spec_id, port, &su, body)
                        {
                            frame_formals.insert(port.name.name.clone());
                            frame_leaves.extend(leaves);
                            formals.push((port.name.name.clone(), 0));
                            continue;
                        }
                        trace_decline("formal_type_param_struct");
                        self.compiled_method_skip.insert((cid, mid, spec_id));
                        return None;
                    }
                    // §7.2, §13.5.2: a formal DECLARED as an unpacked struct
                    // is bound member-wise too; it lives in the frame on the
                    // same terms (`admit_struct_frame_formal`).
                    // An automatic free function takes them too.
                    // §13.5.2: an output, inout or ref one is copied in (but
                    // for an output) and out by the binder member-wise; every
                    // leaf is a register written back to the frame at exit.
                    if !is_type_param_formal
                        && automatic_fn
                        && cname.starts_with("__free_fn__")
                        && port.direction != PortDirection::Input
                        && port.dimensions.is_empty()
                        && self.flat_struct_of(&port.data_type).is_some()
                        && let Some(su) =
                            self.method_struct_formal_type(&port.data_type, Some(handle))
                    {
                        let mut leaves = Vec::new();
                        self.struct_formal_scalar_leaves(&port.name.name, &su, 0, &mut leaves);
                        let keys: HashSet<String> = leaves.iter().map(|l| l.0.clone()).collect();
                        let rest = crate::compiler::struct_formal_leaves::rewrite(
                            body,
                            &port.name.name,
                            &keys,
                            &HashSet::default(),
                        )
                        .map(|(r, _)| r)
                        .filter(|r| {
                            let mut scan = crate::compiler::fb_scan::FbScan::new(None);
                            for st in r {
                                scan.stmt(st);
                            }
                            !scan.names.iter().any(|(n, _)| *n == port.name.name)
                                && !scan.decls.iter().any(|d| *d == port.name.name)
                        });
                        if rest.is_none() {
                            trace_decline("formal_struct_use");
                            self.compiled_method_skip.insert((cid, mid, spec_id));
                            return None;
                        }
                        let first = frame_leaves.len();
                        frame_formals.insert(port.name.name.clone());
                        frame_leaves.extend(leaves);
                        writeback_leaves.extend(first..frame_leaves.len());
                        formals.push((port.name.name.clone(), 0));
                        continue;
                    }
                    if !is_type_param_formal
                        && (!cname.starts_with("__free_fn__") || automatic_fn)
                        && let Some(su) =
                            self.method_struct_formal_type(&port.data_type, Some(handle))
                    {
                        match self.admit_struct_frame_formal(cname, spec_id, port, &su, body) {
                            Ok(leaves) => {
                                frame_formals.insert(port.name.name.clone());
                                frame_leaves.extend(leaves);
                                formals.push((port.name.name.clone(), 0));
                                continue;
                            }
                            Err(reason) => {
                                trace_decline(reason);
                                self.compiled_method_skip.insert((cid, mid, spec_id));
                                return None;
                            }
                        }
                    }
                    if self.compiled_vif_name(&port.data_type).is_some()
                        && port.direction == PortDirection::Input
                        && self.simple_vif_body(cname, ports, body)
                    {
                        formals.push((port.name.name.clone(), 32));
                        continue;
                    }
                    let Some(pw) = (if is_type_param_formal {
                        // A packed type parameter needs a sized register so
                        // element selects can use its declared stride (§7.4.1).
                        // Other bindings retain the frame value unchanged.
                        let width = match &port.data_type {
                            DT::TypeReference { name, dimensions, .. }
                                if dimensions.is_empty() && !name.has_scope() =>
                            {
                                self.obj_type_param(handle, cname, &name.name.name)
                                    .and_then(|binding| {
                                        let dt = self.resolve_type_binding_dt(&binding)?;
                                        crate::compiler::elaborate::packed_full_dims_chained(
                                            &dt, &self.module.parameters, &self.module.typedef_types,
                                        )?;
                                        self.concrete_type_width(&binding)
                                    })
                            }
                            _ => None,
                        };
                        Some(width.unwrap_or(0))
                    } else {
                        self.scalar_formal_integral(&port.data_type).map(|(w, _)| w)
                    }) else {
                        // class-perf collection-return: a TYPE-PARAM formal
                        // (`KEY_T key` — an unresolvable TypeReference: type
                        // params are never hoisted into `typedef_types`) of a
                        // collection-returning method. The interpreter's
                        // binding loop resolves it to neither integral nor
                        // class, stamps signedness via
                        // `type_is_signed_concrete` and keeps the actual's
                        // width — admit it as width-0 keep-source, exactly
                        // that parity. (Resolving the module-scope default
                        // would truncate a string actual.)
                        if is_collection_result
                            && matches!(port.data_type, DT::TypeReference { .. })
                        {
                            formals.push((port.name.name.clone(), 0));
                            continue;
                        }
                        // real/enum/collection formal: AST — memoize the skip
                        // (the decision is instance-independent: the declared
                        // formal type cannot change per instance).
                        trace_decline("formal_type");
                        self.compiled_method_skip.insert((cid, mid, spec_id));
                        return None;
                    };
                    // §13.5.1 / §8.25: mirror the interpreter's declared
                    // formal width, resolving class parameters in this
                    // specialization rather than through module defaults.
                    let keep_source = !matches!(port.data_type, DT::TypeReference { .. })
                        && !matches!(port.data_type, DT::IntegerAtom { .. })
                        && !Self::packed_dims_are_constant(&port.data_type);
                    let param_w = if is_type_param_formal {
                        None
                    } else {
                        self.method_formal_param_width(handle, cname, &port.data_type)
                    };
                    if let Some(w) = param_w {
                        w
                    } else if keep_source {
                        0
                    } else {
                        pw
                    }
                };
                if is_class {
                    class_formals.insert(port.name.name.clone());
                }
                formals.push((port.name.name.clone(), w));
            }
            // §8.25: a type parameter can shadow a class in T::member.
            // Leave ambiguous integral results to the activation frame. A
            // fixed two-state conversion could erase its four-state default.
            if !is_class_result && !is_string_result && !is_collection_result
                && !is_real_result && !is_type_param_result && !is_struct_result
                && matches!(&_f.return_type, DataType::TypeReference { .. })
            {
                let pkg = cname.strip_prefix("__free_fn__");
                if self.return_var_two_state(
                    &_f.return_type,
                    pkg.is_none().then_some(cname),
                    pkg.filter(|p| !p.is_empty()),
                ).is_none() {
                    trace_decline("ambiguous-result-type");
                    self.compiled_method_skip.insert((cid, mid, spec_id));
                    return None;
                }
            }
            // Parameterized result width must resolve to the actual instance.
            // Only a param-bounded packed return (`logic [W-1:0]` with param W,
            // non-literal bounds) needs the INSTANCE's param scope — flagged so
            // the per-call resolution below runs just for those. Integer atoms,
            // literal-bounded packed vectors and class TypeReferences are fixed.
            // String returns pass through untouched (width 0), so they are
            // never param-resolved either.
            let param_able_result = !is_class_result
                && !is_string_result
                && !is_struct_result
                && !is_void_result
                && !is_collection_result
                && !is_real_result
                && !matches!(
                    &_f.return_type,
                    crate::ast::types::DataType::IntegerAtom { .. }
                )
                && !Self::packed_dims_are_literal(&_f.return_type);
            let pre = std::rc::Rc::new(super::bytecode::PreboundCompiledMethod {
                struct_body: struct_body.clone(),
                writeback_leaves: std::rc::Rc::new(writeback_leaves),
                frame_array_formals: std::rc::Rc::new(frame_array_formals),
                formal_widths: std::rc::Rc::new(formals.iter().map(|f| f.1).collect()),
                class_formals: std::rc::Rc::new(class_formals),
                return_type: std::rc::Rc::new(_f.return_type.clone()),
                fn_ret_name: rname.clone(),
                is_class_result,
                is_string_result,
                is_void_result,
                is_collection_result,
                is_real_result,
                is_type_param_result: is_type_param_result
                    && !is_string_result
                    && !is_void_result
                    && !is_collection_result,
                returns_type_param,
                string_formals: std::rc::Rc::new(string_formals),
                frame_formals: std::rc::Rc::new(frame_formals),
                frame_leaves: std::rc::Rc::new(frame_leaves),
                coll_members: std::rc::Rc::new(
                    self.without_hidden_colls(self.class_coll_member_names(cname)),
                ),
                static_coll_members: std::rc::Rc::new(
                    self.without_hidden_colls(self.class_static_coll_member_names(cname)),
                ),
                coll_elem_members: std::rc::Rc::new(
                    self.without_hidden_colls(self.class_coll_elem_member_names(handle, cname)),
                ),
                coll_elem_packed_dims: std::rc::Rc::new(self.class_coll_elem_packed_dims(cname)),
                coll_elem_widths: std::rc::Rc::new(self.class_coll_elem_widths(cname)),
                writeback_formals: std::rc::Rc::new(writeback_formals),
                static_result_width,
                result_signed,
                param_able_result,
                formals,
            });
            self.compiled_method_plans
                .insert((cid, mid, spec_id), pre.clone());
            pre
        };
        // §8.13, §8.25: subclasses without parameters of their own share id 0,
        // so this plan may come from a sibling that binds a class or a string
        // where this object binds a vector, or the other way round.
        if spec_id == 0 && pre.returns_type_param {
            let binds_class =
                self.type_param_binding_kind(cname, &pre.return_type) == Some(TypeParamKind::Class);
            if pre.is_class_result != binds_class || pre.is_string_result != ret_is_string {
                return None;
            }
        }
        // Effective result width: instance-resolved for param-bounded packed
        // returns, else the static width from the plan. A type parameter bound
        // to a real or a string is a width-0 passthrough (see
        // `param_result_is_real` / `param_result_is_string`) — resolving the
        // bare `T` through module typedefs would otherwise yield an int width
        // and the compiled return would truncate the real, or chop a
        // multi-byte string to its trailing 4 bytes.
        let result_width = if self.param_result_is_real(cname, &pre.return_type)
            || self.param_result_is_string(cname, &pre.return_type)
        {
            0
        } else if pre.is_type_param_result {
            // §8.25, §13.4.1: `function T get();` returns the type bound to
            // `T`. `resolve_type_width` takes the bare name for an unknown
            // typedef of 32 bits, which cut every wider value.
            type_param_width.unwrap_or(0)
        } else if pre.param_able_result
            && let Some(w) = self.method_formal_param_width(handle, cname, &pre.return_type)
        {
            // §8.25: packed bounds and class typedefs use this specialization,
            // including a static call whose receiver handle is zero.
            w
        } else if pre.param_able_result {
            // The null handle (a free function) binds no class parameters,
            // so the parameter table needs no per-call copy.
            let w = if handle == 0 {
                resolve_type_width(
                    &pre.return_type,
                    Some(&self.module.parameters),
                    Some(self.method_typedef_widths()),
                )
            } else {
                let values: HashMap<String, Value> =
                    self.instance_value_params(handle).into_iter().collect();
                let scope = self.instance_param_env(&values);
                super::elaborate::resolve_type_width_env(
                    &pre.return_type,
                    Some(&scope),
                    Some(self.method_typedef_widths()),
                )
            };
            if w > 0 { w } else { pre.static_result_width }
        } else {
            pre.static_result_width
        };
        // A type parameter bound to a type with no width of its own (a real,
        // an unpacked struct, a virtual interface): the method compiler has
        // no such result, so the interpreter keeps the method. Subclasses
        // without parameters of their own share id 0 whatever they bind
        // (§8.13), so there the answer holds for this object only.
        if pre.is_type_param_result && result_width == 0 {
            if spec_id != 0 {
                self.compiled_method_skip.insert((cid, mid, spec_id));
            }
            return None;
        }

        // Intern the (class, method) identity and build the width signature —
        // the cache key. The specialization distinguishes local types even
        // with identical formal/result widths; interned ids + the plan's Rc'd
        // width Vec (an Rc clone per call, no allocation) so repeated calls to
        // a hot method lower its body ONCE and reuse the block.
        let key = (cid, mid, spec_id, pre.formal_widths.clone(), result_width);
        let entry = match self.compiled_method_block_cache.get(&key) {
            Some(super::bytecode::CompiledMethodOutcome::Block(e)) => e.clone(),
            // Negative-cached as non-compilable: skip straight to AST.
            Some(super::bytecode::CompiledMethodOutcome::Nil) => {
                return None;
            }
            None => 'disk: {
                // Persistent method cache (XEZIM_METHOD_CACHE): probe disk
                // BEFORE the admission walks and compilation — a warm run
                // must pay neither. The disk key is content-based (class
                // chain + widths + salt), not the elaboration-local memory
                // key. A miss falls through to compile-and-store below; a
                // garbage/corrupt payload is just a miss.
                let disk_key = method_cache_dir().and_then(|_| {
                    self.persisted_method_key(
                        handle,
                        cname,
                        method_name,
                        &pre.formal_widths,
                        result_width,
                    )
                });
                if let Some(k) = disk_key {
                    match self.load_persisted_method(k) {
                        Some(super::bytecode::PersistedMethodOutcome::Block {
                            block,
                            this_reg,
                            result_reg,
                        }) => {
                            let needs_decl_meta = Self::method_needs_decl_meta(&block, body);
                            let frame_arrays = super::bytecode::frame_array_shapes(&block);
                            let entry = super::bytecode::CompiledMethodEntry {
                                block: std::rc::Rc::new(block),
                                this_reg,
                                result_reg,
                                needs_decl_meta,
                                frame_arrays,
                            };
                            let rc = std::rc::Rc::new(entry);
                            self.compiled_method_block_cache.insert(
                                key,
                                super::bytecode::CompiledMethodOutcome::Block(rc.clone()),
                            );
                            break 'disk rc;
                        }
                        Some(super::bytecode::PersistedMethodOutcome::Nil) => {
                            self.compiled_method_block_cache
                                .insert(key, super::bytecode::CompiledMethodOutcome::Nil);
                            return None;
                        }
                        None => {} // miss: compile below
                    }
                }
                // Compile all-or-nothing. On any lowering failure, none the
                // key (so it is not retried per call) and fall to AST.
                let mut shadow_names = self.class_scoping_shadow_names(cname);
                // Members the heap cannot faithfully round-trip (arrays,
                // queues, assoc, structs, strings, reals) join the shadow-bail
                // set: any reference bails to AST instead of reading garbage.
                let nonloadable = self.class_nonloadable_member_names_for(handle, cname);
                // Dotted accesses share the same storage exclusions.
                let member_safe = self.loadable_class_members(cname, &nonloadable);
                shadow_names.extend(nonloadable);
                // Dispatch-handle members: the class-typed subset of the
                // bare set (the CallMethod gate requires BOTH — an integral
                // member like uvm_reg_field's `value` must not become a
                // dispatch base).
                let member_classes = self.class_typed_member_names_for(handle, cname);
                // Step 9a: string members — bare/dotted reads lower to
                // LoadClassMember (byte-vector Value round-trips verbatim).
                let string_members = self.class_string_member_names_for(handle, cname);
                // Step 6: body VarDecls of CLASS type hold heap handles in
                // registers; the compiler needs their names (it cannot see
                // the class table).
                let mut class_locals = self.class_typed_local_names(body);
                let cd_opt = self.module.classes.get(cname);
                // class-perf P2 (typed handle roots): declared class per
                // handle FORMAL and class-typed body LOCAL, so a dispatch
                // chain rooted at one (`sched.m_parent.get_phase_type()` —
                // uvm_phase::get_schedule) resolves STATICALLY instead of
                // refusing as an untyped root. Per-method and instance-
                // independent (declared types only), like every plan input.
                let mut handle_local_types = {
                    let mut m: HashMap<String, String> = HashMap::default();
                    for port in ports.iter().filter(|p| !pre.frame_formals.contains(&p.name.name)) {
                        if let Some(cls) = self
                            .typeref_class_name(&port.data_type)
                            .or_else(|| self.resolve_type_param_class_for(handle, cname, &port.data_type))
                        {
                            m.insert(port.name.name.clone(), cls);
                        } else if let Some(cd) = cd_opt {
                            if let crate::ast::types::DataType::TypeReference { name, .. } = &port.data_type {
                                if cd.type_param_names.iter().any(|p| p == &name.name.name)
                                    && !self.type_param_bound_non_integral(
                                        handle,
                                        cname,
                                        &name.name.name,
                                    )
                                    && !self.type_param_bound_enum(handle, cname, &name.name.name)
                                {
                                    m.insert(port.name.name.clone(), name.name.name.clone());
                                }
                            }
                        }
                    }
                    // A name declared with two classes in different blocks
                    // has no single static type; leave it untyped.
                    let mut conflict: HashSet<String> = HashSet::default();
                    let ports_typed: HashSet<String> = m.keys().cloned().collect();
                    for (n, t) in self.class_typed_local_types(body) {
                        match m.get(&n) {
                            Some(prev) if *prev != t && !ports_typed.contains(&n) => {
                                conflict.insert(n);
                            }
                            Some(_) => {}
                            None => {
                                m.insert(n, t);
                            }
                        }
                    }
                    for n in conflict {
                        m.remove(&n);
                    }
                    if let Some(cd) = cd_opt {
                        let mut tp_locals = HashMap::default();
                        for st in body {
                            Self::walk_type_param_locals(st, cd, &mut tp_locals);
                        }
                        for (vname, tp_name) in tp_locals {
                            let span = crate::ast::Span::dummy();
                            let dt = crate::ast::types::DataType::TypeReference {
                                name: Box::new(crate::ast::types::TypeName {
                                    scopes: Vec::new(),
                                    name: crate::ast::Identifier {
                                        name: tp_name.clone(),
                                        span,
                                    },
                                    span,
                                    bound: Default::default(),
                                }),
                                dimensions: Vec::new(),
                                type_args: Vec::new(),
                                span,
                            };
                            if let Some(cls) = self.resolve_type_param_class_for(handle, cname, &dt) {
                                class_locals.insert(vname.clone());
                                m.entry(vname).or_insert(cls);
                            } else if !self.type_param_bound_non_integral(handle, cname, &tp_name)
                                && !self.type_param_bound_enum(handle, cname, &tp_name)
                            {
                                m.entry(vname).or_insert(tp_name);
                            }
                        }
                    }
                    m
                };
                // Step 9e: method-name admission set for bare this-bounded
                // calls.
                let method_name_set = self.class_method_name_set(cname);
                // LRM 11.6/11.8.2: declared input widths of every callee
                // visible from this class, so the CallMethod lowerings can
                // give each ACTUAL its formal's context width.
                let method_formal_widths = self.class_method_formal_widths(cname);
                // Step 9f: parent-chain method names for `super.m` admission.
                let super_method_set = self.super_method_name_set(cname);
                // Step 9f: baked dispatch inputs — the defining class's
                // parent (super.m start class) and the §8.20 non-virtual
                // bare-call targets (first defining class per method name,
                // exactly the AST fallback's nonvirtual_target_class;
                // statics keep the virtual dispatch they have today).
                let class_parent = self
                    .module
                    .classes
                    .get(cname)
                    .and_then(|cd| cd.extends.clone());
                // Step 9g: static-member admission. Walk the parent chain
                // collecting `static_properties` (which ALSO contains class
                // localparams) and `param_defaults` (localparam names). A
                // name that exists as an INSTANCE property anywhere in the
                // chain, or a localparam (constant), is NOT admitted for
                // writes: the interpreter's own resolution for those
                // shapes is member-first / read-only, and the compiled
                // runtime walk starts at the baked defining class (= the
                // lexical class of every frame that runs this block).
                let mut static_members: HashSet<String> = HashSet::default();
                let mut const_names: HashSet<String> = HashSet::default();
                let mut instance_props: HashSet<String> = HashSet::default();
                let mut spec_scoped: HashSet<String> = HashSet::default();
                let mut vif_statics: HashSet<String> = HashSet::default();
                {
                    let mut cur = Some(cname.to_string());
                    let mut guard = 0;
                    while let Some(cn) = cur {
                        guard += 1;
                        if guard > 64 {
                            break;
                        }
                        if let Some(cd) = self.module.classes.get(&cn) {
                            let class_staticish: HashSet<String> = cd
                                .static_properties
                                .iter()
                                .chain(cd.param_defaults.iter().map(|(pn, _)| pn))
                                .cloned()
                                .collect();
                            for sp in cd.static_properties.iter() {
                                // §25.9: a static holding a virtual interface
                                // (declared so, or through a type parameter
                                // that may bind one) binds by name — the
                                // interpreter's `static_vif_bindings`.
                                if Self::static_is_vif_capable(&cd, sp) {
                                    vif_statics.insert(sp.clone());
                                } else {
                                    static_members.insert(sp.clone());
                                }
                            }
                            for (pn, _) in cd.param_defaults.iter() {
                                const_names.insert(pn.clone());
                            }
                            // `property_types` holds EVERY declared
                            // property (static ones too) — only names that
                            // are neither static nor localparam are
                            // instance properties.
                            for pn in cd.property_types.keys() {
                                if !class_staticish.contains(pn) {
                                    instance_props.insert(pn.clone());
                                }
                            }
                            // Step 9h: VALUE parameters of a PARAMETERIZED
                            // chain class are specialization-scoped at run
                            // time (ensure_spec_statics seeds them per sig);
                            // a baked LoadClassStatic(class, name) would
                            // read the default spec. Collect them here;
                            // applied below.
                            if self.class_is_parameterized(&cn) {
                                spec_scoped.extend(self.class_value_param_names(&cn));
                            }
                            cur = cd.extends.clone();
                        } else {
                            break;
                        }
                    }
                    for ip in instance_props.iter() {
                        static_members.remove(ip);
                        const_names.remove(ip);
                    }
                    // §8.9, §7: a STATIC collection (associative array,
                    // queue, dynamic or fixed-size array) has no scalar cell
                    // for `LoadClassStatic` to read: its elements, methods
                    // and whole-value reads keep their collection paths, and
                    // any other spelling of it (`this.fa[i]`, `fa` passed
                    // whole) stays on the interpreter.
                    let mut cur = Some(cname.to_string());
                    let mut guard = 0;
                    while let Some(cn) = cur
                        && guard < 64
                    {
                        guard += 1;
                        let Some(cd) = self.module.classes.get(&cn) else {
                            break;
                        };
                        let colls = cd.static_collections.iter().map(|(n, ..)| n);
                        for n in colls.chain(cd.static_fixed_arrays.iter().map(|(n, ..)| n)) {
                            if static_members.remove(n) {
                                shadow_names.insert(n.clone());
                            }
                        }
                        cur = cd.extends.clone();
                    }
                    // §7.2.2: a static unpacked struct has no scalar cell
                    // either; its members are separate cells.
                    for n in self.class_unpacked_struct_member_names(handle, cname) {
                        if static_members.remove(&n) {
                            shadow_names.insert(n);
                        }
                    }
                    // A localparam lives in BOTH sets after the union
                    // walk; it is READ-ONLY — drop it from the writable
                    // set (stores to it stay AST).
                    for lp in const_names.iter() {
                        static_members.remove(lp);
                    }
                }
                for vpn in spec_scoped.iter() {
                    static_members.remove(vpn);
                    const_names.remove(vpn);
                    shadow_names.insert(vpn.clone());
                }
                // A method naming a vif-capable static stays interpreted.
                for vs in vif_statics.iter() {
                    if !static_members.contains(vs) && !instance_props.contains(vs) {
                        shadow_names.insert(vs.clone());
                    }
                }
                let mut bare_targets: HashMap<String, String> = HashMap::default();
                for m in method_name_set.iter() {
                    if self.is_static_method(cname, m) {
                        continue;
                    }
                    if let Some(t) = self.nonvirtual_target_class(cname, m) {
                        bare_targets.insert(m.clone(), t);
                    }
                }
                // Step 9e: typed handle-chain admission inputs — the
                // method's own class and every class's handle-member types.
                // class-perf P2: Rc snapshot of the free-function table
                // (lazy, shared across every method compile).
                let free_fn_table = self.free_fn_table.clone().unwrap_or_else(|| {
                    let rc = std::rc::Rc::new(self.module.functions.as_map().clone());
                    self.free_fn_table = Some(rc.clone());
                    rc
                });
                // Walks every class: built once, shared by Rc across every
                // method compile. When `handle != 0` binds per-instance
                // TYPE-PARAMETER-bound property classes, only `cname`'s own
                // inner member map is copied lazily on the first new entry
                // rather than deep-cloning the design-wide nested map.
                let base_handle_member_types = match &self.class_handle_member_types_cache {
                    Some(rc) => rc.clone(),
                    None => {
                        let rc = std::rc::Rc::new(self.class_handle_member_types());
                        self.class_handle_member_types_cache = Some(rc.clone());
                        rc
                    }
                };
                let mut cname_handle_member_override: Option<HashMap<String, String>> = None;
                if handle != 0 {
                    let mut cur = Some(cname.to_string());
                    let mut seen = HashSet::default();
                    while let Some(cn) = cur {
                        if !seen.insert(cn.clone()) {
                            break;
                        }
                        if let Some(cd) = self.module.classes.get(&cn) {
                            for (p, dt) in cd.property_types.iter() {
                                if let Some(cls) =
                                    self.resolve_type_param_class_for(handle, &cn, dt)
                                {
                                    let already_present = match &cname_handle_member_override {
                                        Some(m) => m.contains_key(p),
                                        None => base_handle_member_types
                                            .get(cname)
                                            .is_some_and(|m| m.contains_key(p)),
                                    };
                                    if !already_present {
                                        let m = cname_handle_member_override.get_or_insert_with(
                                            || {
                                                base_handle_member_types
                                                    .get(cname)
                                                    .cloned()
                                                    .unwrap_or_default()
                                            },
                                        );
                                        m.insert(p.clone(), cls);
                                    }
                                }
                            }
                            cur = cd.extends.clone();
                        } else {
                            break;
                        }
                    }
                }
                let cname_handle_member_types: &HashMap<String, String> =
                    cname_handle_member_override
                        .as_ref()
                        .or_else(|| base_handle_member_types.get(cname))
                        .unwrap_or_else(|| {
                            static EMPTY: std::sync::OnceLock<HashMap<String, String>> =
                                std::sync::OnceLock::new();
                            EMPTY.get_or_init(HashMap::default)
                        });
                // class-perf P2: FOREACH loop variables over a collection
                // MEMBER whose element is a class handle (`foreach
                // (m_successors[succ])` — uvm_phase::m_find_successor_by_name)
                // get the element class, so `succ.get_schedule()` chains
                // resolve statically. Uses the same element-class entries
                // the Step 9e map feeds; collections over LOCALS stay
                // untyped (declined). Walk at any nesting depth.
                {
                    let member_elem_classes = cname_handle_member_types;
                    fn member_is_assoc(
                        sim: &Simulator,
                        cname: &str,
                        member: &str,
                    ) -> bool {
                        // A member is treated as ASSOCIATIVE (so a foreach
                        // first var iterates KEYS, not elements) when its key
                        // is carried by the class chain's assoc-key tables,
                        // or its typedef carries an associative unpacked dim.
                        let mut cur = Some(cname.to_string());
                        let mut seen = HashSet::default();
                        while let Some(cn) = cur {
                            if !seen.insert(cn.clone()) {
                                break;
                            }
                            let Some(cd) = sim.module.classes.get(&cn) else {
                                break;
                            };
                            if cd.assoc_key_types.contains_key(member)
                                || cd.static_assoc_key_types.contains_key(member)
                            {
                                return true;
                            }
                            if let Some(dt) = cd.property_types.get(member)
                                && let crate::ast::types::DataType::TypeReference {
                                    name: tn, ..
                                } = dt
                                && let Some(dims) =
                                    sim.module.typedef_unpacked_dims.get(&tn.name.name)
                                && dims.iter().any(|d| {
                                    matches!(
                                        d,
                                        crate::ast::types::UnpackedDimension::Associative { .. }
                                    )
                                })
                            {
                                return true;
                            }
                            if Simulator::class_declares_member(cd, member) {
                                return false;
                            }
                            cur = cd.extends.clone();
                        }
                        false
                    }
                    fn member_assoc_key_class(
                        sim: &Simulator,
                        cname: &str,
                        member: &str,
                        handle: usize,
                    ) -> Option<String> {
                        // Resolves the KEY class of an associative member.
                        // Two shapes reach here:
                        //  * a DIRECT-decl assoc member (`T p[KEY]` /
                        //    `uvm_phase p[]`): the foreach var iterates the
                        //    KEYS; resolve the key type-param through the
                        //    class chain's assoc-key tables. A NON-CLASS key
                        //    (string/int) yields None — it must NOT become a
                        //    handle local (`foreach (p[string]) { k }`).
                        //  * a TYPEDEF'd assoc type (`typedef bit edges_t
                        //    [uvm_phase];` + `edges_t m_successors;`): the
                        //    foreach loop var iterates the KEYS, whose class
                        //    the typedef's unpacked dim records.
                        let mut cur = Some(cname.to_string());
                        let mut seen = HashSet::default();
                        while let Some(cn) = cur {
                            if !seen.insert(cn.clone()) {
                                break;
                            }
                            let Some(cd) = sim.module.classes.get(&cn) else {
                                break;
                            };
                            if let Some(kt) = cd
                                .assoc_key_types
                                .get(member)
                                .or_else(|| cd.static_assoc_key_types.get(member))
                            {
                                let dt = crate::ast::types::DataType::TypeReference {
                                    name: Box::new(crate::ast::types::TypeName {
                                        scopes: Vec::new(),
                                        name: crate::ast::Identifier {
                                            name: kt.clone(),
                                            span: crate::ast::Span::dummy(),
                                        },
                                        span: crate::ast::Span::dummy(),
                                        bound: Default::default(),
                                    }),
                                    dimensions: Vec::new(),
                                    type_args: Vec::new(),
                                    span: crate::ast::Span::dummy(),
                                };
                                // Class binding -> handle local; non-class
                                // (string/int) -> not a handle local.
                                if let Some(cls) = sim.resolve_type_param_class_for(handle, &cn, &dt)
                                {
                                    return Some(cls);
                                }
                                // The declaring class's key table is
                                // authoritative; a shadowed redeclaration
                                // elsewhere is resolved there, not by the
                                // element class fallback below.
                                return None;
                            }
                            if let Some(dt) = cd.property_types.get(member)
                                && let crate::ast::types::DataType::TypeReference {
                                    name: tn, ..
                                } = dt
                                && let Some(dims) =
                                    sim.module.typedef_unpacked_dims.get(&tn.name.name)
                                && let [
                                    crate::ast::types::UnpackedDimension::Associative {
                                        data_type: Some(key),
                                        ..
                                    },
                                ] = dims.as_slice()
                            {
                                return sim.typeref_class_name(key);
                            }
                            cur = cd.extends.clone();
                        }
                        None
                    }
                    fn walk_foreach(
                        st: &Statement,
                        member_elem_classes: &HashMap<String, String>,
                        m: &mut HashMap<String, String>,
                        sim: &Simulator,
                        cname: &str,
                        handle: usize,
                    ) {
                        use crate::ast::stmt::StatementKind as SK;
                        if let SK::Foreach { array, vars, .. } = &st.kind {
                            if let ExprKind::Ident(h) = &array.kind
                                && h.root.is_none()
                                && h.path.len() == 1
                                && h.path[0].selects.is_empty()
                            {
                                let name = h.path[0].name.name.as_str();
                                let cls = if member_is_assoc(sim, cname, name) {
                                    // Assoc: the first var iterates KEYS. Only
                                    // a class key becomes a handle local; a
                                    // non-class key (string/int) stays a
                                    // NON-handle (so `k.substr()`/`k.len()`
                                    // lower to StrOps, not a class call).
                                    member_assoc_key_class(sim, cname, name, handle)
                                } else {
                                    member_elem_classes.get(name).cloned()
                                };
                                if let Some(cls) = cls
                                    && let Some(Some(v)) = vars.first()
                                {
                                    m.entry(v.name.clone()).or_insert_with(|| cls);
                                }
                            }
                        }
                        for sub in Simulator::sub_stmts(st) {
                            walk_foreach(sub, member_elem_classes, m, sim, cname, handle);
                        }
                    }
                    for st in body {
                        walk_foreach(
                            st,
                            member_elem_classes,
                            &mut handle_local_types,
                            self,
                            cname,
                            handle,
                        );
                    }
                }
                // Step 9g: DECLARED class types of bare lvalues — locals
                // (from the method body's own VarDecls), static members,
                // and instance members of the enclosing chain — filtered
                // to NON-parameterized classes (the ctor's specialization
                // is runtime state). Drives `lhs = new(...)` lowering.
                let mut new_type_map: HashMap<String, String> = HashMap::default();
                for (m, t) in cname_handle_member_types.iter() {
                    if !self.class_is_parameterized(t) {
                        new_type_map.insert(m.clone(), t.clone());
                    }
                }
                {
                    let mut cur = Some(cname.to_string());
                    let mut guard = 0;
                    while let Some(cn) = cur {
                        guard += 1;
                        if guard > 64 {
                            break;
                        }
                        if let Some(cd) = self.module.classes.get(&cn) {
                            for sp in cd.static_properties.iter() {
                                if let Some(dt) = cd.property_types.get(sp)
                                    && let Some(t) = self.typeref_class_name(dt)
                                    && !self.class_is_parameterized(&t)
                                {
                                    new_type_map.insert(sp.clone(), t);
                                }
                            }
                            cur = cd.extends.clone();
                        } else {
                            break;
                        }
                    }
                }
                // Step 9g locals: VarDecls at ANY nesting depth (a
                // `ctxt = new;` inside `else begin…end` — uvm_objection::
                // m_drop — has the same declared class as a top-level one).
                for (n, t) in self.class_typed_local_types(body) {
                    if !self.class_is_parameterized(&t) {
                        new_type_map.entry(n).or_insert(t);
                    }
                }
                // Locals declared with a TYPE PARAMETER of the defining
                // class (`T obj; obj = new(name);` — uvm_object_registry::
                // create_object): §8.25 makes T the class this
                // specialization binds, and the block cache key carries the
                // specialization, so the binding is fixed for this body.
                // Admitted only when the bound class is itself not
                // parameterized (ConstructObject names a class, not a
                // specialization).
                if let Some(cd) = self.module.classes.get(cname) {
                    let mut tp_locals = HashMap::default();
                    for st in body {
                        Self::walk_type_param_locals(st, cd, &mut tp_locals);
                    }
                    for (n, tp) in tp_locals {
                        let dt = crate::ast::types::DataType::TypeReference {
                            name: Box::new(crate::ast::types::TypeName {
                                scopes: Vec::new(),
                                name: crate::ast::Identifier {
                                    name: tp,
                                    span: crate::ast::Span::dummy(),
                                },
                                span: crate::ast::Span::dummy(),
                                bound: Default::default(),
                            }),
                            dimensions: Vec::new(),
                            type_args: Vec::new(),
                            span: crate::ast::Span::dummy(),
                        };
                        if let Some(t) = self.resolve_type_param_class_for(handle, cname, &dt)
                            && !self.class_is_parameterized(&t)
                        {
                            new_type_map.entry(n).or_insert(t);
                        }
                    }
                }
                // Element class of an instance ASSOCIATIVE member of the
                // chain, under the key `name[]`, for `m[key] = new(..)`
                // (§7.8, §8.8: the element's declared class). The element
                // type may be a type parameter of the declaring class
                // (`protected T pool[KEY]` in uvm_pool, which
                // uvm_object_string_pool::get fills with `pool[key] =
                // new(key)`); this specialization binds it. Same
                // non-parameterized restriction as above.
                {
                    // A formal or local of the same name shadows the member,
                    // and so does a property of a more-derived class.
                    let mut shadow: HashSet<String> = HashSet::default();
                    Self::collect_decl_names(body, &mut shadow);
                    shadow.extend(ports.iter().map(|p| p.name.name.clone()));
                    let mut cur = Some(cname.to_string());
                    let mut guard = 0;
                    while let Some(cn) = cur {
                        guard += 1;
                        if guard > 64 {
                            break;
                        }
                        let Some(cd) = self.module.classes.get(&cn) else {
                            break;
                        };
                        for m in cd
                            .assoc_properties
                            .keys()
                            .chain(cd.array_properties.keys())
                            .chain(cd.queue_properties.keys())
                        {
                            if cd.static_properties.contains(m) || shadow.contains(m) {
                                continue;
                            }
                            // The element must be a handle, not a row
                            // (`item_t aa[string][]`). A `new(..)` RHS is only
                            // legal on a handle, and `new[n]` is excluded at
                            // the store; a recorded shape double-checks it.
                            // (A key typed by a type parameter records none.)
                            if cd.prop_coll_shapes.get(m).is_some_and(|sh| sh.dims.len() != 1) {
                                continue;
                            }
                            let Some(dt) = cd.property_types.get(m) else {
                                continue;
                            };
                            let elem = self
                                .typeref_class_name(dt)
                                .or_else(|| self.resolve_type_param_class_for(handle, &cn, dt));
                            if let Some(t) = elem
                                && !self.class_is_parameterized(&t)
                            {
                                new_type_map.entry(format!("{m}[]")).or_insert(t);
                            }
                        }
                        shadow.extend(cd.property_types.keys().cloned());
                        cur = cd.extends.clone();
                    }
                }
                // Collect only the lexical aliases. Probe global class and
                // typedef tables by reference when a scoped call occurs.
                let mut scope_static_receivers = HashSet::default();
                {
                    let mut cur = Some(cname.to_string());
                    let mut guard = 0;
                    while let Some(cn) = cur {
                        guard += 1;
                        if guard > 64 {
                            break;
                        }
                        if let Some(cd) = self.module.classes.get(&cn) {
                            scope_static_receivers.extend(cd.typedef_targets.keys().cloned());
                            scope_static_receivers.extend(cd.type_param_names.iter().cloned());
                            cur = cd.extends.clone();
                        } else {
                            break;
                        }
                    }
                }
                let admission = self.compiled_method_admission.clone().unwrap_or_else(|| {
                    let mut facts = super::bytecode::MethodAdmission {
                        string_returns: self.class_unanimous_string_methods(),
                        ..Default::default()
                    };
                    for (class, declaration) in &self.module.classes {
                        if let Some(parent) = &declaration.extends {
                            facts.subclasses.entry(parent.clone())
                                .or_default().push(class.clone());
                        }
                        let mut fields = self.class_member_access_safe_names(class);
                        let string_fields = self.class_string_member_names(class);
                        fields.extend(string_fields.iter().cloned());
                        facts.instance_string_fields.insert(class.clone(), string_fields);
                        facts
                            .instance_string_colls
                            .insert(
                                class.clone(),
                                self.without_hidden_colls(
                                    self.class_string_coll_member_names(class),
                                ),
                            );
                        let widths: HashMap<String, u32> = fields
                            .iter()
                            .filter_map(|f| match self.class_prop_width_fixed(class, f) {
                                Some(Some(w)) if w > 0 => Some((f.clone(), w)),
                                _ => None,
                            })
                            .collect();
                        let owners = self.prop_owners(class);
                        let signed = widths
                            .keys()
                            .filter(|f| {
                                owners
                                    .get(f.as_str())
                                    .and_then(|(_, cd)| cd.properties.get(f.as_str()))
                                    .is_some_and(|sig| sig.is_signed)
                            })
                            .cloned()
                            .collect();
                        facts.instance_field_signed.insert(class.clone(), signed);
                        let ranges = fields
                            .iter()
                            .filter_map(|f| {
                                let range =
                                    self.class_prop_range(class, f, widths.get(f).copied())?;
                                Some((f.clone(), range))
                            })
                            .collect();
                        let indexed: HashMap<String, u32> = widths
                            .keys()
                            .filter_map(|f| {
                                let (ew, ..) =
                                    self.class_prop_packed_shape_for_class(class, f)?;
                                (ew > 1).then(|| (f.clone(), ew))
                            })
                            .collect();
                        if !indexed.is_empty() {
                            facts.instance_indexed_fields.insert(class.clone(), indexed);
                        }
                        facts.instance_field_ranges.insert(class.clone(), ranges);
                        facts.instance_field_widths.insert(class.clone(), widths);
                        if let Some(cd) = self.module.classes.get(class.as_str()) {
                            let mut chain = vec![std::sync::Arc::clone(cd)];
                            let mut cur_e = cd.extends.as_deref();
                            let mut seen = vec![class.as_str()];
                            while let Some(cn) = cur_e {
                                if seen.contains(&cn) {
                                    break;
                                }
                                seen.push(cn);
                                if let Some(acd) = self.module.classes.get(cn) {
                                    chain.push(std::sync::Arc::clone(acd));
                                    cur_e = acd.extends.as_deref();
                                } else {
                                    break;
                                }
                            }
                            // Reuse the inheritance walk. Only the effective declaration
                            // may supply the binding, never a hidden base property.
                            for (owner, cd) in seen.iter().zip(&chain) {
                                for (name, (iface, _)) in cd.virtual_iface_properties.iter() {
                                    facts.vif_instances.entry(iface.clone()).or_default();
                                    if cd.static_properties.contains(name)
                                        || cd.array_properties.contains_key(name)
                                        || cd.queue_properties.contains_key(name)
                                        || cd.assoc_properties.contains_key(name)
                                        || !self.class_vif_decl(class, name)
                                            .is_some_and(|(decl, _)| decl == *owner)
                                    {
                                        continue;
                                    }
                                    facts.vif_types.entry(class.clone()).or_default()
                                        .insert(name.clone(), iface.clone());
                                }
                            }
                            let tpl = self.inst_template(&chain);
                            if tpl.property_seed_keys.is_none() {
                                let mut slots: HashMap<String, u16> = HashMap::default();
                                for (i, k) in tpl.layout.keys.iter().enumerate() {
                                    if !k.contains("::") && i < u16::MAX as usize {
                                        slots.insert(k.clone(), i as u16);
                                    }
                                }
                                if !slots.is_empty() {
                                    facts.instance_field_slots.insert(class.clone(), slots);
                                }
                            }
                            if let Some(cd)=chain.first() {
                                for name in cd.param_types.keys() {
                                    if self.class_param_decl_is_struct(class,name) {
                                        facts.struct_parameters.insert((class.clone(),name.clone()));
                                    }
                                }
                            }
                            let shapes = self.compiled_struct_shapes(class);
                            if !shapes.is_empty() {
                                facts.struct_shapes.insert(class.clone(), shapes);
                            }
                            let struct_cells = self.struct_cell_widths(class);
                            if !struct_cells.is_empty() {
                                facts
                                    .instance_struct_cell_widths
                                    .insert(class.clone(), struct_cells);
                            }
                        }
                        facts.instance_fields.insert(class.clone(), fields);
                        let strings = self.class_string_coll_member_names(class);
                        let packed = self.class_coll_elem_packed_dims(class);
                        let mut colls = super::bytecode::ClassColls::default();
                        colls.row_members = owners.iter()
                            .filter(|(name, (_, cd))| {
                                cd.prop_coll_shapes.contains_key(name.as_str())
                                    || cd.array_nd_properties.contains_key(name.as_str())
                            })
                            .map(|(name, _)| name.clone())
                            .collect();
                        let structs = self.class_unpacked_struct_member_names(0, class);
                        colls.members = self
                            .without_hidden_colls(self.class_coll_member_names(class))
                            .into_iter()
                            .filter(|m| {
                                !strings.contains(m)
                                    && !packed.contains_key(m)
                                    && !structs.contains(m)
                            })
                            .collect();
                        let mut cur = Some(class.clone());
                        let mut guard = 0;
                        while let Some(c) = cur
                            && guard < 64
                        {
                            guard += 1;
                            let Some(cd) = self.module.classes.get(&c) else {
                                break;
                            };
                            colls.dense.extend(cd.queue_properties.keys().cloned());
                            for m in cd.queue_properties.keys().chain(cd.assoc_properties.keys())
                                .chain(cd.array_properties.keys())
                            {
                                if colls.signed_elems.contains(m) || colls.unsigned_elems.contains(m) {
                                    continue;
                                }
                                let (Some(sig), Some(dt)) =
                                    (cd.properties.get(m), self.class_prop_decl_type(cd, m))
                                else {
                                    continue;
                                };
                                let type_param = matches!(dt, DataType::TypeReference { name, .. }
                                    if !name.has_scope() && cd.type_param_names.contains(&name.name.name));
                                // §8.25, §6.14: neither a specialization-dependent
                                // element nor an opaque handle can be sized as a bit.
                                if type_param || matches!(self.resolve_dt_ref(dt),
                                    DataType::Simple { kind: crate::ast::types::SimpleType::Chandle, .. }
                                    | DataType::Interface { .. })
                                {
                                    colls.elem_widths.insert(m.clone(), 0);
                                    continue;
                                }
                                if !Self::integral_dt(self.resolve_dt_ref(dt)) {
                                    continue;
                                }
                                if sig.is_signed {
                                    colls.signed_elems.insert(m.clone());
                                } else {
                                    colls.unsigned_elems.insert(m.clone());
                                }
                                // Queues record the element width; for an
                                // associative member the property's own width is
                                // the element's (`assoc_elem_width`).
                                let w = match cd.queue_properties.get(m) {
                                    Some(&(w, _)) => Some(w),
                                    None => self.class_prop_width_fixed(&c, m).flatten(),
                                };
                                // These facts serve every specialization, and
                                // a parameterized class's element width can
                                // differ between them (§8.25).
                                if let Some(w) = w.filter(|&w| w > 0)
                                    && !self.class_chain_has_value_params(&c)
                                {
                                    if cd.array_properties.contains_key(m)
                                        && !cd.static_properties.contains(m)
                                        && !colls.row_members.contains(m)
                                        && !packed.contains_key(m)
                                        && !strings.contains(m)
                                        && !structs.contains(m)
                                    {
                                        colls.fixed_elements.insert(m.clone());
                                    }
                                    colls.elem_widths.insert(m.clone(), w);
                                }
                            }
                            cur = cd.extends.clone();
                        }
                        facts.instance_colls.insert(class.clone(), colls);
                        // Fixed scalar integral return types of methods in
                        // this class's hierarchy (walked from leaf to base so
                        // overrides win).
                        let mut mcur = Some(class.clone());
                        let mut mseen = HashSet::default();
                        let class_has_vparams = self.class_chain_has_value_params(class);
                        while let Some(mc) = mcur {
                            if !mseen.insert(mc.clone()) {
                                break;
                            }
                            let Some(mcd) = self
                                .module
                                .classes
                                .get(&mc)
                                .or_else(|| self.module.classes.get(mc.split('#').next().unwrap_or(&mc)))
                            else {
                                break;
                            };
                            for method in mcd.methods.values() {
                                use crate::ast::decl::ClassMethodKind as Kind;
                                let (Kind::Function(f) | Kind::Extern(f) | Kind::PureVirtual(f)) =
                                    &method.kind
                                else {
                                    continue;
                                };
                                let mname = &f.name.name.name;
                                if facts.method_return_types.contains_key(&(class.clone(), mname.clone())) {
                                    continue;
                                }
                                let is_type_param = matches!(
                                    &f.return_type,
                                    DataType::TypeReference { name, .. }
                                        if name.scopes.is_empty()
                                            && mcd.type_param_names.contains(&name.name.name)
                                );
                                if is_type_param
                                    || (class_has_vparams
                                        && !Self::packed_dims_are_constant(&f.return_type))
                                {
                                    continue;
                                }
                                if let Some((w, signed)) = self
                                    .scalar_formal_integral(&f.return_type)
                                    .or_else(|| self.enum_type_info(&f.return_type))
                                    .filter(|&(w, _)| w > 0)
                                {
                                    let base = class.split('#').next().unwrap_or(class).to_string();
                                    facts
                                        .method_return_types
                                        .entry((class.clone(), mname.clone()))
                                        .or_insert((w, signed));
                                    facts
                                        .method_return_types
                                        .entry((base, mname.clone()))
                                        .or_insert((w, signed));
                                }
                            }
                            mcur = mcd.extends.clone();
                        }
                        // §8.23 static methods of this class, for the
                        // null-handle dispatch at the call site. Keyed by the
                        // elaborated name AND its specialization-stripped base
                        // (a receiver's declared class may name either).
                        if !declaration.static_methods.is_empty() {
                            let base = class.split('#').next().unwrap_or(class).to_string();
                            for key in [class.clone(), base] {
                                facts
                                    .static_methods
                                    .entry(key)
                                    .or_default()
                                    .extend(declaration.static_methods.iter().cloned());
                            }
                        }
                        // Direct superclass (spec args stripped): the
                        // writeback-hierarchy walk in
                        // `emit_arg_slot_writeback` climbs this chain.
                        if let Some(parent) = self
                            .get_class_def(class)
                            .and_then(|cd| cd.extends.as_deref())
                        {
                            let parent = parent.split('#').next().unwrap_or(parent).to_string();
                            facts.class_parents.insert(class.clone(), parent);
                        }
                        for method in declaration.methods.values() {
                            use crate::ast::decl::ClassMethodKind as Kind;
                            let (name, ports) = match &method.kind {
                                Kind::Function(f) | Kind::Extern(f) | Kind::PureVirtual(f) => {
                                    (&f.name.name.name, &f.ports)
                                }
                                Kind::Task(t) => (&t.name.name.name, &t.ports),
                            };
                            for (index, port) in ports.iter().enumerate() {
                                if port.direction != PortDirection::Input {
                                    facts
                                        .writeback_positions
                                        .entry((class.clone(), name.clone()))
                                        .or_default()
                                        .insert(index);
                                }
                                if self.formal_is_unpacked_collection(class, port) {
                                    facts
                                        .coll_formal_positions
                                        .entry((class.clone(), name.clone()))
                                        .or_default()
                                        .insert(index);
                                }
                            }
                        }
                    }
                    // §13.5.1: a free function or task called from a method
                    // body binds its unpacked formals the same way.
                    let free_ports = (self.module.functions.iter())
                        .map(|(n, f)| (n, &f.ports))
                        .chain(self.module.tasks.iter().map(|(n, t)| (n, &t.ports)));
                    for (key, ports) in free_ports {
                        let name = key.rsplit(['.', ':']).next().unwrap_or(key);
                        for (index, port) in ports.iter().enumerate() {
                            if self.formal_is_unpacked_collection("", port) {
                                facts
                                    .coll_formal_positions
                                    .entry((String::new(), name.to_string()))
                                    .or_default()
                                    .insert(index);
                            }
                        }
                    }
                    // §8.14 / §8.10: a property some subclass redeclares is a
                    // separate variable, stored under `<Class>::p` in that
                    // subclass's objects. A read or write through a handle of
                    // an ancestor's static type must pick the copy per object
                    // (`shadowed_member_rewrite`), so the compiled member
                    // paths decline it for every ancestor of a redeclarer.
                    for cd in self.module.classes.values() {
                        let mut cur = cd.extends.as_deref();
                        let mut guard = 0;
                        while let Some(b) = cur
                            && guard < 64
                        {
                            guard += 1;
                            let base = b.split('#').next().unwrap_or(b);
                            let Some(bd) = self
                                .module
                                .classes
                                .get(b)
                                .or_else(|| self.module.classes.get(base))
                            else {
                                break;
                            };
                            for key in [b, base] {
                                if let Some(fields) = facts.instance_fields.get_mut(key) {
                                    for p in cd.properties.keys() {
                                        fields.remove(p);
                                    }
                                }
                                if let Some(colls) = facts.instance_colls.get_mut(key) {
                                    for p in cd.queue_properties.keys().chain(cd.assoc_properties.keys()) {
                                        colls.members.remove(p);
                                        colls.dense.remove(p);
                                        colls.signed_elems.remove(p);
                                        colls.unsigned_elems.remove(p);
                                        colls.elem_widths.remove(p);
                                    }
                                }
                            }
                            cur = bd.extends.as_deref();
                        }
                    }
                    // §8.20: non-virtual methods some subclass redeclares —
                    // the only calls whose static binding differs from the
                    // dynamic dispatch CallMethod performs.
                    let mut hidden: HashSet<&str> = HashSet::default();
                    for cd in self.module.classes.values() {
                        if cd.extends.is_none() {
                            continue;
                        }
                        for m in cd.methods.keys() {
                            if m == "new" || hidden.contains(m.as_str()) {
                                continue;
                            }
                            // Redeclared below an ancestor whose topmost
                            // declaration is not `virtual`: a handle of that
                            // ancestor's type binds statically (a `virtual`
                            // added lower down only affects handles below it).
                            let mut top_virtual = false;
                            let mut redeclares = false;
                            let mut cur = cd.extends.as_deref();
                            let mut guard = 0;
                            while let Some(b) = cur
                                && guard < 64
                            {
                                guard += 1;
                                let Some(bd) =
                                    self.module.classes.get(b.split('#').next().unwrap_or(b))
                                else {
                                    break;
                                };
                                if let Some(bm) = bd.methods.get(m) {
                                    redeclares = true;
                                    use crate::ast::decl::ClassQualifier as Q;
                                    top_virtual = bm.qualifiers.contains(&Q::Virtual)
                                        || bm.qualifiers.contains(&Q::Pure);
                                }
                                cur = bd.extends.as_deref();
                            }
                            if redeclares && !top_virtual {
                                hidden.insert(m.as_str());
                            }
                        }
                    }
                    let hidden: Vec<String> = hidden.into_iter().map(str::to_string).collect();
                    if !hidden.is_empty() {
                        let classes: Vec<String> = self.module.classes.keys().cloned().collect();
                        for class in classes {
                            for m in hidden.iter() {
                                if self.is_static_method(&class, m) {
                                    continue;
                                }
                                if let Some(t) = self.nonvirtual_target_class(&class, m) {
                                    facts
                                        .nonvirtual_targets
                                        .entry(class.clone())
                                        .or_default()
                                        .insert(m.clone(), t);
                                }
                            }
                        }
                    }
                    for iface in &self.module.interfaces {
                        facts.vif_instances.entry(iface.to_string()).or_default();
                    }
                    if !facts.vif_instances.is_empty() {
                        for inst in &self.module.instances {
                            if let Some(paths) = facts.vif_instances.get_mut(inst.def_name.as_str()) {
                                paths.push(inst.path.to_string());
                            }
                        }
                    }
                    for q in self.module.pkg_var_decls.keys() {
                        if let Some((_,n))=q.rsplit_once("::") {
                            let key=if self.contested_pkg_vars.contains(n){q.as_str()}else{n};
                            if self.signal_name_to_id.contains_key(key) && !self.module.arrays.contains_key(key)
                                && !self.module.associative_arrays.contains_key(key) && !self.module.parameters.contains_key(q) {
                                facts.package_cells.insert(q.clone(),key.to_owned());
                            }
                        }
                    }
                    let facts = std::rc::Rc::new(facts);
                    self.compiled_method_admission = Some(facts.clone());
                    facts
                });
                let bare_members =
                    self.bare_class_member_names(cname, &member_safe, &admission.subclasses);
                let dpi_fds = self.dpi_import_fd_table();
                let compiled = {
                    let mut bound_struct_formals = HashMap::default();
                    // §6.18 / §8.25: retain lexical aliases and resolve type
                    // parameters against this receiver's specialization.
                    let mut local_typedef_types = HashMap::default();
                    let mut unresolved_type_names = HashSet::default();
                    let mut method_enum_constants = HashMap::default();
                    let mut cur = Some(cname.to_string());
                    let mut seen = HashSet::default();
                    while let Some(cn) = cur {
                        if !seen.insert(cn.clone()) {
                            break;
                        }
                        let Some(cd) = self.module.classes.get(&cn) else {
                            break;
                        };
                        for name in cd.type_param_names.iter() {
                            let binding = self.obj_type_param(handle, &cn, name).and_then(
                                |binding| {
                                    if self.resolve_type_binding_dt(&binding).is_some_and(|ty| {
                                        matches!(self.resolve_dt_ref(&ty), DataType::Struct(su)
                                            if Self::spreads_member_wise(su))
                                    }) {
                                        Self::record_struct_formals(cd, name, &mut bound_struct_formals);
                                    }
                                    self.bound_type_dt(&binding)
                                        .or_else(|| self.bound_non_integral_dt(&binding))
                                },
                            );
                            if let Some(dt) = binding {
                                // §8.25: compile locals against this receiver's specialization.
                                local_typedef_types
                                    .entry(name.clone())
                                    .or_insert_with(|| dt.clone());
                                local_typedef_types.insert(format!("{cn}::{name}"), dt);
                            } else {
                                unresolved_type_names.insert(name.clone());
                            }
                        }
                        for (name, dt) in cd.typedef_targets.iter() {
                            if matches!(dt, DataType::Enum(_)) {
                                if let Some(members) = self.module.enum_members.get(name) {
                                    for (member, _) in members {
                                        if !instance_props.contains(member)
                                            && !static_members.contains(member)
                                            && !const_names.contains(member)
                                            && let Some(value) = self.class_enum_member(cname, member)
                                        {
                                            method_enum_constants.entry(member.clone()).or_insert(value);
                                        }
                                    }
                                }
                            }
                            // Keep the declaring class when an inherited alias
                            // is reached by a bare name from a derived method.
                            local_typedef_types.entry(name.clone()).or_insert_with(|| {
                                let span = crate::ast::Span::dummy();
                                DataType::TypeReference {
                                    name: Box::new(crate::ast::types::TypeName {
                                        scopes: vec![crate::ast::types::TypeScope {
                                            name: crate::ast::Identifier {
                                                name: cn.clone(),
                                                span,
                                            },
                                            type_args: vec![],
                                        }],
                                        name: crate::ast::Identifier {
                                            name: name.clone(),
                                            span,
                                        },
                                        span,
                                        bound: Default::default(),
                                    }),
                                    dimensions: vec![],
                                    type_args: vec![],
                                    span,
                                }
                            });
                            local_typedef_types.insert(format!("{cn}::{name}"), dt.clone());
                        }
                        // §6.19: bare anonymous-enum property members in a
                        // compiled method body resolve in the class scope,
                        // like typedef-enum members above.
                        for (member, _) in self.property_enum_members(cd) {
                            if !instance_props.contains(&member)
                                && !static_members.contains(&member)
                                && !const_names.contains(&member)
                                && let Some(value) = self.class_enum_member(cname, &member)
                            {
                                method_enum_constants.entry(member).or_insert(value);
                            }
                        }
                        cur = cd.extends.clone();
                    }
                    let mut compiler = BytecodeCompiler::new(
                        &self.signal_name_to_id,
                        &self.signal_signed,
                        &self.signal_widths,
                        &self.module.arrays,
                        &self.widths,
                    );
                    if let Some(mod_scope) = self.module_class_instance_scope(cname, handle) {
                        compiler.set_scope_hint(Some(mod_scope));
                    }
                    // §7.4.1: the same declared labels and packed strides
                    // govern signal stores in methods and processes.
                    compiler.set_packed_elem_widths(&self.module.packed_signal_elem_widths);
                    compiler.set_packed_full_dims(&self.module.packed_full_dims);
                    compiler.set_array_first_id(&self.array_first_id);
                    compiler.set_array_nd_first_id(&self.array_nd_first_id);
                    compiler.set_unpacked_structs(&self.unpacked_struct_leaves);
                    compiler.set_typedefs(&self.module.typedefs, &self.module.typedef_elem_widths);
                    compiler.set_typedef_types(&self.module.typedef_types);
                    Self::set_pattern_type_tables(&self.module, &mut compiler);
                    // §7.5/§7.10: a design-scope dynamic array or queue element
                    // is read and written by the interpreter (`array_operand`).
                    compiler.set_collection_denies(
                        &self.module.dynamic_arrays,
                        &self.module.queue_vars,
                    );
                    // Scope-level associative arrays are visible to compiled
                    // module and class methods, including class tasks.
                    compiler.set_assoc_arrays(&self.module.associative_arrays);
                    compiler.set_assoc_elem_widths(&self.module.assoc_elem_widths);
                    compiler.method_enum_constants = method_enum_constants;
                    compiler.method_frame_formal_names = (*pre.frame_formals).clone();
                    compiler.method_frame_leaves = (*pre.frame_leaves).clone();
                    compiler.method_pkg = cname
                        .strip_prefix("__free_fn__")
                        .filter(|p| !p.is_empty())
                        .or_else(|| self.module.class_decl_pkg.get(cname).map(String::as_str))
                        .map(|p| (p.to_string(), &self.module.parameters));
                    compiler.method_pkg_imports = Some(&self.module.def_pkg_imports);
                    compiler.class_scoped_enums = Some(match &self.class_scoped_enum_cache {
                        Some(rc) => rc.clone(),
                        None => {
                            let rc = std::rc::Rc::new(self.class_scoped_enums());
                            self.class_scoped_enum_cache = Some(rc.clone());
                            rc
                        }
                    });
                    compiler.set_method_formal_types(ports);
                    // §7.2, §13.4.1: unpacked-struct locals and result.
                    if let Some(sb) = &pre.struct_body {
                        compiler.method_result_leaves = sb.result_leaves.clone();
                        compiler.struct_leaf_vars = sb.struct_vars.clone();
                    }
                    // §6.21, §13.5: a free function keeps its array locals and
                    // the plan's array formals in frame arrays.
                    if cname.starts_with("__free_fn__")
                        && matches!(kind, CompiledBodyKind::Function(f)
                            if matches!(f.lifetime, Some(crate::ast::types::Lifetime::Automatic)))
                    {
                        compiler.allow_frame_arrays = true;
                        compiler.frame_array_formals = pre
                            .frame_array_formals
                            .iter()
                            .map(|&(i, _)| ports[i].name.name.clone())
                            .collect();
                    }
                    if let CompiledBodyKind::Function(function) = kind {
                        compiler.set_method_return_type(&function.return_type);
                        let pkg = cname.strip_prefix("__free_fn__");
                        compiler.method_return_two_state = self.return_var_two_state(
                            &function.return_type,
                            pkg.is_none().then_some(cname),
                            pkg.filter(|p| !p.is_empty()),
                        );
                    }
                    compiler.set_local_typedef_types(local_typedef_types);
                    compiler.set_unresolved_type_names(unresolved_type_names);
                    if handle != 0 && self.class_chain_has_value_params(cname) {
                        let owners = self.prop_owners(cname);
                        for f in &member_safe {
                            if let Some(w) = self.class_prop_width_impl(cname, Some(handle), f)
                                && w > 0
                            {
                                compiler.this_field_widths.insert(f.clone(), w);
                                if owners
                                    .get(f.as_str())
                                    .and_then(|(_, cd)| cd.properties.get(f.as_str()))
                                    .is_some_and(|sig| sig.is_signed)
                                {
                                    compiler.this_field_signed.insert(f.clone());
                                }
                            }
                        }
                    }
                    compiler.set_signal_real(&self.signal_real);
                    compiler.set_string_signals(&self.module.string_signals);
                    for port in ports {
                        if let Some(name) = self.compiled_vif_name(&port.data_type) {
                            compiler
                                .vif_registers
                                .insert(port.name.name.clone(), name.to_owned());
                        }
                    }
                    // §8.25: use the runtime specialization for int parameters.
                    // Other widths need the declaration's extension rules in
                    // mixed expressions, and aggregates need their layout.
                    if let Some(cd) = self.module.classes.get(cname) {
                        for name in self.class_value_param_names(cname) {
                            if let Some(dt @ DataType::IntegerAtom {
                                kind: crate::ast::types::IntegerAtomType::Int, ..
                            }) = cd.param_types.get(&name)
                                && super::elaborate::is_type_signed(dt)
                            {
                                compiler.value_parameters.insert(name);
                            }
                        }
                    }
                    let hidden = &self.class_member_names().hidden_colls;
                    if !hidden.is_empty()
                        && let Some(cd) = self.module.classes.get(cname)
                    {
                        // Only the lexical class's own one-dimensional properties.
                        let declared = |p: &String| {
                            hidden.contains(p)
                                && !cd.static_properties.contains(p)
                                && (cd.queue_properties.contains_key(p)
                                    || cd.assoc_properties.contains_key(p)
                                    || cd.array_properties.contains_key(p))
                                && !cd.array_nd_properties.contains_key(p)
                        };
                        compiler.lexical_collections.extend(
                            self.class_coll_member_names(cname)
                                .into_iter()
                                .filter(declared),
                        );
                        compiler.lexical_elements.extend(
                            self.class_coll_elem_member_names(handle, cname)
                                .into_iter()
                                .filter(declared),
                        );
                    }
                    // §8.25: these shapes belong to a single specialized
                    // method cache entry, never to class-wide admission data.
                    if handle != 0
                        && let Some(cd) = self.module.classes.get(cname)
                        && !cd.type_param_names.is_empty()
                    {
                        for (n, dt) in cd.property_types.iter() {
                            if let DataType::TypeReference { name, .. } = dt
                                && cd.type_param_names.contains(&name.name.name)
                                && !cd.static_properties.contains(n)
                                && !cd.array_properties.contains_key(n)
                                && !cd.queue_properties.contains_key(n)
                                && !cd.assoc_properties.contains_key(n)
                                && !cd.array_nd_properties.contains_key(n)
                                && let Some(su) = self.class_prop_struct(handle, n)
                                && Self::spreads_member_wise(&su)
                            {
                                let mut fields = Vec::new();
                                if self.gather_vm_fields(&su, "", 0, &mut fields)
                                    && !fields.is_empty()
                                {
                                    compiler.bound_shapes.insert(
                                        n.clone(),
                                        super::bytecode::StructShape {
                                            storage: super::bytecode::CellStorage::Object,
                                            fields,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    // §12.7.3: only cache invariant packed ranges. A specialized
                    // class must resolve its bounds from the active object.
                    if handle != 0
                        && let Some(cd) = self.module.classes.get(cname)
                        && cd.param_order.is_empty()
                        && cd.extends.is_none()
                    {
                        for p in cd.property_types.keys() {
                            if !cd.array_properties.contains_key(p)
                                && !cd.array_nd_properties.contains_key(p)
                                && !cd.queue_properties.contains_key(p)
                                && !cd.assoc_properties.contains_key(p)
                                && !cd.static_properties.contains(p)
                                && !self.class_member_names().hidden_colls.contains(p)
                            {
                                if let Some(dims) = self.class_prop_packed_dims_min1(handle, p) {
                                    compiler.class_foreach_bounds.insert(p.clone(), dims);
                                }
                                if let Some(su) = self.class_prop_struct(handle, p) {
                                    // A collection elsewhere in the struct prevents
                                    // a whole copy but not a fixed leaf selection.
                                    let spread = Self::spreads_member_wise(&su);
                                    for m in &su.members {
                                        let dt = self.resolve_dt_ref(&m.data_type);
                                        if self.type_is_unpacked_collection(&m.data_type) {
                                            continue;
                                        }
                                        let w = if Self::is_string_data_type(dt) {
                                            0
                                        } else if Self::integral_dt(dt) {
                                            super::elaborate::resolve_type_width(
                                                &m.data_type,
                                                Some(&self.module.parameters),
                                                Some(&self.module.typedefs),
                                            )
                                        } else {
                                            continue;
                                        };
                                        let signed = super::elaborate::is_type_signed_resolved(
                                            &m.data_type,
                                            &self.module.typedef_types,
                                        );
                                        for decl in &m.declarators {
                                            let key = decl.name.name.clone();
                                            if decl.dimensions.is_empty() {
                                                compiler
                                                    .scalar_fields
                                                    .insert((p.clone(), key), (w, signed, spread));
                                            } else if spread
                                                && let [a, b] = decl.dimensions.as_slice()
                                                && let Some((l, r)) = self.fixed_dim_span(a)
                                                && let Some((u, v)) = self.fixed_dim_span(b)
                                                && l.abs_diff(r) < 8
                                                && u.abs_diff(v) < 8
                                            {
                                                for i in l.min(r)..=l.max(r) {
                                                    for j in u.min(v)..=u.max(v) {
                                                        compiler.scalar_fields.insert(
                                                            (p.clone(), format!("{key}[{i}][{j}]")),
                                                            (w, signed, true),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    self.vm_indexed_fields(
                                        &su,
                                        p,
                                        0,
                                        &mut compiler.indexed_fields,
                                        &mut compiler.member_sequences,
                                    );
                                } else if let Some((width, ..)) =
                                    self.class_prop_packed_shape(handle, p)
                                    && width > 1
                                {
                                    compiler.indexed_fields.insert(p.clone(), width);
                                }
                            }
                        }
                    }
                    compiler.top_module_name = Some(self.module.name.clone());
                    compiler.vif_functions = Some(self.module.functions.as_map());
                    compiler.clocking_blocks = Some(&self.module.clocking_blocks);
                    compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
                    self.configure_method_collections(cname, &mut compiler);
                    compiler.bound_struct_formals = bound_struct_formals;
                    compiler.method_admission = Some(admission);
                    // issue-301 plan fact: multi-dim packed coll elements.
                    compiler.coll_elem_packed_dims = (*pre.coll_elem_packed_dims).clone();
                    compiler.coll_elem_widths = (*pre.coll_elem_widths).clone();
                    compiler.member_coll_strings =
                        self.class_string_coll_member_names_for(handle, cname);
                    compiler.typedef_coll_dims = self.local_typedef_coll_dims(
                        cname,
                        body,
                        &mut compiler.typedef_coll_strings,
                    );
                    // Formal aliases need the same unpacked-shape exclusion
                    // as body-local aliases before adding scalar register facts.
                    for port in ports {
                        if let DataType::TypeReference { name, .. } = &port.data_type {
                            let dims = super::elaborate::lookup_scoped_type(
                                name,
                                &self.module.typedef_unpacked_dims,
                            )
                            .filter(|dims| !dims.is_empty())
                            .cloned()
                            .or_else(|| {
                                let owner = name
                                    .scopes
                                    .last()
                                    .map_or(cname, |scope| scope.name.name.as_str());
                                Self::typedef_dims_via_tables(&self.module, owner, &name.name.name)
                                    .filter(|dims| !dims.is_empty())
                            });
                            if let Some(dims) = dims {
                                compiler
                                    .typedef_coll_dims
                                    .insert(super::bytecode::type_name_key(name), dims);
                            }
                        }
                    }
                    compiler.set_dpi_import_fds(dpi_fds);
                    compiler.set_deferred_callables(
                        &self.module.deferred_function_bodies,
                        &self.module.deferred_task_bodies,
                        &self.module.packages,
                    );
                    if method_trace_enabled() {
                        compiler.scope_hint = Some(format!("{}.{}", cname, method_name));
                    }
                    // §13.4, §23.6: a module-scope helper (`__free_fn__`, no
                    // package) reads its own instance's variables as signals.
                    if cname == "__free_fn__" {
                        if !method_name.contains('.') {
                            compiler.root_helper_decls = Some(&self.module.var_decl_types);
                        }
                        compiler.module_helper_scope = Some(
                            method_name
                                .rsplit_once('.')
                                .map_or_else(String::new, |(s, _)| s.to_string()),
                        );
                    }
                    if let Some(ref ov) = cname_handle_member_override {
                        compiler.set_handle_member_types_override(cname, ov);
                    }
                    // §13.5.2: the body as the compiler reads it, with each
                    // read struct leaf spelled as its frame key. A rewrite
                    // that fails leaves `t.a` as written, which the
                    // compiler declines (`frame_formal_read`).
                    let body: &[crate::ast::stmt::Statement] =
                        pre.struct_body.as_ref().map_or(body, |p| p.body.as_slice());
                    let leaf_body = (!pre.frame_leaves.is_empty()).then(|| {
                        let mut cur = body.to_vec();
                        for formal in pre.frame_formals.iter() {
                            let prefix = format!("{formal}.");
                            let keys: HashSet<String> = pre
                                .frame_leaves
                                .iter()
                                .filter(|(k, _)| k.starts_with(&prefix))
                                .map(|(k, _)| k.clone())
                                .collect();
                            if keys.is_empty() {
                                continue;
                            }
                            let handles = Self::handle_leaf_keys(&pre.frame_leaves);
                            if let Some((r, _)) = crate::compiler::struct_formal_leaves::rewrite(
                                &cur, formal, &keys, &handles,
                            ) {
                                cur = r;
                            }
                        }
                        cur
                    });
                    let body_refs: Vec<&crate::ast::stmt::Statement> =
                        leaf_body.as_deref().unwrap_or(body).iter().collect();
                    let compiler_outcome = compiler.compile_class_method(
                        &pre.formals,
                        &pre.class_formals,
                        &class_locals,
                        &method_name_set,
                        &super_method_set,
                        &class_parent,
                        &bare_targets,
                        &method_formal_widths,
                        &static_members,
                        &const_names,
                        &new_type_map,
                        &scope_static_receivers,
                        &handle_local_types,
                        &free_fn_table,
                        &self.pkg_enum_consts,
                        cname,
                        &base_handle_member_types,
                        &shadow_names,
                        &member_safe,
                        &bare_members,
                        &member_classes,
                        &string_members,
                        &pre.coll_members,
                        &pre.static_coll_members,
                        &pre.coll_elem_members,
                        &pre.string_formals,
                        &pre.writeback_formals,
                        Some((
                            &pre.fn_ret_name,
                            result_width,
                            pre.is_class_result,
                            pre.is_string_result,
                        )),
                        pre.is_collection_result,
                        &body_refs,
                    );
                    // §13.5.2: see `frame_array_block_ok`.
                    let ref_frame_formal = pre
                        .frame_array_formals
                        .iter()
                        .any(|&(_, d)| d == PortDirection::Ref);
                    let compiler_outcome = compiler_outcome
                        .filter(|(block, ..)| compiler.frame_array_block_ok(block, ref_frame_formal));
                    // Interface tokens have no AST-local alias table. Decline
                    // the whole activation if any statement still requires it.
                    compiler_outcome.filter(|(block, ..)| compiler.vif_registers.is_empty()
                        || !block.instructions.iter().any(|i| matches!(i,
                            super::bytecode::Insn::StmtFallback(..) |
                            super::bytecode::Insn::EvalExprFallback(..))))
                };

                // Step 9e: a STATIC method's frame has NO `this` — its
                // register 0 is a null seed. Any instruction that lowers
                // through the receiver (`CallMethod`/`CallCollMethod` on
                // `this`, `Load/StoreClassMember`, `Load/StoreCollElem`)
                // would silently read instance storage or dispatch
                // exec_method_call(handle=0) -> Value::zero —
                // uvm_sequence_library::m_static_check rejected every
                // registered sequence (SEQLIB/NOSEQS, 3623_rand). Statics
                // whose bodies never touch the receiver (pure formals +
                // package globals, e.g. `set_default`) still compile.
                let is_static = self.is_static_method(cname, method_name);
                let Some((block, this_reg, result_reg, _rv_reg)) = compiled else {
                    self.compiled_method_block_cache
                        .insert(key, super::bytecode::CompiledMethodOutcome::Nil);
                    if let Some(k) = disk_key {
                        self.store_persisted_method(
                            k,
                            &super::bytecode::PersistedMethodOutcome::Nil,
                        );
                    }
                    return None;
                };
                let uses_this = |i: &super::bytecode::Insn| {
                    use super::bytecode::Insn as I;
                    match i {
                        I::AppendStruct(h, ..) => *h == this_reg,
                        I::NewSequence(h, ..) => *h == this_reg,
                        I::LoadVifSignal(read) => read.owner == this_reg
                            || matches!(read.access, super::bytecode::VifAccess::CopyTo {..}),
                        I::CallScopedMethod(b_call_scoped_method) => { let (_, t, _, _, _) = (&b_call_scoped_method.dest, &b_call_scoped_method.this_reg, &b_call_scoped_method.target, &b_call_scoped_method.arg_start, &b_call_scoped_method.n_args); *t as usize == this_reg as usize},
                        I::CallMethod(b_call_method) => { let (_, h, _, _, _) = (&b_call_method.dest, &b_call_method.handle_reg, &b_call_method.target, &b_call_method.arg_start, &b_call_method.n_args); *h as usize == this_reg as usize }, I::CallCollMethod(b_call_coll_method) => { let (_, h, _, _, _, _) = (&b_call_coll_method.dest, &b_call_coll_method.handle_reg, &b_call_coll_method.target, &b_call_coll_method.arg_start, &b_call_coll_method.n_args, &b_call_coll_method.bare); *h as usize == this_reg as usize }, I::LoadClassMember(b_load_class_member) => { let (_, h, _) = (&b_load_class_member.reg0, &b_load_class_member.reg1, &b_load_class_member.r#ref); *h as usize == this_reg as usize }, I::StoreClassMember(b_store_class_member) => { let (h, _, _) = (&b_store_class_member.reg0, &b_store_class_member.reg1, &b_store_class_member.r#ref); *h as usize == this_reg as usize }, I::LoadCollElem(b_load_coll_elem) => { let (_, h, _, _) = (&b_load_coll_elem.dest, &b_load_coll_elem.handle_reg, &b_load_coll_elem.member, &b_load_coll_elem.index_reg); *h as usize == this_reg as usize }, I::StoreCollElem(b_store_coll_elem) => { let (h, _, _, _) = (&b_store_coll_elem.handle_reg, &b_store_coll_elem.member, &b_store_coll_elem.index_reg, &b_store_coll_elem.value_reg); *h as usize == this_reg as usize },
                        _ => false,
                    }
                };
                // §6.21: a `static` local lives in a register for the whole
                // block and reaches the persistent store only at exit. A call
                // out of the block could re-enter this same subroutine
                // (recursion) and see the stale stored value, which the
                // interpreter's write-through cell never shows; keep such
                // bodies on the interpreter. A `new` counts: the constructor
                // (§8.7) may call this subroutine back. A static the block
                // loads itself (`frozen`, not in `static_locals`) is written
                // only by its run-once initializer, so it cannot go stale.
                let calls_out = |i: &super::bytecode::Insn| {
                    use super::bytecode::Insn as I;
                    matches!(i, I::LoadVifSignal(read) if matches!(read.access, super::bytecode::VifAccess::Function))
                    || matches!(
                        i,
                        I::CallMethod(..)
                            | I::CallScopedMethod(..)
                            | I::CallFreeFunction(..)
                            | I::CallStaticScoped(..)
                            | I::ConstructObject(..)
                            | I::StmtFallback(..)
                            | I::EvalExprFallback(..)
                            | I::LoadDynElem(..)
                            | I::QueuePop(..)
                            | I::StoreDynElem(..)
                    )
                };
                let reentrant_static =
                    !block.static_locals.is_empty() && block.instructions.iter().any(calls_out);
                if (is_static && block.instructions.iter().any(uses_this)) || reentrant_static {
                    self.compiled_method_block_cache
                        .insert(key, super::bytecode::CompiledMethodOutcome::Nil);
                    if let Some(k) = disk_key {
                        self.store_persisted_method(
                            k,
                            &super::bytecode::PersistedMethodOutcome::Nil,
                        );
                    }
                    return None;
                }
                // Persist the compiled block for future runs. Blocks that
                // embed SigIds never persist (signal ids are per-design);
                // everything else in a block is name-keyed and content-
                // stable across designs that hash to the same key. The
                // `result_reg.is_some()` guard mirrors the `?` below: a
                // block this run declines to use is not persisted either,
                // so warm runs make exactly the decisions cold runs do.
                if let (Some(k), Some(rreg)) = (disk_key, result_reg) {
                    if !block.carries_sig_id() {
                        self.store_persisted_method(
                            k,
                            &super::bytecode::PersistedMethodOutcome::Block {
                                block: block.clone(),
                                this_reg,
                                result_reg: rreg,
                            },
                        );
                    }
                }
                // A block with no result register is declined. Cache that,
                // or every later call re-plans and re-lowers the whole body
                // only to fall back to the interpreter again.
                let Some(result_reg) = result_reg else {
                    self.compiled_method_block_cache
                        .insert(key, super::bytecode::CompiledMethodOutcome::Nil);
                    return None;
                };
                let needs_decl_meta = Self::method_needs_decl_meta(&block, body);
                let frame_arrays = super::bytecode::frame_array_shapes(&block);
                let entry = super::bytecode::CompiledMethodEntry {
                    block: std::rc::Rc::new(block),
                    this_reg,
                    result_reg,
                    needs_decl_meta,
                    frame_arrays,
                };
                let rc = std::rc::Rc::new(entry);
                self.compiled_method_block_cache.insert(
                    key,
                    super::bytecode::CompiledMethodOutcome::Block(rc.clone()),
                );
                rc
            }
        };
        let block = &entry.block;
        let this_reg = entry.this_reg;
        let result_reg = entry.result_reg;
        // §13.5.2: the struct leaves the body reads, from the frame entries
        // the binder filled; a call whose entries do not match the plan runs
        // on the interpreter.
        // §13.4.1: an unpacked-struct result's leaves start at the frame's
        // result leaves, which the binder seeded.
        let result_leaf_seeds: Vec<Value> = match &pre.struct_body {
            Some(sb) if !sb.result_leaves.is_empty() => {
                match self.frame_leaf_seeds(&sb.result_leaves) {
                    Some(v) => v,
                    None => return None,
                }
            }
            _ => Vec::new(),
        };
        let leaf_seeds = if pre.frame_leaves.is_empty() {
            Vec::new()
        } else {
            match self.frame_leaf_seeds_wb(&pre.frame_leaves, &pre.writeback_leaves) {
                Some(seeds) => seeds,
                None => {
                    if method_trace_enabled() {
                        use std::sync::OnceLock;
                        static SEEN: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
                            OnceLock::new();
                        let key = format!("{}.{}", cname, method_name);
                        SEEN.get_or_init(Default::default)
                            .lock()
                            .unwrap()
                            .insert(key.clone())
                            .then(|| eprintln!("[FALLBACK] leaf-seed-mismatch scope={key}"));
                    }
                    return None;
                }
            }
        };
        if method_trace_enabled() {
            use std::sync::OnceLock;
            static SEEN: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
                OnceLock::new();
            let key = format!("{}.{}", cname, method_name);
            SEEN.get_or_init(Default::default)
                .lock()
                .unwrap()
                .insert(key.clone())
                .then(|| eprintln!("[FALLBACK] runs-compiled scope={key}"));
        }
        // §6.21, §13.5: the activation's frame arrays, the array formals
        // copied in from the storage the binder filled. A call whose
        // formals cannot be read that way runs on the interpreter.
        let frame_arrays = if entry.frame_arrays.is_empty() {
            None
        } else {
            match self.frame_arrays_enter(&entry.frame_arrays, &pre.frame_array_formals, ports) {
                Some(fa) => Some(fa),
                None => return None,
            }
        };
        let saved_frame_arrays = frame_arrays
            .map(|(fa, entry)| (std::mem::replace(&mut self.frame_arrays, fa), entry));
        // Swap OUT whatever registers the CALLER's VM is using so this
        // method's execution gets a fresh file and a nested compiled method
        // (a `CallMethod` re-entering exec_method_call above) can never
        // clobber the caller's live registers mid-`exec_insns`. Restored
        // below even if the block defects.
        let saved_vm_regs = self.vm_regs.push_frame(block.num_regs as usize);
        let saved_foreach_arena = std::mem::take(&mut self.foreach_arena);
        // Seed `this` + formal registers from the bound locals frame (the
        // formals were already bound into the current frame above).
        let frame = self.local_stack.last();
        self.vm_regs[this_reg as usize] = Value::from_u64(handle as u64, 32);
        for (i, port) in ports.iter().enumerate() {
            let val = frame
                .and_then(|fr| fr.get(&port.name.name).cloned())
                .unwrap_or_else(|| Value::zero(32));
            let w = pre.formals[i].1;
            // `this` is reg `this_reg`; formals are the following registers.
            let reg = this_reg as usize + 1usize + i;
            if reg < block.num_regs as usize {
                let mut v = val;
                if w > 0 && v.width != w {
                    v = v.resize_for_assign(w);
                }
                self.vm_regs[reg] = v;
            }
        }
        // The leaf registers follow the formals (`compile_class_method`).
        let leaf_base = this_reg as usize + 1 + ports.len();
        let result_leaf_base = leaf_base + leaf_seeds.len();
        for (j, v) in leaf_seeds.into_iter().enumerate() {
            if leaf_base + j < block.num_regs as usize {
                self.vm_regs[leaf_base + j] = v;
            }
        }
        for (j, v) in result_leaf_seeds.into_iter().enumerate() {
            if result_leaf_base + j < block.num_regs as usize {
                self.vm_regs[result_leaf_base + j] = v;
            }
        }
        // Step 9e: seed a void/ctor result cell with the frame's implicit
        // return local — the interpreter seeded it before entry and its
        // epilogue reads it back (`return_value.or(implicit)`), so a body
        // that never writes the cell returns the identical value.
        // class-perf Step 9h: a CLASS-HANDLE result cell is seeded too —
        // `$cast(funcname, obj)` fits its write against the destination
        // cell's CURRENT width, and an unseeded reg (width 1) truncated
        // the handle to its low bit (uvm_sequence_base::create_item
        // returned null under the gate).
        // §8.25, §13.4.1: a type-parameter result starts at the default of
        // the type bound to it (x or 0), which only the frame has.
        // §13.4.1: a real result cell starts at the frame's 0.0.
        if pre.is_void_result
            || pre.is_class_result
            || pre.is_type_param_result
            || pre.is_real_result
            // §13.4.2: free functions may have a persistent result.
            || (cname.starts_with("__free_fn__") && !pre.is_string_result && !pre.is_collection_result)
            // §13.4.1: a named return type can be four-state even if a
            // same-named type elsewhere in the design is two-state.
            || matches!(&*pre.return_type, DataType::TypeReference { .. })
        {
            let reg = result_reg as usize;
            if reg < block.num_regs as usize {
                self.vm_regs[reg] = frame
                    .and_then(|fr| fr.get(&pre.fn_ret_name).cloned())
                    .unwrap_or_else(|| Value::zero(32));
            }
        }
        // §6.21: seed the body's STATIC locals (register-backed; the
        // compiler emits no seed — see `method_static_locals`) from the
        // persistent store, or the block's recorded default on the first
        // call, and open their sync entries so the exit
        // `sync_static_locals` persists the final register values. Keys
        // mirror the AST declaration site exactly (class/spec/subroutine-
        // qualified), so the AST path and the compiled path share one cell.
        if !block.static_locals.is_empty() {
            let sub_name = self
                .static_local_syncs
                .last()
                .map(|(n, _)| n.clone())
                .unwrap_or_default();
            let mut seeds: Vec<(String, usize, Value)> = Vec::new();
            for (nm, reg, default) in &block.static_locals {
                let key = match (
                    self.class_context_stack.last().and_then(|c| c.as_ref()),
                    self.current_spec.as_ref(),
                ) {
                    (Some(cn), Some((spec_base, sig))) if spec_base == cn => {
                        format!("{}#{}::{}::{}", cn, sig, sub_name, nm)
                    }
                    (Some(cn), _) => format!("{}::{}::{}", cn, sub_name, nm),
                    _ => format!("{}::{}", sub_name, nm),
                };
                let persisted = self.static_local_vars.get(&key).cloned();
                if let Some((_n, syncs)) = self.static_local_syncs.last_mut() {
                    syncs.push((nm.clone(), key));
                }
                seeds.push((
                    nm.clone(),
                    *reg as usize,
                    persisted.unwrap_or_else(|| default.clone()),
                ));
            }
            for (nm, reg, v) in seeds {
                if reg < self.vm_regs.len() {
                    self.vm_regs[reg] = v.clone();
                }
                if let Some(fr) = self.local_stack.last_mut() {
                    fr.make_mut().insert(nm, v);
                }
            }
        }
        // class-perf Step 9c: pre-record the type metadata that executing
        // the body's TOP-LEVEL VarDecls would write (class type, `#()`
        // args, container kind, typedef/enum name). The AST path records a
        // local's type when its VarDecl executes — top-level decls run at
        // method entry — so the compiled path must present the same picture
        // to `$cast`'s runtime type check (`cast_type_ok` reads
        // `class_of_var`/`enum_typename_of_var`, which consult these
        // overlays). Formals and the return cell were already recorded by
        // the binding loop above. Nested-block decls are NOT pre-recorded
        // (the interpreter records them only when the block runs); the
        // compiler declines a `$cast` with such a destination instead.
        if entry.needs_decl_meta {
            for st in body {
                if let crate::ast::stmt::StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                }
                | crate::ast::stmt::StatementKind::ParamDecl {
                    data_type,
                    declarators,
                    ..
                } = &st.kind
                {
                    let cn = self
                        .derive_var_decl_class_name(data_type)
                        .or_else(|| self.resolve_type_param_class_for(handle, cname, data_type));
                    for d in declarators {
                        if d.dimensions.is_empty() {
                            self.record_var_decl_type_metadata(
                                data_type,
                                &d.name.name,
                                cn.as_deref(),
                            );
                        }
                    }
                }
            }
        }
        // class-perf Step 9h: register the implicit fn-return local's
        // CLASS type, exactly as the interpreter's binding site does
        // (`record_local_class_type` + `var_class_types` for a
        // TypeReference return). Without it a `$cast(funcname, obj)`
        // inside a compiled body (uvm_sequence_base::create_item) fails
        // its runtime type check and nulls the return — `new_report_message`-
        // style implicit returns and bare-`new()` returns keep working too.
        if !pre.fn_ret_name.is_empty()
            && let crate::ast::types::DataType::TypeReference { name, .. } = &*pre.return_type
        {
            let cn = name.name.name.clone();
            if self.module.classes.contains_key(&cn) {
                let rn = pre.fn_ret_name.clone();
                self.record_local_class_type(&rn, &cn);
                class_metadata!(self.var_class_types, insert(rn, cn));
            }
        }
        let _prev_comp = if SAMPLER_READY.load(Ordering::Relaxed) {
            Some(CUR_METHOD_COMPILED.swap(true, Ordering::Relaxed))
        } else {
            None
        };
        // Run the block. Its statement fallbacks are interpreted code and
        // see the activation's string typing the AST path would set up.
        let string_frame = block.has_fallback.then(|| {
            let (is_function, string_ret) = match kind {
                CompiledBodyKind::Function(f) => (
                    true,
                    Self::is_string_data_type(&f.return_type).then_some(f.name.name.name.as_str()),
                ),
                _ => (false, None),
            };
            self.method_string_frame_begin(cname, ports, is_function, string_ret, None)
        });
        let saved_return_value = self.return_value.take();
        self.return_flag = false;
        self.exec_insns(&block.instructions);
        // §13.5.2: copy output, inout and ref frame-array formals back to
        // the binder's storage, which the epilogue writes to the actuals.
        if let Some((saved, entry_values)) = saved_frame_arrays {
            let fa = std::mem::replace(&mut self.frame_arrays, saved);
            self.frame_arrays_exit(
                fa,
                entry_values,
                &entry.frame_arrays,
                &pre.frame_array_formals,
                ports,
            );
        }
        if !pre.frame_array_formals.is_empty()
            && let CompiledBodyKind::Function(f) = kind
        {
            self.record_frame_array_aliases(f, &pre.frame_array_formals);
        }
        if let Some(f) = string_frame {
            self.method_string_frame_end(f);
        }
        // A StmtFallback for a `return …` statement executed through the
        // interpreter sets `return_value` — the compiled block's result
        // register never sees it (the compiler only bakes the Move for
        // return expressions it could LOWER). Mirror the interpreter's
        // `return_value.or(implicit)` epilogue: an explicit return wins.
        // (The interpreter seeds the implicit cell and reads it back; an
        // explicit `return x` overrode it the same way.)
        if let Some(rv) = self.return_value.take() {
            if (result_reg as usize) < self.vm_regs.len() {
                self.vm_regs[result_reg as usize] = rv;
            }
        }
        self.return_value = saved_return_value;
        if let Some(prev) = _prev_comp {
            CUR_METHOD_COMPILED.store(prev, Ordering::Relaxed);
        }
        let mut result = self
            .vm_regs
            .get(result_reg as usize)
            .cloned()
            .unwrap_or_else(|| Value::zero(32));
        // §13.5.2: the leaves of output, inout and ref struct formals go back
        // to the frame, which the epilogue copies to the actuals.
        if !pre.writeback_leaves.is_empty() {
            let leaf_base = this_reg as usize + 1 + ports.len();
            let vals: Vec<(String, Value)> = pre
                .writeback_leaves
                .iter()
                .filter_map(|&i| {
                    let key = pre.frame_leaves.get(i)?.0.clone();
                    Some((key, self.vm_regs.get(leaf_base + i)?.clone()))
                })
                .collect();
            if let Some(fr) = self.local_stack.last_mut() {
                let fr = fr.make_mut();
                for (k, v) in vals {
                    fr.insert(k, v);
                }
            }
        }
        // §13.4.1: write the result leaves to the frame and pack them as the
        // interpreter's epilogue packs an unpacked-struct result.
        if let Some(sb) = pre.struct_body.as_ref().filter(|sb| !sb.result_leaves.is_empty()) {
            let leaf_base = this_reg as usize + 1 + ports.len() + pre.frame_leaves.len();
            let vals: Vec<(String, Value)> = sb
                .result_leaves
                .iter()
                .enumerate()
                .filter_map(|(j, (k, _))| {
                    self.vm_regs.get(leaf_base + j).map(|v| (k.clone(), v.clone()))
                })
                .collect();
            if let Some(fr) = self.local_stack.last_mut() {
                let fr = fr.make_mut();
                for (k, v) in vals {
                    fr.insert(k, v);
                }
            }
            if let Some(su) = self.unpacked_struct_of(&pre.return_type) {
                result = self
                    .pack_unpacked_struct(&pre.fn_ret_name, &su)
                    .unwrap_or_else(|| Value::new(32));
            }
        }
        // class-perf row 2: copy non-INPUT formal registers back into the
        // bound locals frame BEFORE restoring the caller's register file,
        // so the interpreter's epilogue write-back (output_bindings snapshot
        // -> `assign_value` to the caller's actual) observes the body's
        // final values — exactly what the AST path's frame locals hold at
        // its own epilogue. Register width mirrors the AST path: stores in
        // the block resized to the same formal width the interpreter's
        // assignments would use, and w=0 (string/enum/class) formals keep
        // the register's raw value.
        if !pre.writeback_formals.is_empty() {
            let mut outs: Vec<(String, Value)> = Vec::new();
            for (i, port) in ports.iter().enumerate() {
                if pre.writeback_formals.iter().any(|n| n == &port.name.name) {
                    let reg = this_reg as usize + 1usize + i;
                    if let Some(v) = self.vm_regs.get(reg).cloned() {
                        outs.push((port.name.name.clone(), v));
                    }
                }
            }
            if !outs.is_empty()
                && let Some(fr) = self.local_stack.last_mut()
            {
                let fr = fr.make_mut();
                for (n, v) in outs {
                    fr.insert(n, v);
                }
            }
        }
        // §6.21: persist the final STATIC-local registers. The store is
        // written directly: for a scalar static the interpreter keeps
        // `static_local_vars` authoritative (write-through), so the exit
        // `sync_static_locals` deliberately skips it and a frame copy alone
        // would be dropped. The frame copy keeps the other statics' sync.
        if !block.static_locals.is_empty() {
            let keys: Vec<String> = self
                .static_local_syncs
                .last()
                .map(|(_, syncs)| {
                    block
                        .static_locals
                        .iter()
                        .map(|(nm, _, _)| {
                            syncs
                                .iter()
                                .find(|(n, _)| n == nm)
                                .map(|(_, k)| k.clone())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            for (i, (nm, reg, _)) in block.static_locals.iter().enumerate() {
                let Some(v) = self.vm_regs.get(*reg as usize).cloned() else {
                    continue;
                };
                if let Some(k) = keys.get(i)
                    && !k.is_empty()
                {
                    self.static_local_vars.insert(k.clone(), v.clone());
                }
                if let Some(fr) = self.local_stack.last_mut() {
                    fr.make_mut().insert(nm.clone(), v);
                }
            }
        }
        // Restore the CALLER's register file now that we're done with ours.
        self.vm_regs.pop_frame(saved_vm_regs);
        // Restore the caller's foreach key arena (swap-in above cleared the
        // callee's; the Vec's spare capacity is dropped with it).
        self.foreach_arena = saved_foreach_arena;
        // Clamp width (mirrors the interpreter's dyn_ret clamp) and stamp the
        // declared signedness for plainly-integral returns (mirrors its
        // §13.4.1 signedness stamp). A CLASS-HANDLE return is passed through
        // UNTOUCHED (no resize, no stamp) exactly like the interpreter, which
        // never resizes/stamps a non-`plainly_integral` (Typeref) return.
        // class-perf collection-return: the value left via
        // `pending_ret_collection` (the `RetCollection` exec arm); the result
        // register is dead — return a placeholder, untouched, like a class
        // handle. (The stale-pending fall-off-end semantics match the
        // interpreter: it only clears pending inside Return statements too.)
        let mut result = result;
        if pre.is_collection_result {
            return Some(Value::zero(32));
        }
        if result.is_real && !pre.is_class_result && !pre.is_void_result {
            result = Self::compiled_ret_from_real(&result, result_width);
        }
        if result_width > 0 && (result.width != result_width || result.is_fill) {
            result = result.resize_for_assign(result_width);
        }
        if !pre.is_class_result && !pre.is_void_result && !result.is_real {
            result.is_signed = pre.result_signed;
        }
        Some(result)
    }

    /// class-perf P3: build (or permanently decline) the direct-call entry
    /// for `dclass.method`, from the cached plan + compiled block. Returns
    /// the entry when direct-callable. Pure lookup + a one-time insn scan;
    /// the result is memoized in `compiled_fast_calls`.
    pub(super) fn vm_fast_entry_for(
        &mut self,
        dclass: &str,
        method: &str,
        mdef: &std::sync::Arc<crate::ast::decl::ClassMethod>,
        spec_id: u32,
    ) -> Option<std::rc::Rc<FastCallEntry>> {
        use super::bytecode::Insn;
        let crate::ast::decl::ClassMethodKind::Function(f) = &mdef.kind else {
            // Tasks / pure-virtual prototypes never have a compiled plan;
            // no memoization needed — the plan lookup below will keep
            // returning None.
            return None;
        };
        let body: &[crate::ast::stmt::Statement] = &f.items;
        let ids = &self.compiled_class_method_ids;
        let (cid, mid) = match (ids.get(dclass), ids.get(method)) {
            (Some(&c), Some(&m)) => (c, m),
            _ => return None, // never interned: never compiled
        };
        if let Some(state) = self.compiled_fast_calls.get(&(cid, mid, spec_id)) {
            return match state {
                FastCallState::Entry(rc) => Some(rc.clone()),
                FastCallState::Never => None,
                FastCallState::Pending => None, // re-probed below
            };
        }
        let never = |sim: &mut Self| {
            sim.compiled_fast_calls
                .insert((cid, mid, spec_id), FastCallState::Never);
        };
        let Some(pre) = self
            .compiled_method_plans
            .get(&(cid, mid, spec_id))
            .cloned()
        else {
            return None; // no plan yet: this call goes the interpreter route
        };
        // Shape guards (permanent): non-input formals need the interpreter's
        // write-back epilogue; a param-bounded return needs the instance's
        // param scope; static methods dispatch through exec_static_method.
        // NOTE: a class whose methods carry a header `#(...)` list is NOT
        // excluded here: by the time this function runs, `pre` is a compiled
        // PLAN for this concrete method (the interpreter path `try_run_compiled_method`
        // already compiled and runs it), so the block is specialization-correct.
        // The body/instruction guards below (static locals, fallback insns)
        // are what genuinely forbid a frame-free run.
        // A type-parameter return under id 0 may be bound differently in the
        // next receiver (see `returns_type_param`), which only the full route
        // checks.
        // A frame formal (§13.5.2) exists only in the binder's frame, which
        // the direct call never builds.
        if pre.param_able_result
            || (spec_id == 0 && pre.returns_type_param)
            || !pre.frame_formals.is_empty()
            || !pre.frame_array_formals.is_empty()
            || pre.struct_body.as_ref().is_some_and(|b| !b.result_leaves.is_empty())
            || self.is_static_method(dclass, method)
        {
            never(self);
            return None;
        }
        // §13.5.2: a `ref` / `inout` scalar formal is copied in from the
        // caller's argument slot and its final value copied back out — the
        // write-back the interpreter route performs through arg temps. An
        // `output` formal starts at its type's default instead, and a real
        // or aggregate one is coerced on the way back; those keep that route.
        let writeback: Box<[usize]> = if pre.writeback_formals.is_empty() {
            Box::new([])
        } else {
            use crate::ast::types::PortDirection;
            let scalar: Vec<usize> = self
                .vm_writeback_scalar_positions(dclass, method, 0)
                .into_iter()
                .map(|(i, _)| i)
                .collect();
            let mut pos = Vec::new();
            for (i, port) in f.ports.iter().enumerate() {
                if !pre.writeback_formals.iter().any(|n| n == &port.name.name) {
                    continue;
                }
                let copy_in = matches!(port.direction, PortDirection::Ref | PortDirection::Inout);
                let real = self.dt_is_real(&port.data_type);
                if !copy_in || real || !scalar.contains(&i) {
                    never(self);
                    return None;
                }
                pos.push(i);
            }
            pos.into_boxed_slice()
        };
        // class-perf collection-return: the callee returns via the
        // `pending_ret_collection` / `vm_ret_vals` side channel. A VM->VM
        // direct call CAN carry this when `vm_try_direct_call` re-stashes the
        // block's `RetCollection` flat values into `vm_ret_vals` for the
        // caller's `AssignPendingColl`; we no longer blacklist it here. The
        // instruction guards below (static locals, fallback insns) and the
        // transport in `vm_try_direct_call` keep such a call correct.
        let key = (
            cid,
            mid,
            spec_id,
            pre.formal_widths.clone(),
            pre.static_result_width,
        );
        let Some(super::bytecode::CompiledMethodOutcome::Block(rc_entry)) =
            self.compiled_method_block_cache.get(&key).cloned()
        else {
            return None; // block not compiled yet (Pending)
        };
        // Body guards (permanent): a `static` local needs the §6.21
        // static-local sync frame the fast path does not open.
        let body_has_static_local = body.iter().any(|st| {
            fn has_static(st: &crate::ast::stmt::Statement) -> bool {
                if let crate::ast::stmt::StatementKind::VarDecl {
                    lifetime: Some(crate::ast::types::Lifetime::Static),
                    declarators,
                    ..
                } = &st.kind
                    && !declarators.is_empty()
                {
                    return true;
                }
                Simulator::sub_stmts(st).into_iter().any(has_static)
            }
            has_static(st)
        });
        if body_has_static_local {
            never(self);
            return None;
        }
        // Instruction guards (permanent): the block must be frame-free —
        // no interpreter re-entry that resolves NAMES against the binding
        // loop's frames (EvalExprFallback/StmtFallback would read formals
        // the fast path never records into `var_class_types`/
        // `class_of_var`-style metadata), no process-local loads, and no
        // `$cast` (its runtime type check reads the binding loop's
        // per-formal class/enum recordings). Note `InitLocalColl` is NOT
        // forbidden: it declares empty local-collection storage with no
        // formal reads, and the fast paths already open a `local_dyn` frame
        // (via `push_queue_frame`) so the per-call `@key` registration is
        // correct and cleaned up on exit.
        let block = rc_entry.block.clone();
        let has_forbidden = block.instructions.iter().any(needs_method_frame);
        if has_forbidden {
            never(self);
            return None;
        }
        // Per-formal coercion, replicating the interpreter's binding loop
        // (see exec_method_in_class_hierarchy): class/string formals bind
        // as passed; an integral TypeReference typedef resizes and stamps;
        // a concrete-signed type-param/enum formal keeps the caller's width
        // but stamps signed; IntegerAtom / literal-packed formals resize to
        // the declared width and stamp; other packed formals keep width.
        // §13.5: a `real` formal converts an integral actual in the
        // interpreter's binder, which the per-formal coercion cannot.
        if f.ports.iter().any(|p| Self::dt_is_plain_real(&p.data_type)) {
            never(self);
            return None;
        }
        use crate::ast::types::DataType as DT;
        let mut coerce: Vec<(Box<str>, u32, Option<bool>)> = Vec::with_capacity(f.ports.len());
        for (i, port) in f.ports.iter().enumerate() {
            let dt = &port.data_type;
            let c = if self.typeref_names_class(dt) || Self::is_string_data_type(dt) {
                (0, None)
            } else if matches!(dt, DT::TypeReference { .. }) {
                if let Some((pw, signed)) = self.scalar_formal_integral(dt) {
                    // `scalar_formal_integral` sizes a class typedef from module
                    // scope; the plan's width is this specialization's.
                    (pre.formal_widths.get(i).copied().unwrap_or(pw), Some(signed))
                } else if self.type_is_signed_concrete(dt) {
                    (0, Some(true))
                } else {
                    (0, None)
                }
            } else if matches!(dt, DT::IntegerAtom { .. }) || Self::packed_dims_are_constant(dt) {
                let pw = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                (pw.max(1), Some(super::elaborate::is_type_signed(dt)))
            } else if super::elaborate::is_type_signed(dt) {
                (0, Some(true))
            } else {
                (0, None)
            };
            coerce.push((port.name.name.clone().into_boxed_str(), c.0, c.1));
        }
        // The interpreter's implicit-return-cell init (see the binding
        // loop): string -> empty string; real -> 0.0; two-state -> zero;
        // otherwise a 4-state x of the declared width (a class/
        // TypeReference return resolves to width 0 -> 1).
        let seed = if Self::is_string_data_type(&pre.return_type) {
            Value::from_string("")
        } else {
            let rw = super::elaborate::resolve_type_width(
                &pre.return_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            if self.dt_is_real(&pre.return_type) {
                Value::from_f64(0.0)
            } else if pre.is_class_result || pre.is_void_result || self
                .return_var_two_state(&pre.return_type, Some(dclass), None)
                .unwrap_or_else(|| super::elaborate::is_type_two_state(&pre.return_type))
            {
                Value::zero(rw)
            } else {
                Value::new(rw)
            }
        };
        let meaningful: Vec<&Insn> = block
            .instructions
            .iter()
            .filter(|i| !matches!(i, Insn::Nop) && !matches!(i, Insn::Move(d, s) if d == s))
            .collect();
        // A cell load also needs the field path and possibly an index.
        let getter_field = if coerce.is_empty()
            && !meaningful
                .iter()
                .any(|i| matches!(i,Insn::LoadClassMember(b) if b.cell.is_some()))
        {
            match meaningful.as_slice() {
                [Insn::LoadClassMember(bx)]
                    if bx.reg1 == rc_entry.this_reg && bx.reg0 == rc_entry.result_reg =>
                {
                    Some(bx.r#ref.field.as_ref())
                }
                [Insn::LoadClassMember(bx), Insn::Move(rd, s)]
                    if bx.reg1 == rc_entry.this_reg && *rd == rc_entry.result_reg && *s == bx.reg0 =>
                {
                    Some(bx.r#ref.field.as_ref())
                }
                [Insn::LoadClassMember(bx), Insn::Resize(rd, _)]
                    if bx.reg1 == rc_entry.this_reg && *rd == rc_entry.result_reg && *rd == bx.reg0 =>
                {
                    Some(bx.r#ref.field.as_ref())
                }
                [
                    Insn::LoadClassMember(bx),
                    Insn::Move(rd, s),
                    Insn::Resize(rrd, _),
                ] if bx.reg1 == rc_entry.this_reg
                    && *rd == rc_entry.result_reg
                    && *s == bx.reg0
                    && *rrd == *rd =>
                {
                    Some(bx.r#ref.field.as_ref())
                }
                _ => None,
            }
        } else {
            None
        };
        let setter_field = if coerce.len() == 1 {
            match meaningful.as_slice() {
                // A struct member cell (`p.a = x`) is fitted to the member
                // width by the instruction itself, which the setter shortcut
                // skips.
                [Insn::StoreClassMember(bx)]
                    if bx.reg0 == rc_entry.this_reg
                        && bx.reg1 == rc_entry.this_reg + 1
                        && bx.r#ref.agg_width.is_none() =>
                {
                    Some(bx.r#ref.field.as_ref())
                }
                [Insn::Move(v2, v1), Insn::StoreClassMember(bx)]
                    if bx.reg0 == rc_entry.this_reg
                        && *v1 == rc_entry.this_reg + 1
                        && *v2 == bx.reg1
                        && bx.r#ref.agg_width.is_none() =>
                {
                    Some(bx.r#ref.field.as_ref())
                }
                _ => None,
            }
        } else {
            None
        };
        let accessor = if !writeback.is_empty() {
            FastAccessor::None
        } else if let Some(f) = getter_field {
            FastAccessor::Getter(Box::from(f))
        } else if let Some(f) = setter_field {
            FastAccessor::Setter(Box::from(f))
        } else {
            FastAccessor::None
        };
        let is_pure_leaf_insn = |insn: &Insn| {
            matches!(
                insn,
                Insn::LoadConst(..)
                    | Insn::LoadSignal(..)
                    | Insn::LoadSignalSigned(..)
                    | Insn::LoadProcessStatus(..)
                    | Insn::Resize(..)
                    | Insn::Add(..)
                    | Insn::Sub(..)
                    | Insn::Mul(..)
                    | Insn::Div(..)
                    | Insn::Mod(..)
                    | Insn::BitAnd(..)
                    | Insn::BitOr(..)
                    | Insn::BitXor(..)
                    | Insn::BitXnor(..)
                    | Insn::LogAnd(..)
                    | Insn::LogOr(..)
                    | Insn::Eq(..)
                    | Insn::Neq(..)
                    | Insn::CaseEq(..)
                    | Insn::CasezEq(..)
                    | Insn::CasexEq(..)
                    | Insn::CaseLut(..)
                    | Insn::CaseJump(..)
                    | Insn::CaseMaskJump(..)
                    | Insn::CmpBranch(..)
                    | Insn::CmpBranchConst(..)
                    | Insn::MoveResize(..)
                    | Insn::Format(..)
                    | Insn::StrOp(..)
                    | Insn::Lt(..)
                    | Insn::Leq(..)
                    | Insn::Gt(..)
                    | Insn::Geq(..)
                    | Insn::Shl(..)
                    | Insn::Shr(..)
                    | Insn::AShr(..)
                    | Insn::BitNot(..)
                    | Insn::LogNot(..)
                    | Insn::Negate(..)
                    | Insn::ReduceAnd(..)
                    | Insn::ReduceOr(..)
                    | Insn::ReduceXor(..)
                    | Insn::BitSelect(..)
                    | Insn::BitSelectConst(..)
                    | Insn::RangeSelect(..)
                    | Insn::RangeSelectW(..)
                    | Insn::RangeSelectConst(..)
                    | Insn::Concat(..)
                    | Insn::Replicate(..)
                    | Insn::BranchIfFalse(..)
                    | Insn::BranchUnlessZero(..)
                    | Insn::BranchIfSignalFalse(..)
                    | Insn::Select(..)
                    | Insn::Jump(..)
                    | Insn::Move(..)
                    | Insn::SetSigned(..)
                    | Insn::ClearSigned(..)
                    | Insn::DropXz(..)
                    | Insn::RealToInt(..)
                    | Insn::Pow(..)
                    | Insn::LoadClassMember(..)
                    | Insn::StoreClassMember(..)
                    | Insn::Nop
                    | Insn::LoadSignalRange(..)
                    | Insn::LoadSignalRangeDyn(..)
                    | Insn::LoadSignalBit(..)
                    | Insn::BinOpConst(..)
                    | Insn::BinOpConstAdd2(..)
            )
        };
        let is_pure_leaf = block.instructions.iter().all(is_pure_leaf_insn);
        let is_light_vm = is_pure_leaf
            || block.instructions.iter().all(|insn| {
                is_pure_leaf_insn(insn)
                    || matches!(insn, Insn::CallMethod(..) | Insn::CallScopedMethod(..))
            });
        let real_formals_tmp: Box<[bool]> = Box::new([]);
        let entry = std::rc::Rc::new(FastCallEntry {
            real_formals: real_formals_tmp.clone(),
            block,
            this_reg: rc_entry.this_reg,
            result_reg: rc_entry.result_reg,
            coerce,
            seed,
            result_width: pre.static_result_width,
            result_signed: pre.result_signed,
            is_class_result: pre.is_class_result,
            is_void_result: pre.is_void_result,
            seed_result: pre.is_void_result || pre.is_class_result
                || matches!(&*pre.return_type, DataType::TypeReference { .. }),
            accessor,
            writeback,
            is_pure_leaf,
            is_light_vm,
        });
        self.compiled_fast_calls
            .insert((cid, mid, spec_id), FastCallState::Entry(entry.clone()));
        Some(entry)
    }
    /// Fast-call twin of `vm_fast_entry_for` for free (package-scope)
    /// functions compiled under the synthetic `__free_fn__<pkg>` class.
    /// Same plan gates minus the receiver-specific ones (no `this`, no
    /// accessors, no parameterized-class or static-method concerns).
    pub(super) fn vm_fast_free_fn_entry_for(
        &mut self,
        cname: &str,
        fname: &str,
        fd: &FunctionDeclaration,
    ) -> Option<std::rc::Rc<FastCallEntry>> {
        let ids = &self.compiled_class_method_ids;
        let (cid, mid) = match (ids.get(cname), ids.get(fname)) {
            (Some(&c), Some(&m)) => (c, m),
            _ => return None, // never interned: never compiled
        };
        if let Some(state) = self.compiled_fast_calls.get(&(cid, mid, 0)) {
            return match state {
                FastCallState::Entry(rc) => Some(rc.clone()),
                FastCallState::Never => None,
                FastCallState::Pending => None, // re-probed below
            };
        }
        let never = |sim: &mut Self| {
            sim.compiled_fast_calls
                .insert((cid, mid, 0), FastCallState::Never);
        };
        if self.compiled_method_skip.contains(&(cid, mid, 0)) {
            never(self);
            return None;
        }
        let Some(pre) = self.compiled_method_plans.get(&(cid, mid, 0)).cloned() else {
            return None; // no plan yet: this call goes the interpreter route
        };
        if !pre.writeback_formals.is_empty()
            || !pre.frame_formals.is_empty()
            || !pre.frame_array_formals.is_empty()
            || pre.struct_body.as_ref().is_some_and(|b| !b.result_leaves.is_empty())
        {
            never(self);
            return None;
        }
        if pre.is_collection_result {
            never(self);
            return None;
        }
        // A param-able result type is fine here: a free function has no
        // receiver, so its scope is fixed (handle 0) and the slow path's
        // width resolution is fully deterministic. Mirror it so the block
        // cache key matches.
        let result_width = if pre.param_able_result {
            // Handle 0 binds no class parameters: the design table alone.
            let w = super::elaborate::resolve_type_width(
                &pre.return_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            if w > 0 { w } else { pre.static_result_width }
        } else {
            pre.static_result_width
        };
        let key = (cid, mid, 0, pre.formal_widths.clone(), result_width);
        let Some(super::bytecode::CompiledMethodOutcome::Block(rc_entry)) =
            self.compiled_method_block_cache.get(&key).cloned()
        else {
            return None; // block not compiled yet (Pending)
        };
        // Static locals are synced through interpreter frames keyed on the
        // caller's class context — a free-function fast call cannot provide
        // the callee's own scope, so keep those functions on the slow path.
        let body_has_static_local = fd.items.iter().any(|st| {
            fn has_static(st: &crate::ast::stmt::Statement) -> bool {
                if let crate::ast::stmt::StatementKind::VarDecl {
                    lifetime: Some(crate::ast::types::Lifetime::Static),
                    declarators,
                    ..
                } = &st.kind
                    && !declarators.is_empty()
                {
                    return true;
                }
                Simulator::sub_stmts(st).into_iter().any(has_static)
            }
            has_static(st)
        });
        if body_has_static_local {
            never(self);
            return None;
        }
        let block = rc_entry.block.clone();
        let has_forbidden = block.instructions.iter().any(needs_method_frame);
        if has_forbidden {
            never(self);
            return None;
        }
        // §13.5: a `real` formal converts an integral actual to real as the
        // interpreter's binder does (`vm_try_direct_free_fn_call`).
        let real_formals: Vec<bool> =
            fd.ports.iter().map(|p| Self::dt_is_plain_real(&p.data_type)).collect();
        let real_formals_tmp: Box<[bool]> = if real_formals.iter().any(|&r| r) {
            real_formals.into()
        } else {
            Box::new([])
        };
        use crate::ast::types::DataType as DT;
        let mut coerce: Vec<(Box<str>, u32, Option<bool>)> = Vec::with_capacity(fd.ports.len());
        for port in fd.ports.iter() {
            let dt = &port.data_type;
            let c = if self.typeref_names_class(dt) || Self::is_string_data_type(dt) {
                (0, None)
            } else if matches!(dt, DT::TypeReference { .. }) {
                if let Some((pw, signed)) = self.scalar_formal_integral(dt) {
                    (pw, Some(signed))
                } else if self.type_is_signed_concrete(dt) {
                    (0, Some(true))
                } else {
                    (0, None)
                }
            } else if matches!(dt, DT::IntegerAtom { .. }) || Self::packed_dims_are_literal(dt) {
                let pw = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                (pw.max(1), Some(super::elaborate::is_type_signed(dt)))
            } else if super::elaborate::is_type_signed(dt) {
                (0, Some(true))
            } else {
                (0, None)
            };
            coerce.push((port.name.name.clone().into_boxed_str(), c.0, c.1));
        }
        let seed = if Self::is_string_data_type(&pre.return_type) {
            Value::from_string("")
        } else {
            let rw = super::elaborate::resolve_type_width(
                &pre.return_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            if self.dt_is_real(&pre.return_type) {
                Value::from_f64(0.0)
            } else if pre.is_class_result || pre.is_void_result || self
                .return_var_two_state(&pre.return_type, None, self.subroutine_decl_scope(&fd.name.name.name, fd.span, false).as_deref())
                .unwrap_or_else(|| super::elaborate::is_type_two_state(&pre.return_type))
            {
                Value::zero(rw)
            } else {
                Value::new(rw)
            }
        };
        let entry = std::rc::Rc::new(FastCallEntry {
            real_formals: real_formals_tmp.clone(),
            block,
            this_reg: rc_entry.this_reg,
            result_reg: rc_entry.result_reg,
            coerce,
            seed,
            result_width,
            result_signed: pre.result_signed,
            is_class_result: pre.is_class_result,
            is_void_result: pre.is_void_result,
            seed_result: pre.is_void_result || pre.is_class_result
                || matches!(&*pre.return_type, DataType::TypeReference { .. }),
            accessor: FastAccessor::None,
            writeback: Box::new([]),
            is_pure_leaf: false,
            is_light_vm: false,
        });
        self.compiled_fast_calls
            .insert((cid, mid, 0), FastCallState::Entry(entry.clone()));
        Some(entry)
    }
    /// Register-machine fast dispatch for a compiled free function invoked
    /// from compiled code (`Insn::CallFreeFunction`). Mirrors
    /// `vm_try_direct_call` minus the receiver (free functions carry no
    /// `this`); `pkg` is the callee's package scope, pushed so that nested
    /// interpreter re-entries resolve names exactly as the slow path would.
    pub(super) fn vm_try_direct_free_fn_call(
        &mut self,
        fd: &FunctionDeclaration,
        pkg: Option<&str>,
        arg_base: usize,
        n: usize,
    ) -> Option<Value> {
        if !fast_calls_enabled() {
            return None;
        }
        let fname = fd.name.name.name.as_str();
        let cname = self.free_fn_class_name(pkg);
        // Only a callee that already compiled through the interpreter route
        // (`try_run_compiled_free_function`, which owns the tier counter and
        // the skip cache) has an entry; everything else declines here
        // without touching any counter.
        let Some(entry) = self.vm_fast_free_fn_entry_for(&cname, fname, fd) else {
            return None;
        };
        if n != entry.coerce.len() {
            return None; // default-valued formals: interpreter fills them
        }
        let mut args: Vec<Value> = Vec::with_capacity(n);
        for (i, (_, w, sgn)) in entry.coerce.iter().enumerate() {
            let Some(src) = self.vm_regs.get(arg_base + i) else {
                return None;
            };
            // §13.5: `fit_scalar_formal_seed` for a `real` formal.
            if entry.real_formals.get(i).copied().unwrap_or(false) {
                args.push(if src.is_real {
                    src.clone()
                } else {
                    Value::from_f64(src.to_f64())
                });
                continue;
            }
            if src.is_real {
                return None;
            }
            let mut v = src.clone();
            if *w > 0 && v.width != *w {
                v = v.resize_for_assign(*w);
            }
            if let Some(s) = sgn {
                v.is_signed = *s;
            }
            args.push(v);
        }
        self.push_queue_frame();
        self.this_stack.push(None);
        self.class_context_stack.push(None);
        let mut locals = self.take_pooled_frame();
        for ((name, _, _), v) in entry.coerce.iter().zip(args.iter()) {
            locals.insert(name.to_string(), v.clone());
        }
        self.push_local_frame(locals);
        self.pkg_scope_stack.push(pkg.map(str::to_string));
        self.func_call_stack.push(fd.name.name.name.clone());
        let _prev_compiled = if SAMPLER_READY.load(std::sync::atomic::Ordering::Relaxed) {
            Some(CUR_METHOD_COMPILED.swap(true, std::sync::atomic::Ordering::Relaxed))
        } else {
            None
        };
        let caller_regs = self.vm_regs.push_frame(entry.block.num_regs as usize);
        let saved_foreach_arena = std::mem::take(&mut self.foreach_arena);
        let saved_return = self.return_flag;
        self.return_flag = false;
        self.vm_regs[entry.this_reg as usize] = Value::from_u64(0, 32);
        for (i, v) in args.into_iter().enumerate() {
            let reg = entry.this_reg as usize + 1 + i;
            if reg < entry.block.num_regs as usize {
                self.vm_regs[reg] = v;
            }
        }
        if entry.seed_result
            && (entry.result_reg as usize) < entry.block.num_regs as usize
        {
            self.vm_regs[entry.result_reg as usize] = entry.seed.clone();
        }
        self.in_function_depth += 1;
        self.exec_insns(&entry.block.instructions);
        self.in_function_depth -= 1;
        let result = self
            .vm_regs
            .get(entry.result_reg as usize)
            .cloned()
            .unwrap_or_else(|| Value::zero(32));
        self.vm_regs.pop_frame(caller_regs);
        self.foreach_arena = saved_foreach_arena;
        if let Some(prev) = _prev_compiled {
            CUR_METHOD_COMPILED.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
        self.return_flag = saved_return;
        self.func_call_stack.pop();
        self.pkg_scope_stack.pop();
        self.pop_local_frame();
        self.class_context_stack.pop();
        self.this_stack.pop();
        self.pop_and_restore_queue_frame();
        let mut result = result;
        if result.is_real && !entry.is_class_result && !entry.is_void_result {
            result = Self::compiled_ret_from_real(&result, entry.result_width);
        }
        if entry.result_width > 0 && result.width != entry.result_width {
            result = result.resize_for_assign(entry.result_width);
        }
        if !entry.is_class_result && !entry.is_void_result && !result.is_real {
            result.is_signed = entry.result_signed;
        }
        Some(result)
    }

    /// class-perf Change 3: build (or permanently decline) the direct-call
    /// entry for a NO-ARG STATIC class function, from the cached plan +
    /// compiled block. Mirrors `vm_fast_free_fn_entry_for` but (a) admits
    /// static methods — this is their home — and (b) admits bodies with
    /// `static` locals: the runner opens the exact §6.21 sync frame
    /// `try_run_compiled_method` opens, keyed on the callee's class context
    /// pushed by `exec_method_in_class_hierarchy`, so the persisted keys are
    /// identical. Memoized in `compiled_fast_static_calls`.
    pub(super) fn vm_fast_static_entry_for(
        &mut self,
        dclass: &str,
        method: &str,
        mdef: &std::sync::Arc<crate::ast::decl::ClassMethod>,
    ) -> Option<std::rc::Rc<FastCallEntry>> {
        let crate::ast::decl::ClassMethodKind::Function(f) = &mdef.kind else {
            return None;
        };
        // The runner here opens no formal binding and no default-arg fill:
        // a no-arg shape only.
        if !f.ports.is_empty() {
            return None;
        }
        let ids = &self.compiled_class_method_ids;
        let (cid, mid) = match (ids.get(dclass), ids.get(method)) {
            (Some(&c), Some(&m)) => (c, m),
            _ => return None, // never interned: never compiled
        };
        if let Some(state) = self.compiled_fast_static_calls.get(&(cid, mid, 0)) {
            return match state {
                FastCallState::Entry(rc) => Some(rc.clone()),
                FastCallState::Never => None,
                FastCallState::Pending => None, // re-probed below
            };
        }
        let never = |sim: &mut Self| {
            sim.compiled_fast_static_calls
                .insert((cid, mid, 0), FastCallState::Never);
        };
        if self.compiled_method_skip.contains(&(cid, mid, 0)) {
            never(self);
            return None;
        }
        let Some(pre) = self.compiled_method_plans.get(&(cid, mid, 0)).cloned() else {
            return None; // no plan yet: this call goes the interpreter route
        };
        if pre.param_able_result
            || pre.is_collection_result
            || !pre.frame_formals.is_empty()
            || !pre.frame_array_formals.is_empty()
            || pre.struct_body.as_ref().is_some_and(|b| !b.result_leaves.is_empty())
        {
            never(self);
            return None;
        }
        // Only a non-parameterized defining class: the interpreter path's
        // static-local keys branch on `current_spec` matching the pushed
        // class context, and a spec (or a `#(...)` header) changes them.
        // Keeping parameterized classes on the interpreter route is the
        // safe subset — `uvm_regex_cache` and other plain singletons are
        // what this path exists for. An ACTIVE spec belonging to a
        // DIFFERENT (caller) class is harmless: the §6.21 key branch fires
        // only when `spec_base == cn`, and the runner replicates the slow
        // path's derivation verbatim.
        if self.class_is_parameterized(dclass) {
            never(self);
            return None;
        }
        let key = (
            cid,
            mid,
            0,
            pre.formal_widths.clone(),
            pre.static_result_width,
        );
        let Some(super::bytecode::CompiledMethodOutcome::Block(rc_entry)) =
            self.compiled_method_block_cache.get(&key).cloned()
        else {
            return None; // block not compiled yet (Pending)
        };
        // Instruction guards (permanent): the block must be frame-free —
        // no interpreter re-entry that resolves NAMES against the binding
        // loop's frames (EvalExprFallback/StmtFallback would read formals
        // the fast path never records into `var_class_types`/
        // `class_of_var`-style metadata), no process-local loads, and no
        // `$cast` (its runtime type check reads the binding loop's
        // per-formal class/enum recordings). `InitLocalColl` stays legal
        // for the same reason as the other fast paths.
        let block = rc_entry.block.clone();
        let has_forbidden = block.instructions.iter().any(needs_method_frame);
        if has_forbidden {
            never(self);
            return None;
        }
        let real_formals_tmp: Box<[bool]> = Box::new([]);
        let entry = std::rc::Rc::new(FastCallEntry {
            real_formals: real_formals_tmp.clone(),
            block,
            this_reg: rc_entry.this_reg,
            result_reg: rc_entry.result_reg,
            coerce: Vec::new(), // no-arg only
            seed: if pre.is_class_result || pre.is_void_result {
                Value::zero(32)
            } else if self.return_var_two_state(&pre.return_type, Some(dclass), None) == Some(true) {
                Value::zero(pre.static_result_width.max(1))
            } else {
                Value::new(pre.static_result_width.max(1))
            },
            result_width: pre.static_result_width,
            result_signed: pre.result_signed,
            is_class_result: pre.is_class_result,
            is_void_result: pre.is_void_result,
            seed_result: pre.is_void_result || pre.is_class_result
                || matches!(&*pre.return_type, DataType::TypeReference { .. }),
            accessor: FastAccessor::None,
            writeback: Box::new([]),
            is_pure_leaf: false,
            is_light_vm: false,
        });
        self.compiled_fast_static_calls
            .insert((cid, mid, 0), FastCallState::Entry(entry.clone()));
        Some(entry)
    }

    /// class-perf Change 3: direct VM->VM dispatch for `CallStaticScoped` —
    /// run a compiled NO-ARG STATIC class function's block in place,
    /// skipping the per-call `exec_class_scope_static_call` resolution walk
    /// (type-param binding, spec extraction, typedef aliases), the class-
    /// chain walk and `exec_method_in_class_hierarchy`'s frame setup, and
    /// `try_run_compiled_method`'s interning/plan/key prologue — the whole
    /// of which re-paid every call for singleton getters in hot loops
    /// (`uvm_regex_cache::get_inst`, 1293 AST samples per 5M run).
    ///
    /// Static-local correctness: opens the SAME §6.21 sync frame the slow
    /// path opens (via `exec_method_in_class_hierarchy`), pushes the SAME
    /// class context (`Some(defining_class)`), and seeds/persists through
    /// `static_local_vars` with the identical key derivation — so the AST
    /// path, the compiled slow path and this path share one cell.
    /// `None` = not eligible; the caller then runs the historic interpreter
    /// path, byte-identical.
    pub(super) fn vm_try_direct_static_call(
        &mut self,
        dclass: &str,
        method: &str,
        _arg_base: usize,
        n: usize,
    ) -> Option<Value> {
        if !fast_calls_enabled() || n != 0 || method == "new" {
            return None;
        }
        // §8.10: a class-scope `::` call names a STATIC member. A non-static
        // method reached this way must be a fatal (reference simulators reject
        // it at compile time) — never a fast-path dispatch. Route through the
        // interpreter's check so the message is emitted once, identically.
        if self.class_has_method(dclass, method) && !self.is_static_method(dclass, method) {
            return None;
        }
        // Built-in interception set (exec_method_call's early arms): keep
        // the interpreter route.
        if matches!(
            method,
            "srandom"
                | "get_randstate"
                | "set_randstate"
                | "randomize"
                | "kill"
                | "await"
                | "suspend"
                | "resume"
                | "status"
        ) {
            return None;
        }
        // Resolve the defining method WITHOUT the resolution walk: the
        // class must name a concrete class that directly defines (or
        // inherits) the method; the hierarchy walk is the memoized part.
        let md = self.method_defining_class(dclass, method)?;
        let mdef = md.method.clone();
        let cname = md.class.to_string();
        let entry = self.vm_fast_static_entry_for(&cname, method, &mdef)?;
        // --- every guard passed; state changes from here on ---
        let saved_foreach_arena = std::mem::take(&mut self.foreach_arena);
        self.push_queue_frame();
        self.this_stack.push(None);
        self.class_context_stack.push(Some(cname.clone()));
        let locals = self.take_pooled_frame();
        self.push_local_frame(locals);
        // §6.21: open the static-local sync frame exactly as
        // `exec_method_in_class_hierarchy` does, then seed the body's
        // static locals from the persistent store with the identical key
        // derivation (`class_context_stack.last()` is the class just
        // pushed, `current_spec` is None for the admitted shape).
        let sync_name = self.sync_frame_name(method);
        self.static_local_syncs.push((sync_name, Vec::new()));
        // Install the callee's register frame BEFORE seeding: the static-
        // local seed writes callee registers.
        let caller_regs = self.vm_regs.push_frame(entry.block.num_regs as usize);
        self.vm_regs[entry.this_reg as usize] = Value::from_u64(0, 32);
        if entry.seed_result
            && (entry.result_reg as usize) < entry.block.num_regs as usize
        {
            self.vm_regs[entry.result_reg as usize] = entry.seed.clone();
        }
        if !entry.block.static_locals.is_empty() {
            let sub_name = self
                .static_local_syncs
                .last()
                .map(|(n, _)| n.clone())
                .unwrap_or_default();
            let mut seeds: Vec<(String, usize, Value)> = Vec::new();
            for (nm, reg, default) in &entry.block.static_locals {
                let key = match (
                    self.class_context_stack.last().and_then(|c| c.as_ref()),
                    self.current_spec.as_ref(),
                ) {
                    (Some(cn), Some((spec_base, sig))) if spec_base == cn => {
                        format!("{}#{}::{}::{}", cn, sig, sub_name, nm)
                    }
                    (Some(cn), _) => format!("{}::{}::{}", cn, sub_name, nm),
                    _ => format!("{}::{}", sub_name, nm),
                };
                let persisted = self.static_local_vars.get(&key).cloned();
                if let Some((_n, syncs)) = self.static_local_syncs.last_mut() {
                    syncs.push((nm.clone(), key));
                }
                seeds.push((
                    nm.clone(),
                    *reg as usize,
                    persisted.unwrap_or_else(|| default.clone()),
                ));
            }
            for (nm, reg, v) in seeds {
                if reg < self.vm_regs.len() {
                    self.vm_regs[reg] = v.clone();
                }
                if let Some(fr) = self.local_stack.last_mut() {
                    fr.make_mut().insert(nm, v);
                }
            }
        }
        let _prev_compiled = if SAMPLER_READY.load(std::sync::atomic::Ordering::Relaxed) {
            Some(CUR_METHOD_COMPILED.swap(true, std::sync::atomic::Ordering::Relaxed))
        } else {
            None
        };
        let saved_return = self.return_flag;
        self.return_flag = false;
        self.in_function_depth += 1;
        self.exec_insns(&entry.block.instructions);
        self.in_function_depth -= 1;
        let result = self
            .vm_regs
            .get(entry.result_reg as usize)
            .cloned()
            .unwrap_or_else(|| Value::zero(32));
        // §6.21: persist the final STATIC-local registers (same derivation
        // as the exit path of `try_run_compiled_method`).
        if !entry.block.static_locals.is_empty() {
            let keys: Vec<String> = self
                .static_local_syncs
                .last()
                .map(|(_, syncs)| {
                    entry
                        .block
                        .static_locals
                        .iter()
                        .map(|(nm, _, _)| {
                            syncs
                                .iter()
                                .find(|(n, _)| n == nm)
                                .map(|(_, k)| k.clone())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            for (i, (nm, reg, _)) in entry.block.static_locals.iter().enumerate() {
                let Some(v) = self.vm_regs.get(*reg as usize).cloned() else {
                    continue;
                };
                if let Some(k) = keys.get(i)
                    && !k.is_empty()
                {
                    self.static_local_vars.insert(k.clone(), v.clone());
                }
                if let Some(fr) = self.local_stack.last_mut() {
                    fr.make_mut().insert(nm.clone(), v);
                }
            }
        }
        self.vm_regs.pop_frame(caller_regs);
        self.foreach_arena = saved_foreach_arena;
        if let Some(prev) = _prev_compiled {
            CUR_METHOD_COMPILED.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
        self.return_flag = saved_return;
        self.static_local_syncs.pop();
        self.pop_local_frame();
        self.class_context_stack.pop();
        self.this_stack.pop();
        self.pop_and_restore_queue_frame();
        let mut result = result;
        if result.is_real && !entry.is_class_result && !entry.is_void_result {
            result = Self::compiled_ret_from_real(&result, entry.result_width);
        }
        if entry.result_width > 0 && result.width != entry.result_width {
            result = result.resize_for_assign(entry.result_width);
        }
        if !entry.is_class_result && !entry.is_void_result && !result.is_real {
            result.is_signed = entry.result_signed;
        }
        Some(result)
    }

    fn is_pure_literal_default_expr(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) | ExprKind::Null => true,
            ExprKind::Paren(inner) => Self::is_pure_literal_default_expr(inner),
            ExprKind::Unary {
                op: UnaryOp::Plus | UnaryOp::Minus,
                operand,
            } => Self::is_pure_literal_default_expr(operand),
            _ => false,
        }
    }

    #[inline]
    pub(super) fn intern_method_slot(&self, method: &str) -> Option<u16> {
        if let Some(&s) = self.method_slot_ids.borrow().get(method) {
            return Some(s);
        }
        let mut tbl = self.method_slot_ids.borrow_mut();
        if let Some(&s) = tbl.get(method) {
            return Some(s);
        }
        let n = tbl.len();
        if n >= u16::MAX as usize {
            return None;
        }
        let s = n as u16;
        tbl.insert(method.to_string(), s);
        Some(s)
    }

    fn resolve_static_const_defaults(
        &mut self,
        mref: &super::bytecode::MethodCallTarget,
        fallback_class: &str,
        expected_ports: usize,
    ) -> Option<std::rc::Rc<[Option<Value>]>> {
        if let Some(cached) = mref.static_const_defaults.borrow().as_ref() {
            return cached.clone();
        }
        let sc = mref.static_class.as_deref().unwrap_or(fallback_class);
        let mut found_ports = None;
        let mut probe = Some(sc.to_string());
        let mut hops = 0;
        while let Some(cn) = probe {
            hops += 1;
            if hops > 64 {
                break;
            }
            if let Some(m) = self.cached_class_method(&cn, &mref.method) {
                found_ports = match &m.kind {
                    crate::ast::decl::ClassMethodKind::Function(f)
                    | crate::ast::decl::ClassMethodKind::PureVirtual(f)
                    | crate::ast::decl::ClassMethodKind::Extern(f) => Some(f.ports.clone()),
                    crate::ast::decl::ClassMethodKind::Task(t) => Some(t.ports.clone()),
                };
                break;
            }
            probe = self
                .module
                .classes
                .get(&cn)
                .and_then(|cd| cd.extends.clone());
        }
        let computed: Option<std::rc::Rc<[Option<Value>]>> = found_ports
            .filter(|ports| ports.len() == expected_ports)
            .map(|ports| {
                std::rc::Rc::from(
                    ports
                        .iter()
                        .map(|p| {
                            p.default
                                .as_deref()
                                .filter(|e| Self::is_pure_literal_default_expr(e))
                                .map(|e| self.eval_expr(e))
                        })
                        .collect::<Vec<_>>(),
                )
            });
        *mref.static_const_defaults.borrow_mut() = Some(computed.clone());
        computed
    }

    /// `vm_try_direct_call` for a call bound at compile time to start at
    /// `start` (`CallScopedMethod`: a bare call of the class's own method,
    /// §8.20 non-virtual, or `super.m()`, §8.15) — the body is the one
    /// declared at or above `start`, not the object's virtual override.
    pub(super) fn vm_try_direct_call_from(
        &mut self,
        handle: usize,
        start: Option<&str>,
        method: &str,
        call_target: Option<&super::bytecode::MethodCallTarget>,
        arg_base: usize,
        n: usize,
    ) -> Option<Value> {
        if !fast_calls_enabled() || handle == 0 || method == "new" {
            return None;
        }
        // Built-in interception set (exec_method_call's early arms). Names
        // are rare in compiled callees; anything matched keeps the
        // interpreter route.
        if matches!(
            method,
            "srandom"
                | "get_randstate"
                | "set_randstate"
                | "randomize"
                | "kill"
                | "await"
                | "suspend"
                | "resume"
                | "status"
        ) {
            return None;
        }
        if self.mailboxes.contains_key(&handle)
            || self.semaphores.contains_key(&handle)
            || self.weak_references.contains_key(&handle)
        {
            return None;
        }
        // §8.25 ctor-time binding: while `new` of this handle runs, calls on
        // it bind in the constructing class's chain.
        if let Some((ch, _)) = self.ctor_class_stack.last()
            && *ch == handle
        {
            return None;
        }
        if Self::proc_handle_to_pid(handle as u64).is_some() {
            return None;
        }
        let (inst_layout_id, inst_class_rc) = match self.heap.get(handle) {
            Some(Some(inst)) => (
                inst.layout.as_deref().map(|l| l.class_id.0),
                inst.class_name.clone(),
            ),
            _ => return None,
        };
        let spec_id = self.instance_spec_id(handle);

        // Resolve `(md_class, entry)` via VTable when possible, else fall back to
        // string-keyed lookup for `CallScopedMethod` or shell instances.
        let vslot_idx: Option<(u32, u16)> = if start.is_none()
            && let (Some(mref), Some(class_id)) = (call_target, inst_layout_id)
        {
            let mut vs = mref.vslot_plus1.get();
            if vs == 0 {
                if let Some(s) = self.intern_method_slot(method) {
                    vs = s + 1;
                    mref.vslot_plus1.set(vs);
                }
            }
            (vs > 0).then(|| (class_id, vs - 1))
        } else {
            None
        };

        let mut cached_md: Option<(std::rc::Rc<String>, u32, u32)> = None;
        let mut cached_entry: Option<(std::rc::Rc<String>, std::rc::Rc<FastCallEntry>)> = None;

        if let Some((cid_key, slot)) = vslot_idx
            && let Some(vs) = self.class_vtables.get(&(cid_key, spec_id, slot))
        {
            if vs.is_static() || vs.fast_never() {
                return None;
            }
            if let (Some(entry), Some(dc)) = (&vs.fast_entry, &vs.def_class) {
                cached_entry = Some((dc.clone(), entry.clone()));
            } else if let Some(dc) = &vs.def_class {
                cached_md = Some((dc.clone(), vs.def_class_id, vs.def_method_id));
            }
        }

        let (md_class, entry): (std::rc::Rc<String>, std::rc::Rc<FastCallEntry>) =
            if let Some(pair) = cached_entry {
                pair
            } else {
                let (def_cls, mdef, cid, mid) = if let Some((dc, cid, mid)) = cached_md {
                    let Some(mdef) = self.cached_class_method(dc.as_str(), method) else {
                        return None;
                    };
                    (dc, mdef, cid, mid)
                } else {
                    let leaf = start.unwrap_or_else(|| inst_class_rc.as_str());
                    if self.is_static_method(leaf, method) {
                        if let Some((cid_key, slot)) = vslot_idx {
                            self.class_vtables.insert(
                                (cid_key, spec_id, slot),
                                super::class_state::VTableSlot {
                                    def_class_id: 0,
                                    def_method_id: 0,
                                    def_class: None,
                                    fast_entry: None,
                                    flags: super::class_state::VTABLE_FLAG_STATIC
                                        | super::class_state::VTABLE_FLAG_FAST_NEVER,
                                },
                            );
                        }
                        return None;
                    }
                    let Some(md) = self.method_defining_class(leaf, method) else {
                        return None;
                    };
                    let ids = &mut self.compiled_class_method_ids;
                    let cid = match ids.get(md.class.as_str()) {
                        Some(&id) => id,
                        None => {
                            let next = ids.len() as u32;
                            *ids.entry((*md.class).clone()).or_insert(next)
                        }
                    };
                    let mid = match ids.get(method) {
                        Some(&id) => id,
                        None => {
                            let next = ids.len() as u32;
                            *ids.entry(method.to_string()).or_insert(next)
                        }
                    };
                    if let Some((cid_key, slot)) = vslot_idx {
                        self.class_vtables.insert(
                            (cid_key, spec_id, slot),
                            super::class_state::VTableSlot {
                                def_class_id: cid,
                                def_method_id: mid,
                                def_class: Some(md.class.clone()),
                                fast_entry: None,
                                flags: 0,
                            },
                        );
                    }
                    (md.class, md.method, cid, mid)
                };

                // Fast-path accessor check: executes before the tier threshold.
                if let Some(entry) = self.vm_fast_entry_for(&def_cls, method, &mdef, spec_id) {
                    if matches!(
                        (&entry.accessor, n),
                        (FastAccessor::Getter(_), 0) | (FastAccessor::Setter(_), 1)
                    ) {
                        if let Some((cid_key, slot)) = vslot_idx
                            && let Some(vs) = self.class_vtables.get_mut(&(cid_key, spec_id, slot))
                        {
                            vs.fast_entry = Some(entry.clone());
                        }
                        match &entry.accessor {
                            FastAccessor::Getter(field) => {
                                let value = self
                                    .heap
                                    .get(handle)
                                    .and_then(|o| o.as_ref())
                                    .and_then(|inst| inst.read_prop(field.as_ref()))
                                    .cloned()
                                    .unwrap_or_else(|| Value::zero(1));
                                let mut result = value;
                                if result.is_real && !entry.is_class_result && !entry.is_void_result
                                {
                                    result =
                                        Self::compiled_ret_from_real(&result, entry.result_width);
                                }
                                if entry.result_width > 0 && result.width != entry.result_width {
                                    result = result.resize_for_assign(entry.result_width);
                                }
                                if !entry.is_class_result
                                    && !entry.is_void_result
                                    && !result.is_real
                                {
                                    result.is_signed = entry.result_signed;
                                }
                                return Some(result);
                            }
                            FastAccessor::Setter(field) => {
                                let Some(src) = self.vm_regs.get(arg_base) else {
                                    return None;
                                };
                                let fitted = {
                                    let mut v = src.clone();
                                    if let Some(w) = entry.coerce.first().map(|c| c.1)
                                        && w > 0
                                        && v.width != w
                                    {
                                        v = v.resize_for_assign(w);
                                    }
                                    self.fit_class_prop(handle, field.as_ref(), &v)
                                };
                                if let Some(o) =
                                    self.heap.get_mut(handle).and_then(|o| o.as_mut())
                                {
                                    o.write_prop(field.as_ref(), fitted);
                                }
                                // §9.4.3: as `StoreClassMember` (#2444).
                                if !self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty() {
                                    self.check_condition_waiters_for_member_write(field.as_ref());
                                }
                                return Some(Value::zero(32));
                            }
                            FastAccessor::None => {}
                        }
                    }
                }

                let tier = method_tier_threshold();
                if tier > 0 {
                    let loop_hot = method_boost_enabled()
                        && self
                            .compiled_method_loop_heat
                            .get(&(cid, mid, spec_id))
                            .copied()
                            .unwrap_or(0)
                            >= tier as u64;
                    if !loop_hot {
                        let calls = self
                            .compiled_method_call_counts
                            .entry((cid, mid, spec_id))
                            .or_insert(0);
                        if *calls < tier {
                            *calls += 1;
                            return None;
                        }
                    }
                }
                let entry_opt = self.vm_fast_entry_for(&def_cls, method, &mdef, spec_id);
                if let Some((cid_key, slot)) = vslot_idx
                    && let Some(vs) = self.class_vtables.get_mut(&(cid_key, spec_id, slot))
                {
                    if let Some(ref e) = entry_opt {
                        vs.fast_entry = Some(e.clone());
                    } else if matches!(
                        self.compiled_fast_calls.get(&(cid, mid, spec_id)),
                        Some(FastCallState::Never)
                    ) {
                        vs.set_fast_never();
                    }
                }
                let Some(entry) = entry_opt else {
                    return None;
                };
                (def_cls, entry)
            };

        // Cached-hit accessor fast path.
        match &entry.accessor {
            FastAccessor::Getter(field) if n == 0 => {
                let value = self
                    .heap
                    .get(handle)
                    .and_then(|o| o.as_ref())
                    .and_then(|inst| inst.read_prop(field.as_ref()))
                    .cloned()
                    .unwrap_or_else(|| Value::zero(1));
                let mut result = value;
                if result.is_real && !entry.is_class_result && !entry.is_void_result {
                    result = Self::compiled_ret_from_real(&result, entry.result_width);
                }
                if entry.result_width > 0 && result.width != entry.result_width {
                    result = result.resize_for_assign(entry.result_width);
                }
                if !entry.is_class_result && !entry.is_void_result && !result.is_real {
                    result.is_signed = entry.result_signed;
                }
                return Some(result);
            }
            FastAccessor::Setter(field) if n == 1 => {
                let Some(src) = self.vm_regs.get(arg_base) else {
                    return None;
                };
                let fitted = {
                    let mut v = src.clone();
                    if let Some(w) = entry.coerce.first().map(|c| c.1)
                        && w > 0
                        && v.width != w
                    {
                        v = v.resize_for_assign(w);
                    }
                    self.fit_class_prop(handle, field.as_ref(), &v)
                };
                if let Some(o) = self.heap.get_mut(handle).and_then(|o| o.as_mut()) {
                    o.write_prop(field.as_ref(), fitted);
                }
                return Some(Value::zero(32));
            }
            _ => {}
        }

        // Omitted default-formal binding using static handle type's constant defaults (§8.20).
        let expected_n = entry.coerce.len();
        if n > expected_n {
            return None;
        }
        let static_defaults = if n < expected_n {
            if entry.writeback.iter().any(|&i| i >= n) {
                return None;
            }
            let mref = call_target?;
            let defs = self.resolve_static_const_defaults(mref, &md_class, expected_n)?;
            for i in n..expected_n {
                match defs.get(i).and_then(|o| o.as_ref()) {
                    Some(v) if !v.is_real => {}
                    _ => return None,
                }
            }
            Some(defs)
        } else {
            None
        };

        // Validate all caller-supplied arguments before mutating state.
        for i in 0..n {
            let Some(src) = self.vm_regs.get(arg_base + i) else {
                return None;
            };
            if src.is_real {
                return None;
            }
        }
        // §13.5.2: capture copy-back fit metadata only when writeback exists.
        let actual_fits: Vec<Option<(u32, bool)>> = if entry.writeback.is_empty() {
            Vec::new()
        } else {
            entry
                .writeback
                .iter()
                .map(|&i| {
                    let src = self.vm_regs.get(arg_base + i)?;
                    (entry.coerce.get(i)?.1 > 0).then_some((src.width, src.is_signed))
                })
                .collect()
        };
        // --- every guard passed; state changes from here on ---
        self.vm_direct_calls += 1;
        let skip_aux = entry.is_pure_leaf
            || (entry.is_light_vm && spec_id == 0 && self.current_spec.is_none());
        let saved_light_class = self.vm_light_class.take();
        self.this_stack.push(Some(handle));
        let (saved_spec, saved_m_scope, saved_foreach_arena) = if skip_aux {
            if !entry.is_pure_leaf {
                self.vm_light_class = Some(md_class.clone());
            }
            (None, Vec::new(), Vec::new())
        } else {
            self.push_queue_frame();
            self.class_context_stack.push(Some((*md_class).clone()));
            let spec = self.seed_callee_spec_from_instance(handle, &md_class);
            let locals = self.take_pooled_frame();
            self.push_local_frame(locals);
            self.method_local_base.push(self.local_stack.len() - 1);
            self.local_iface_aliases.push(None);
            (
                spec,
                std::mem::take(&mut self.m_scope_stack),
                std::mem::take(&mut self.foreach_arena),
            )
        };
        let saved_break = self.break_flag;
        let saved_continue = self.continue_flag;
        let saved_return = self.return_flag;
        let _prev_meth = if SAMPLER_READY.load(std::sync::atomic::Ordering::Relaxed) {
            sampler_register_name(fnv_name(method), method);
            Some(CUR_METHOD_HASH.swap(fnv_name(method), std::sync::atomic::Ordering::Relaxed))
        } else {
            None
        };
        let _prev_compiled = if SAMPLER_READY.load(std::sync::atomic::Ordering::Relaxed) {
            Some(CUR_METHOD_COMPILED.swap(true, std::sync::atomic::Ordering::Relaxed))
        } else {
            None
        };
        let num_regs = entry.block.num_regs as usize;
        let caller_regs = self.vm_regs.push_frame(num_regs);
        self.vm_regs[entry.this_reg as usize] = Value::from_u64(handle as u64, 32);
        for (i, (_, w, sgn)) in entry.coerce.iter().enumerate() {
            let mut v = if i < n {
                self.vm_regs.parent_get(caller_regs, arg_base + i).unwrap().clone()
            } else {
                static_defaults
                    .as_ref()
                    .and_then(|d| d.get(i))
                    .and_then(|o| o.as_ref())
                    .unwrap()
                    .clone()
            };
            if *w > 0 && v.width != *w {
                v = v.resize_for_assign(*w);
            }
            if let Some(s) = sgn {
                v.is_signed = *s;
            }
            let reg = entry.this_reg as usize + 1 + i;
            if reg < num_regs {
                self.vm_regs[reg] = v;
            }
        }
        if entry.seed_result && (entry.result_reg as usize) < num_regs {
            self.vm_regs[entry.result_reg as usize] = entry.seed.clone();
        }
        self.in_function_depth += 1;
        self.exec_insns(&entry.block.instructions);
        self.in_function_depth -= 1;
        let result = self
            .vm_regs
            .get(entry.result_reg as usize)
            .cloned()
            .unwrap_or_else(|| Value::zero(32));
        if !entry.writeback.is_empty() {
            for (&i, fit) in entry.writeback.iter().zip(&actual_fits) {
                if let Some(mut v) = self.vm_regs.get(entry.this_reg as usize + 1 + i).cloned() {
                    if let Some((w, signed)) = *fit
                        && !v.is_real
                    {
                        if v.width != w {
                            v = v.resize_for_assign(w);
                        }
                        v.is_signed = signed;
                    }
                    self.vm_regs.parent_set(caller_regs, arg_base + i, v);
                }
            }
        }
        self.vm_regs.pop_frame(caller_regs);
        if let Some(prev) = _prev_meth {
            CUR_METHOD_HASH.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(prev) = _prev_compiled {
            CUR_METHOD_COMPILED.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
        self.break_flag = saved_break;
        self.continue_flag = saved_continue;
        self.return_flag = saved_return;
        if !skip_aux {
            self.foreach_arena = saved_foreach_arena;
            self.m_scope_stack = saved_m_scope;
            self.method_local_base.pop();
            self.pop_local_frame();
            self.local_iface_aliases.pop();
            self.class_context_stack.pop();
            self.restore_spec_pooled(saved_spec);
            self.pop_and_restore_queue_frame();
        }
        self.vm_light_class = saved_light_class;
        self.this_stack.pop();
        // Result clamping mirrors `try_run_compiled_method`'s tail.
        let mut result = result;
        if result.is_real && !entry.is_class_result && !entry.is_void_result {
            result = Self::compiled_ret_from_real(&result, entry.result_width);
        }
        if entry.result_width > 0 && result.width != entry.result_width {
            result = result.resize_for_assign(entry.result_width);
        }
        if !entry.is_class_result && !entry.is_void_result && !result.is_real {
            result.is_signed = entry.result_signed;
        }
        Some(result)
    }

    /// True when the positional arguments `0..n` of `class_name::method_name`
    /// can be bound directly from `Value` registers without building synthetic
    /// AST expressions (`Input`, no unpacked dims, no vif, plain scalar/class).
    pub(super) fn can_stage_vm_value_args(
        &mut self,
        handle: usize,
        start_class: &str,
        method_name: &str,
        n: usize,
    ) -> bool {
        if n == 0
            || handle == 0
            || method_name == "new"
            || matches!(
                method_name,
                "srandom"
                    | "get_randstate"
                    | "set_randstate"
                    | "randomize"
                    | "kill"
                    | "await"
                    | "suspend"
                    | "resume"
                    | "status"
            )
            || self.mailboxes.contains_key(&handle)
            || self.semaphores.contains_key(&handle)
            || self.weak_references.contains_key(&handle)
            || Self::proc_handle_to_pid(handle as u64).is_some()
        {
            return false;
        }
        let Some(md) = self.method_defining_class(start_class, method_name) else {
            return false;
        };
        let ports = match &md.method.kind {
            crate::ast::decl::ClassMethodKind::Function(f) => &f.ports,
            crate::ast::decl::ClassMethodKind::Task(t) => &t.ports,
            _ => return false,
        };
        if n > ports.len() {
            return false;
        }
        let plan = self.method_call_plan(&md.class, &md.method);
        if plan.type_gen != self.type_tables_gen || plan.ports.len() < n {
            return false;
        }
        for i in 0..n {
            let port = &ports[i];
            let pp = &plan.ports[i];
            if port.direction != PortDirection::Input
                || !port.dimensions.is_empty()
                || !pp.never_vif
                || (!pp.plain_scalar && pp.class_ref.is_none())
            {
                return false;
            }
        }
        true
    }

    #[inline]
    pub(super) fn stage_vm_value_args(&mut self, base: usize, n: usize) {
        let mut buf = self.vm_val_args_pool.pop().unwrap_or_default();
        buf.clear();
        for i in 0..n {
            buf.push(
                self.vm_regs
                    .get(base + i)
                    .cloned()
                    .unwrap_or_else(|| Value::zero(32)),
            );
        }
        self.pending_vm_value_args = Some(buf);
    }

    #[inline]
    pub(super) fn clear_vm_value_args(&mut self) {
        if let Some(mut buf) = self.pending_vm_value_args.take() {
            buf.clear();
            if self.vm_val_args_pool.len() < 32 {
                self.vm_val_args_pool.push(buf);
            }
        }
    }

    /// class-perf: wrap a runtime `Value` as a constant `Expression` for the
    /// interpreter's method dispatcher to bind as an actual. A non-real value
    /// becomes a sized hex integer whose cached bits round-trip exactly (the
    /// inline fast path reproduces `val`/`xz`/`width`; the text fallback keeps
    /// X/Z and width identical for >64-bit values). A real becomes a `Real`
    /// literal. This is only called from `CallMethod`'s handler, so the
    /// arg VALUES are already computed — the wrapper just lets the existing
    /// callee-binding code (defaults, ref/output write-backs, vif handling)
    /// run unchanged.
    pub(super) fn value_method_arg_expr(&self, v: &Value) -> Expression {
        use crate::ast::expr::NumberBase;
        use crate::ast::expr::NumberLiteral;
        if v.is_real {
            return Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Real(v.to_f64()))),
                crate::ast::Span::dummy(),
            );
        }
        // Step 8: an EMPTY string (width 0) has no hex form — the sized
        // integer below would coerce it to `1'd0` (width 1), and the callee's
        // binding would see a 1-bit value instead of an empty string. Emit a
        // string literal so eval_expr re-creates the exact width-0 bytes.
        if v.width == 0 {
            return Expression::new(
                ExprKind::StringLiteral(String::new()),
                crate::ast::Span::dummy(),
            );
        }
        let inline = v
            .inline_bits()
            .filter(|_| v.width <= 64)
            .map(|(vb, xz)| (vb, xz, v.width));
        Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: Some(v.width.max(1)),
                signed: v.is_signed,
                base: NumberBase::Hex,
                value: v.to_hex(),
                cached_val: crate::ast::cache::LiteralCache::new(inline),
            })),
            crate::ast::Span::dummy(),
        )
    }

    /// §8.25, §13.5.1. Only this specialization binds `param` to a
    /// member-wise value. Keep these positions out of the shared table.
    fn record_struct_formals(
        class: &super::elaborate::ElaboratedClass,
        param: &str,
        positions: &mut HashMap<(String, String), HashSet<usize>>,
    ) {
        use crate::ast::decl::ClassMethodKind as Kind;
        for method in class.methods.values() {
            let (name, ports) = match &method.kind {
                Kind::Function(f) | Kind::Extern(f) | Kind::PureVirtual(f) => {
                    (&f.name.name.name, &f.ports)
                }
                Kind::Task(t) => (&t.name.name.name, &t.ports),
            };
            for (i, port) in ports.iter().enumerate() {
                if matches!(&port.data_type, DataType::TypeReference { name: n, .. }
                    if !n.has_scope() && n.name.name == param)
                {
                    positions
                        .entry((class.name.clone(), name.clone()))
                        .or_default()
                        .insert(i);
                }
            }
        }
    }

    /// §7.2, §13.5.1: the scalar call ABI cannot carry an array or the
    /// separate leaves of an unpacked struct. Keep the actual expression
    /// for member-wise binding, including a nested function result.
    fn formal_is_unpacked_collection(
        &self,
        class_name: &str,
        port: &crate::ast::decl::FunctionPort,
    ) -> bool {
        if !port.dimensions.is_empty() {
            return true;
        }
        let mut dt = &port.data_type;
        if let DataType::TypeReference { name, .. } = dt
            && !class_name.is_empty()
            && !name.has_scope()
            && let Some(local) = self.class_local_typedef(class_name, &name.name.name)
        {
            dt = local;
        }
        if matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if Self::spreads_member_wise(su)) {
            return true;
        }
        let DataType::TypeReference { name, .. } = &port.data_type else {
            return false;
        };
        Self::typedef_dims_via_tables(&self.module, class_name, &name.qualified())
            .or_else(|| Self::typedef_dims_via_tables(&self.module, class_name, &name.name.name))
            .is_some_and(|dims| !dims.is_empty())
    }

    /// class-perf row 2: argument positions of `class_name::method` whose
    /// formals are NON-INPUT plain scalars (output / inout / ref; integral,
    /// string, enum or class-handle typed, no dimensions). The VM binds
    /// these actuals as frame temps so an interpreted callee can write
    /// back to the caller's argument registers. Each position carries
    /// whether its formal holds a `string` (directly,
    /// through a typedef, or through a type parameter of `handle`'s
    /// specialization; `handle` 0 resolves the active specialization).
    pub(super) fn vm_writeback_scalar_positions(
        &self,
        class_name: &str,
        method: &str,
        handle: usize,
    ) -> Vec<(usize, bool)> {
        // §6.18, §8.23, §8.25.1: a class-scope receiver may be a typedef of
        // the class, a class type parameter or a `C#(..)` text; it names the
        // class the call itself dispatches to (`exec_class_scope_static_call`).
        // Only a name that is no class pays for the resolution.
        let Some(md) = self.method_defining_class(class_name, method).or_else(|| {
            let (base, _) = self.resolve_class_scope_prefix(class_name)?;
            self.method_defining_class(&base, method)
        }) else {
            return Vec::new();
        };
        // §13.5: task and function formals bind the same way; a task callee
        // reached from compiled code (now that wait-free tasks compile) must
        // write its outputs back exactly like a function's.
        use crate::ast::decl::ClassMethodKind as K;
        let ports = match &md.method.kind {
            K::Function(f) | K::Extern(f) | K::PureVirtual(f) => &f.ports,
            K::Task(t) => &t.ports,
        };
        let mut pos = Vec::new();
        for (i, port) in ports.iter().enumerate() {
            if port.direction == PortDirection::Input || !port.dimensions.is_empty() {
                continue;
            }
            let type_param = match &port.data_type {
                DataType::TypeReference {
                    name, dimensions, ..
                } if dimensions.is_empty()
                    && (self
                        .module
                        .classes
                        .get(md.class.as_str())
                        .is_some_and(|cd| cd.type_param_names.contains(&name.name.name))
                        || self.class_member_names().params.contains(&name.name.name)) =>
                {
                    Some(name.name.name.as_str())
                }
                _ => None,
            };
            // §6.16, §13.5: a `string` formal written back to its actual
            // keeps its whole text; the temp must not take the width of the
            // value the actual held before the call.
            let is_string = match type_param {
                Some(tp) => {
                    let bound = if handle != 0 {
                        self.obj_type_param(handle, md.class.as_str(), tp)
                    } else {
                        self.resolve_type_param_binding(tp)
                    };
                    bound.is_some_and(|b| {
                        let b = b.trim();
                        b == "string"
                            || self
                                .module
                                .typedef_types
                                .get(b)
                                .is_some_and(|dt| self.frame_formal_is_string(dt))
                    })
                }
                None => self.frame_formal_is_string(&port.data_type),
            };
            let ok = is_string
                || type_param.is_some()
                || self.typeref_names_class(&port.data_type)
                || self.enum_type_info(&port.data_type).is_some()
                || self.port_integral(port).is_some();
            if ok {
                pos.push((i, is_string));
            }
        }
        pos
    }

    /// class-perf row 2: build the actual-expressions for a VM method call.
    /// Default is the historic value-wrapper constant. For argument
    /// positions whose formal is a non-INPUT plain scalar, the actual is
    /// instead a frame TEMP `\0vmargN` (a name no SystemVerilog identifier
    /// can collide with) inserted into the CURRENT — the compiled caller's
    /// — locals frame holding the register's value: the interpreter's
    /// binding loop evaluates the Ident (exact Value, like any local), and
    /// its epilogue `assign_value` writes the temp (frame-local store,
    /// resized to the temp's seeded width — the caller local's width).
    /// Non-scalar shapes (queues/arrays/structs, identity-bound semantics)
    /// keep the constant wrapper, byte-identical to the old behavior.
    pub(super) fn vm_args_with_writeback(
        &mut self,
        class_name: &str,
        method: &str,
        handle: usize,
        base: usize,
        n: usize,
    ) -> (Vec<Expression>, VmArgTemps) {
        let mut temps = VmArgTemps::default();
        if n == 0 {
            return (Vec::new(), temps);
        }
        let pos = self.vm_writeback_scalar_positions(class_name, method, handle);
        if pos.is_empty() || self.local_stack.is_empty() {
            let mut args = Vec::with_capacity(n);
            for i in 0..n {
                let v = self
                    .vm_regs
                    .get(base + i)
                    .cloned()
                    .unwrap_or_else(|| Value::zero(32));
                args.push(self.value_method_arg_expr(&v));
            }
            return (args, temps);
        }
        let mut args = Vec::with_capacity(n);
        for i in 0..n {
            let v = self
                .vm_regs
                .get(base + i)
                .cloned()
                .unwrap_or_else(|| Value::zero(32));
            if let Some(&(_, is_string)) = pos.iter().find(|(p, _)| *p == i) {
                // §6.16, §13.5.2: a `string` temp is spelled apart so the
                // write-back into it keeps the formal's whole text
                // (`p_local_is_string`).
                let name = if is_string {
                    format!("\u{0}vmstr{i}")
                } else {
                    format!("\u{0}vmarg{i}")
                };
                let expr = Self::frame_name_expr(&name);
                if let Some(fr) = self.local_stack.last_mut() {
                    fr.make_mut().insert(name, v);
                    if i < 64 {
                        temps.temps |= 1 << i;
                        temps.strings |= u64::from(is_string) << i;
                    } else {
                        temps.wide = true;
                    }
                    args.push(expr);
                    continue;
                }
            }
            args.push(self.value_method_arg_expr(&v));
        }
        (args, temps)
    }

    /// §7.2, §13.5.2: the values of the struct leaves `leaves` (frame key,
    /// kind) in the current activation frame, for the leaf registers of a
    /// compiled body. None — the call runs on the interpreter — unless every
    /// entry exists and already is the value a register of its kind holds:
    /// a real for a real leaf, text for a string, for an integral leaf its
    /// declared width and signedness, with no x or z in a 2-state one, and
    /// for a class handle the 32-bit known value a handle is (§6.15: null is
    /// 0). The registers then start bit-identical to what the interpreter
    /// would read.
    /// `frame_leaf_seeds`, taking the leaves at `writeback` (those of an
    /// output, inout or ref struct formal, §13.5.2) as the frame holds them:
    /// an output member starts unwritten, as the binder seeded it.
    fn frame_leaf_seeds_wb(
        &self,
        leaves: &[(String, super::bytecode::LocalKind)],
        writeback: &[usize],
    ) -> Option<Vec<Value>> {
        if writeback.is_empty() {
            return self.frame_leaf_seeds(leaves);
        }
        let frame = self.local_stack.last()?;
        let mut out = Vec::with_capacity(leaves.len());
        for (i, leaf) in leaves.iter().enumerate() {
            if writeback.contains(&i) {
                out.push(frame.get(leaf.0.as_str())?.clone());
            } else {
                out.push(self.frame_leaf_seeds(std::slice::from_ref(leaf))?.pop()?);
            }
        }
        Some(out)
    }

    fn frame_leaf_seeds(
        &self,
        leaves: &[(String, super::bytecode::LocalKind)],
    ) -> Option<Vec<Value>> {
        use super::bytecode::LocalKind;
        let frame = self.local_stack.last()?;
        leaves
            .iter()
            .map(|(key, kind)| {
                let v = frame.get(key.as_str())?;
                let fits = match *kind {
                    LocalKind::Real => v.is_real,
                    LocalKind::Str => !v.is_real,
                    LocalKind::Int {
                        width,
                        signed,
                        two_state,
                    } => {
                        !v.is_real
                            && v.width == width
                            && v.is_signed == signed
                            && !(two_state && v.has_xz())
                    }
                    LocalKind::Handle => !v.is_real && v.width == 32 && !v.has_xz(),
                };
                fits.then(|| v.clone())
            })
            .collect()
    }

    /// An actual naming the variable `name` of the caller's frame, which the
    /// callee's binder resolves by name like any interpreted actual.
    pub(super) fn frame_name_expr(name: &str) -> Expression {
        let span = crate::ast::Span::dummy();
        Expression::new(
            ExprKind::Ident(Box::new(HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![HierPathSegment {
                    name: crate::ast::Identifier {
                        name: name.to_string(),
                        span,
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        )
    }

    /// §13.5.1, §13.5.2: rebind each frame actual of a VM call (`frame_args`)
    /// to its formal's name in the compiled caller's frame, where the
    /// binder stored it member-wise. The callee's binder then copies an
    /// input member by member, and writes an `output`/`inout`/`ref` one back
    /// there, exactly as for the interpreted call. A write-back temp
    /// `vm_args_with_writeback` made for the position is dropped: the frame
    /// variable itself is the actual.
    #[cold]
    #[inline(never)]
    pub(super) fn vm_bind_frame_args(
        &mut self,
        args: &mut [Expression],
        temps: &mut VmArgTemps,
        frame_args: &[(u32, Box<str>)],
    ) {
        for (i, name) in frame_args {
            let i = *i as usize;
            let Some(slot) = args.get_mut(i) else {
                continue;
            };
            *slot = Self::frame_name_expr(name);
            // The compiler admits frame actuals at positions 0..64 only.
            if i < 64 && temps.temps & (1 << i) != 0 {
                let temp = if temps.strings & (1 << i) != 0 {
                    format!("{VM_STRING_TEMP}{i}")
                } else {
                    format!("\u{0}vmarg{i}")
                };
                temps.temps &= !(1 << i);
                temps.strings &= !(1 << i);
                if let Some(fr) = self.local_stack.last_mut() {
                    fr.make_mut().remove(&temp);
                }
            }
        }
    }

    /// class-perf row 2: after a VM call whose actuals included frame temps,
    /// copy each temp's final value back into its arg register (any change
    /// can only come from the interpreter's non-input write-back — input
    /// formals are callee-frame locals and cannot touch the caller's temp)
    /// and remove the temps from the frame.
    pub(super) fn vm_drain_arg_temps(&mut self, base: usize, n: usize, temps: VmArgTemps) {
        if self.local_stack.is_empty() {
            return;
        }
        for i in 0..n {
            let string = if i < 64 {
                if temps.temps & (1 << i) == 0 {
                    continue;
                }
                temps.strings & (1 << i) != 0
            } else {
                false
            };
            let name = if string {
                format!("\u{0}vmstr{i}")
            } else {
                format!("\u{0}vmarg{i}")
            };
            let picked = self.local_stack.last_mut().and_then(|fr| {
                let fr = fr.make_mut();
                fr.remove(&name)
                    .or_else(|| (i >= 64).then(|| fr.remove(&format!("\u{0}vmstr{i}")))?)
            });
            if let Some(v) = picked {
                if let Some(slot) = self.vm_regs.get_mut(base + i) {
                    *slot = v;
                }
            }
        }
    }

    /// Return property type names, including ENUM type names as well as class
    /// handles). Used to give `field.name()` the correct enum type — e.g. an
    /// instruction's `rd` (riscv_reg_t) must reflect against the register enum,
    /// not the largest enum in the design (riscv_instr_name_t).
    /// Resolve a receiver name to its container (mailbox/semaphore) handle.
    /// Checks the signal/local table first, then — for a bare class-member
    /// name accessed inside a method — the current `this` instance's property
    /// map. Returns the raw handle value (caller checks mailboxes/semaphores).
    pub(super) fn resolve_container_handle(&self, obj_name: &str) -> Option<usize> {
        // §6.21/§23.9: an automatic local (including a null handle) hides
        // a same-named module variable. Use the class/local lookup before
        // resolving a bare receiver through the design's signal table.
        if !obj_name.contains('.')
            && let Some(handle) = self.eval_ident_handle(obj_name)
        {
            return Some(handle);
        }
        if let Some((base, rest)) = obj_name.rsplit_once('[')
            && rest.ends_with(']')
            && self.is_associative_array(base)
            && let Some(v) = self.assoc_get_by_canon(base, &rest[..rest.len() - 1])
        {
            return Some(v.to_u64().unwrap_or(0) as usize);
        }
        if let Some(v) = self.get_signal_value_by_name(obj_name) {
            return Some(v.to_u64().unwrap_or(0) as usize);
        }
        let prop = obj_name.strip_prefix("this.").unwrap_or(obj_name);
        if !prop.contains('.') {
            if let Some(Some(th)) = self.this_stack.last().copied() {
                if let Some(Some(inst)) = self.heap.get(th) {
                    if let Some(v) = inst.read_prop(prop) {
                        return Some(v.to_u64().unwrap_or(0) as usize);
                    }
                }
            }
        }
        None
    }

    /// Strip parameterization/whitespace from a declared type string and
    /// return "mailbox"/"semaphore"/"weak_reference" if that is the base type,
    /// else None. `"mailbox #(REQ)"`, `"std::weak_reference#(T)"` -> Some(...).
    pub(super) fn container_base(t: &str) -> Option<&'static str> {
        let t = t.strip_prefix("std::").unwrap_or(t);
        let base = t.split(['#', ' ', '(']).next().unwrap_or("").trim();
        match base {
            "mailbox" => Some("mailbox"),
            "semaphore" => Some("semaphore"),
            "weak_reference" => Some("weak_reference"),
            _ => None,
        }
    }

    /// `container_base` of a type name, following a typedef chain (§6.18):
    /// `typedef mailbox #(int) mbox_t;` makes `mbox_t` a mailbox.
    pub(super) fn builtin_container_kind(&self, t: &str) -> Option<&'static str> {
        let mut cur = t.to_string();
        for _ in 0..8 {
            if let Some(k) = Self::container_base(&cur) {
                return Some(k);
            }
            let base = cur.split(['#', ' ', '(']).next().unwrap_or("").trim();
            match self.module.typedef_types.get(base) {
                Some(DataType::TypeReference { name, .. }) => cur = name.name.name.clone(),
                _ => return None,
            }
        }
        None
    }

    /// §15.3/§15.4: if `lvalue`'s declared type is a (possibly parameterized)
    /// mailbox/semaphore, return "mailbox"/"semaphore". Consults the local
    /// container-decl map and the class-property type via the current class
    /// context FIRST (both reliable), falling back to get_expr_type_name
    /// (which only serves module-scope container signals correctly).
    /// Container kind ("mailbox"/"semaphore") of property `member` on the
    /// runtime class of the object `handle` refers to, walking the inheritance
    /// chain. An ARRAY property carries no `type_name` on its signal, so the
    /// declared type is consulted as well.
    pub(super) fn handle_prop_container_kind(
        &self,
        handle: usize,
        member: &str,
    ) -> Option<&'static str> {
        if handle == 0 {
            return None;
        }
        let mut cur = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string());
        while let Some(c) = cur {
            let Some(cd) = self.module.classes.get(&c) else {
                break;
            };
            if let Some(k) = cd
                .properties
                .get(member)
                .and_then(|s| s.type_name.as_deref())
                .and_then(|t| self.builtin_container_kind(t))
            {
                return Some(k);
            }
            if let Some(crate::ast::types::DataType::TypeReference { name, .. }) =
                cd.property_types.get(member)
                && let Some(k) = self.builtin_container_kind(&name.name.name)
            {
                return Some(k);
            }
            cur = cd.extends.clone();
        }
        None
    }

    pub(super) fn lvalue_container_kind(&self, lvalue: &Expression) -> Option<&'static str> {
        // §15.3/§15.4: `mb[i] = new()` — an ELEMENT of a mailbox/semaphore
        // ARRAY has the ARRAY's container type. Neither the local map nor
        // `get_expr_type_name` resolves an INDEXED lvalue, so the construction
        // was not recognised as a container and no mailbox was ever registered
        // for the handle it went on to store. Reads then found a live-looking
        // (non-null) handle with nothing behind it, so every `put` silently
        // vanished and `num()`/`try_get` saw an empty box — while the same
        // mailbox declared as a scalar in the same scope worked, which is what
        // made this look like a scope bug rather than an indexing one.
        // Recursion terminates: an Index yields its base, and stripping the
        // selects yields an Ident that matches neither arm.
        match &lvalue.kind {
            ExprKind::Index { expr, .. } => {
                // The ARRAY's own declared type is the element's type. Neither
                // the array nor its elements carry a `type_name` on their
                // signals (only scalars do), so consult the declaration table
                // — keyed bare and scope-qualified.
                if let ExprKind::Ident(h) = &expr.kind {
                    let full = self.resolve_hier_name(h);
                    let leaf = h
                        .path
                        .last()
                        .map(|s| s.name.name.clone())
                        .unwrap_or_default();
                    for key in [full.as_ref(), leaf.as_str()] {
                        if let Some(crate::ast::types::DataType::TypeReference { name, .. }) =
                            self.module.var_decl_types.get(key)
                            && let Some(k) = self.builtin_container_kind(&name.name.name)
                        {
                            return Some(k);
                        }
                    }
                }
                if let Some(k) = self.lvalue_container_kind(expr) {
                    return Some(k);
                }
            }
            ExprKind::Ident(h) if h.path.len() == 1 && !h.path[0].selects.is_empty() => {
                let mut seg = h.path[0].clone();
                seg.selects.clear();
                let bare = HierarchicalIdentifier {
                    root: h.root.clone(),
                    module_scoped: h.module_scoped,
                    path: vec![seg],
                    span: h.span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                };
                let e = Expression::new(ExprKind::Ident(Box::new(bare)), lvalue.span);
                if let Some(k) = self.lvalue_container_kind(&e) {
                    return Some(k);
                }
            }
            // `h.mb[i] = new()` — the collection is a PROPERTY reached through
            // a class HANDLE from outside the class, so the `this.` arm below
            // does not apply and an array property carries no `type_name`.
            // Read the declared type off the receiver's runtime class.
            // Both spellings occur: a MemberAccess node, and the FLATTENED
            // multi-segment Ident the parser produces for `u.h.mb`.
            ExprKind::MemberAccess(bx_member_access) => {let (recv, member) = (&bx_member_access.expr, &bx_member_access.member);
                if let ExprKind::Ident(rh) = &recv.kind
                    && let Some(hnd) = self.eval_ident_handle(&self.resolve_hier_name(rh))
                    && let Some(k) = self.handle_prop_container_kind(hnd, &member.name)
                {
                    return Some(k);
                }
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let member = h.path[h.path.len() - 1].name.name.clone();
                let head = h.path[..h.path.len() - 1]
                    .iter()
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                // `C::mb = new()`: a static property named through its class.
                if h.path.len() == 2 {
                    let mut cur = Some(h.path[0].name.name.clone());
                    while let Some(cd) = cur.as_deref().and_then(|c| self.module.classes.get(c)) {
                        if cd.static_properties.contains(&member) {
                            if let Some(crate::ast::types::DataType::TypeReference { name, .. }) =
                                cd.property_types.get(&member)
                            {
                                return self.builtin_container_kind(&name.name.name);
                            }
                            break;
                        }
                        cur = cd.extends.clone();
                    }
                }
                // A chain of handles (`o.in.mb`) is walked, not read by name.
                let hnd = self.eval_ident_handle(&head).or_else(|| {
                    let recv = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), lvalue.span);
                    self.eval_handle_expr(&recv)
                });
                if let Some(hnd) = hnd
                    && let Some(k) = self.handle_prop_container_kind(hnd, &member)
                {
                    return Some(k);
                }
            }
            _ => {}
        }
        let prop: Option<String> = match &lvalue.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => Some(h.path[0].name.name.clone()),
            ExprKind::MemberAccess(bx_member_access1) if matches!(bx_member_access1.expr.kind, ExprKind::This) => {let (_expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                Some(member.name.clone())
            }
            _ => None,
        };
        if let Some(pn) = &prop {
            // 1. tracked local (procedural `mailbox m;`).
            if let Some(k) = self.var_container_types.get(pn) {
                return self.builtin_container_kind(k);
            }
            // 2. class property of the current class (walk the hierarchy).
            if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
                let mut cur = Some(ctx);
                while let Some(cn) = cur {
                    if let Some(cd) = self.module.classes.get(&cn) {
                        if let Some(sig) = cd.properties.get(pn) {
                            if let Some(k) = sig
                                .type_name
                                .as_deref()
                                .and_then(|t| self.builtin_container_kind(t))
                            {
                                return Some(k);
                            }
                            // An ARRAY property carries no `type_name` — only
                            // scalars do — so `mailbox mb[2];` as a class member
                            // looked like a non-container and `mb[i] = new()`
                            // inside a method never allocated. Fall back to the
                            // declared type before giving up.
                            if let Some(crate::ast::types::DataType::TypeReference { name, .. }) =
                                cd.property_types.get(pn)
                                && let Some(k) = self.builtin_container_kind(&name.name.name)
                            {
                                return Some(k);
                            }
                            return None;
                        }
                        cur = cd.extends.clone();
                    } else {
                        break;
                    }
                }
            }
        }
        // 3. module-scope signal (get_expr_type_name returns "mailbox" here).
        // §8.30.1: a USER class that SHADOWS a builtin container name — e.g.
        // `package p; class weak_reference #(type T=int); ... endclass endpackage`,
        // used as `p::weak_reference#(B) wr = new;` — must NOT be misread as
        // the builtin `std::weak_reference` (get_expr_type_name returns the
        // collapsed bare leaf `weak_reference`, losing the `p::` scope).
        // Since the builtin containers are never in `module.classes`, a
        // module var whose declared type resolves to a user-declared class is
        // a real class handle, not a container.
        let is_user_class_var = || {
            let ExprKind::Ident(h) = &lvalue.kind else { return false };
            if h.path.len() != 1 {
                return false;
            }
            let Some(dt) = self.module.var_decl_types.get(&h.path[0].name.name) else {
                return false;
            };
            let crate::ast::types::DataType::TypeReference { name, .. } = self.resolve_dt_ref(dt)
            else {
                return false;
            };
            // §8.30.1: `pkg::weak_reference` names a USER class, not the
            // builtin `std::weak_reference`. Rebuild the fully-scoped name
            // from the scopes the parser kept (`::` prefix, outermost first).
            let mut base = name.name.name.clone();
            for s in name.scopes.iter().rev() {
                base = format!("{}::{base}", s.name.name);
            }
            self.module.classes.contains_key(&base)
        };
        self.get_expr_type_name(lvalue)
            .as_deref()
            .and_then(|t| {
                if is_user_class_var() {
                    return None;
                }
                self.builtin_container_kind(t)
            })
            // 4. a member of an unpacked struct, whatever holds the struct.
            .or_else(|| match self.lvalue_static_type(lvalue)? {
                DataType::TypeReference { name, .. } => {
                    self.builtin_container_kind(&name.name.name)
                }
                _ => None,
            })
    }

    /// §7.2, §8.4: the declared type of the member path `e` (`s.mb`,
    /// `s.in.mb`, `h.s.mb`, `C::s.mb`, `q[0].mb`, `this.s.mb`), walked from
    /// its root through struct members and class properties. The leaves of
    /// an unpacked struct carry no type name of their own, so a member that
    /// is a handle of a built-in class (`mailbox`, `semaphore`) was not
    /// known to be one and `s.mb = new()` constructed nothing. None when
    /// the path is not such a chain.
    pub(super) fn lvalue_static_type(&self, e: &Expression) -> Option<DataType> {
        fn collect<'a>(e: &'a Expression, out: &mut Vec<&'a str>) -> bool {
            match &e.kind {
                ExprKind::Ident(h) if h.root.is_none() => {
                    out.extend(h.path.iter().map(|s| s.name.name.as_str()));
                    true
                }
                ExprKind::MemberAccess(bx_member_access2) => {let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                    collect(expr, out) && {
                        out.push(member.name.as_str());
                        true
                    }
                }
                ExprKind::Index { expr, .. } => collect(expr, out),
                ExprKind::This => {
                    out.push("this");
                    true
                }
                _ => false,
            }
        }
        enum At {
            Class(String),
            Type(DataType),
        }
        let mut segs: Vec<&str> = Vec::new();
        if !collect(e, &mut segs) || segs.len() < 2 {
            return None;
        }
        let ctx_class = || self.class_context_stack.last().cloned().flatten();
        let is_struct = |dt: &DataType| matches!(self.resolve_dt_ref(dt), DataType::Struct(_));
        let root = segs[0];
        // The struct variable may be named through its scope (`g_blk.s` of
        // a generate block, `u.s` of an instance): the longest declared
        // prefix of the path is the variable.
        let struct_var = (1..segs.len()).rev().find_map(|k| {
            let name = segs[..k].join(".");
            let scoped = self.hint_scoped(&name);
            scoped
                .as_deref()
                .and_then(|s| self.module.var_decl_types.get(s))
                .or_else(|| self.module.var_decl_types.get(name.as_str()))
                .filter(|dt| is_struct(dt))
                .map(|dt| (dt.clone(), k))
        });
        let (mut at, rest) = if root == "this" {
            (At::Class(ctx_class()?), &segs[1..])
        } else if let Some((dt, k)) = struct_var {
            (At::Type(dt), &segs[k..])
        } else if let Some(c) = self.class_of_var(root) {
            (At::Class(c), &segs[1..])
        } else {
            // A bare property of the running method's object.
            (At::Class(ctx_class()?), &segs[..])
        };
        for seg in rest {
            let class = match &at {
                At::Class(c) => Some(c.clone()),
                At::Type(dt) => match self.resolve_dt_ref(dt) {
                    DataType::Struct(su) => {
                        let m = su
                            .members
                            .iter()
                            .find(|m| m.declarators.iter().any(|d| d.name.name == *seg))?;
                        at = At::Type(m.data_type.clone());
                        None
                    }
                    DataType::TypeReference { name, .. }
                        if self.module.classes.contains_key(&name.name.name) =>
                    {
                        Some(name.name.name.clone())
                    }
                    _ => return None,
                },
            };
            if let Some(c) = class {
                let base = c.split('#').next().unwrap_or(&c).trim();
                let owners = self.prop_owners(base);
                let (_, cd) = owners.get(*seg)?;
                at = At::Type(cd.property_types.get(*seg)?.clone());
            }
        }
        match at {
            At::Type(dt) => Some(dt),
            At::Class(_) => None,
        }
    }

    /// §7.2/§8.4: the class a CLASS-HANDLE member of an unpacked struct
    /// variable (`s.h`, `s.inner.h`) names, walked from the variable's
    /// declared type. The struct's leaves carry no type name of their own,
    /// so `s.h = new` found no class to construct and left `s.h` null.
    pub(super) fn struct_member_class_type(
        &self,
        root: &str,
        members: &[String],
    ) -> Option<String> {
        let mut dt = self.module.var_decl_types.get(root)?;
        for m in members {
            let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
                return None;
            };
            dt = &su
                .members
                .iter()
                .find(|sm| sm.declarators.iter().any(|d| &d.name.name == m))?
                .data_type;
        }
        let DataType::TypeReference { name, .. } = dt else {
            return None;
        };
        let tn = &name.name.name;
        if self.module.classes.contains_key(tn) {
            return Some(tn.clone());
        }
        self.resolve_simple_typedef_class(tn)
    }

    pub(super) fn lookup_type_member(&self, type_name: &str, member: &str) -> Option<String> {
        if let Some(t) = self.class_prop_type_named(type_name, member) {
            return Some(t);
        }
        // Read the typedef in place: a register-block struct has hundreds
        // of members, and this runs for every dotted name the interpreter
        // reads or writes (`dotted_name_declared_class`).
        if let Some(dt) = self.module.typedef_types.get(type_name) {
            let resolved = Self::resolve_type_ref_borrowed(dt, &self.module.typedef_types);
            if let DataType::Struct(su) = resolved {
                for m in &su.members {
                    for d in &m.declarators {
                        if d.name.name == member {
                            if let DataType::TypeReference { name, .. } = &m.data_type {
                                return Some(name.name.name.clone());
                            }
                            if let DataType::TypeReference { name, .. } =
                                self.resolve_dt_ref(&m.data_type)
                            {
                                return Some(name.name.name.clone());
                            }
                        }
                    }
                }
            }
        }
        None
    }

    pub(super) fn class_prop_type_named(&self, class_name: &str, prop: &str) -> Option<String> {
        let owners = self.prop_owners(class_name);
        {
            if let Some((_, cd)) = owners.get(prop) {
                if let Some(DataType::TypeReference { name, .. }) = cd.property_types.get(prop)
                    && Self::is_process_state_type_ref(name)
                {
                    return Some("process::state".to_string());
                }
                if let Some(sig) = cd.properties.get(prop) {
                    if let Some(t) = &sig.type_name {
                        if self.module.classes.contains_key(t.as_str())
                            || self.module.enum_members.contains_key(t.as_str())
                            // A covergroup-typed property (the implicit
                            // variable a class-body covergroup declares).
                            || self.module.covergroups.contains_key(t.as_str())
                            // §6.20.3: a TYPE-parameter name passes through —
                            // the caller resolves it to the bound concrete
                            // type via the instance's type_bindings.
                            || cd.type_param_names.iter().any(|p| p == t)
                        {
                            return Some(t.to_string());
                        }
                        // A class-local typedef (e.g. `this_type` =
                        // `Self#(T)`): resolve it to the concrete class so a
                        // `static this_type m_inst; m_inst = new()` property
                        // constructs the right class. `resolve_typeref_class_name`
                        // is context-aware (resolves `this_type` to the
                        // enclosing class). Without this, the typedef name
                        // matched none of the cases above, returned None, and
                        // `new()` fell through to a wrong/empty construction.
                        let tn = crate::ast::types::TypeName {
                            scopes: Vec::new(),
                            name: crate::ast::Identifier {
                                name: t.to_string(),
                                span: crate::ast::Span::dummy(),
                            },
                            span: crate::ast::Span::dummy(),
                            bound: Default::default(),
                        };
                        if let Some(resolved) = self.resolve_typeref_class_name(&tn) {
                            return Some(resolved);
                        }
                    }
                    return None;
                }
            }
        }
        None
    }

    /// Reverse-map an enum integer value to its member name. With a known enum
    /// type, looks it up directly; otherwise searches all enum tables for a
    /// member with that value, preferring the largest enum (which, for riscv-dv,
    /// is the instruction-name enum the lookup is almost always for).
    /// Root collection name of a `foreach` target (`a`, `a[i]`, `obj.a`).
    pub(super) fn foreach_array_root_name(expr: &Expression) -> Option<String> {
        match &expr.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.clone()),
            ExprKind::Index { expr: base, .. } => Self::foreach_array_root_name(base),
            ExprKind::MemberAccess(bx_member_access3) => { let member = &bx_member_access3.member; Some(member.name.clone()) },
            _ => None,
        }
    }

    #[inline]
    fn method_needs_decl_meta(
        block: &super::bytecode::CompiledBlock,
        body: &[crate::ast::stmt::Statement],
    ) -> bool {
        use super::bytecode::Insn;
        use crate::ast::stmt::StatementKind;
        block.instructions.iter().any(|i| {
            matches!(
                i,
                Insn::Cast(..) | Insn::StmtFallback(..) | Insn::EvalExprFallback(..)
                    | Insn::LoadVifSignal(..)
            )
        }) && body.iter().any(|st| {
            matches!(
                st.kind,
                StatementKind::VarDecl { .. } | StatementKind::ParamDecl { .. }
            )
        })
    }

    /// Find an enum value name with the receiver's own storage names as extra list
    /// keys: an ANONYMOUS enum (or an inline-enum local) has no typedef, so
    /// its member list is keyed by the VARIABLE name (§6.19.6) — the
    /// `first/last/num` path already consulted it, `.name()` did not and
    /// fell to the design-wide by-value scan, which picks whichever enum of
    /// the largest size happens to hold the value.
    pub(super) fn enum_value_name_keyed(
        &self,
        value: u64,
        type_hint: Option<&str>,
        var_keys: &[String],
    ) -> Option<String> {
        let by_key = |k: &str| -> Option<String> {
            self.module.enum_members.get(k).and_then(|members| {
                members
                    .iter()
                    .find(|(_, v)| *v == value)
                    .map(|(n, _)| n.clone())
            })
        };
        if let Some(t) = type_hint {
            if let Some(n) = by_key(t) {
                return Some(n);
            }
        }
        for k in var_keys {
            if let Some(n) = by_key(k) {
                return Some(n);
            }
        }
        let mut best: Option<(usize, String)> = None;
        for (k, members) in &self.module.enum_members {
            if k == "process::state" || k == "std::process::state" {
                continue;
            }
            for (n, v) in members {
                if *v == value {
                    let sz = members.len();
                    if best.as_ref().is_none_or(|(bsz, _)| sz > *bsz) {
                        best = Some((sz, n.clone()));
                    }
                }
            }
        }
        best.map(|(_, n)| n)
    }

    /// Is `e` STATICALLY a class-handle expression? Guards the §8.12
    /// copy-constructor reading of `new <src>`: construction vs copy is
    /// decided by the operand's DECLARED type, never its runtime value —
    /// an int arg (`new(i)`) whose value collides with a live heap index
    /// must construct, not shallow-copy heap object #i.
    pub(super) fn expr_is_class_handle(&self, e: &Expression) -> bool {
        if matches!(e.kind, ExprKind::This) {
            return true;
        }
        self.get_expr_type_name(e).is_some_and(|t| {
            let t = self.resolve_type_param_binding(&t).unwrap_or(t);
            self.module.classes.contains_key(&t)
        })
    }

    /// §8.7, §8.12: `new(h)` runs the constructor; only `new h` copies. A
    /// handle `h` passed to a constructor that cannot take one is no legal
    /// call, and is taken for a copy of `h`: the copy, if `args` is one such
    /// handle of class `cn`.
    pub(super) fn copy_for_handle_new(&mut self, cn: &str, args: &[Expression]) -> Option<Value> {
        let [src] = args else {
            return None;
        };
        if !matches!(
            src.kind,
            ExprKind::Ident(_)
                | ExprKind::MemberAccess { .. }
                | ExprKind::Index { .. }
                | ExprKind::This
        ) || self.ctor_may_take_handle(cn)
            || self.hides_a_handle(src)
            || !self.expr_is_class_handle(src)
        {
            return None;
        }
        let h = self.eval_expr(src).to_u64().unwrap_or(0) as usize;
        let copies = h != 0
            && matches!(self.heap.get(h), Some(Some(inst))
                if self.class_extends(&inst.class_name, cn));
        copies.then(|| self.copy_construct(h))
    }

    /// §12.7.1: is `e` a variable of the current frame with no class type,
    /// such as a loop's `int`? `expr_is_class_handle` may then answer for a
    /// handle of the same name further out.
    fn hides_a_handle(&self, e: &Expression) -> bool {
        let ExprKind::Ident(h) = &e.kind else {
            return false;
        };
        let [seg] = h.path.as_slice() else {
            return false;
        };
        let name = seg.name.name.as_str();
        seg.selects.is_empty()
            && self.frame_get(name).is_some()
            && !self
                .local_type_stack
                .last()
                .is_some_and(|(classes, _)| classes.contains_key(name))
    }

    /// Can the first formal of class `cn`'s constructor be a handle? A class
    /// without a constructor has its base's, or one with no formals (§8.7).
    fn ctor_may_take_handle(&self, cn: &str) -> bool {
        use crate::ast::decl::ClassMethodKind;
        let mut class = self.module.classes.get(cn);
        while let Some(cd) = class {
            let Some(m) = cd.methods.get("new") else {
                class = cd.extends.as_ref().and_then(|b| self.module.classes.get(b));
                continue;
            };
            let ports = match &m.kind {
                ClassMethodKind::Function(f) => &f.ports,
                ClassMethodKind::Task(t) => &t.ports,
                _ => return true,
            };
            return ports.first().is_some_and(|p| {
                !p.dimensions.is_empty() || !Self::type_is_plain_scalar(&p.data_type)
            });
        }
        false
    }

    /// True when `expr`'s DECLARED type is the given built-in class (`"mailbox"`,
    /// `"semaphore"`, `"weak_reference"`), whatever its current value is.
    pub(super) fn is_declared_builtin_container(&self, expr: &Expression, kind: &str) -> bool {
        // §6.18: a typedef of a built-in class type is one too.
        let matches_kind = |t: &str| self.builtin_container_kind(t) == Some(kind);
        if let ExprKind::Ident(hier) = &expr.kind {
            let name = self.resolve_hier_name(hier);
            if self
                .var_container_types
                .get(&*name)
                .is_some_and(|k| matches_kind(k))
            {
                return true;
            }
            // A class property keeps its declared type on the class, not on
            // any signal — `local mailbox m;` inside a driver reaches here.
            if let Some(leaf) = hier.path.last().map(|s| s.name.name.as_str()) {
                if let Some(Some(cur)) = self.class_context_stack.last() {
                    if self
                        .module
                        .classes
                        .get(cur)
                        .and_then(|cd| cd.property_types.get(leaf))
                        .and_then(|dt| match dt {
                            DataType::TypeReference { name, .. } => Some(name.name.name.clone()),
                            _ => None,
                        })
                        .is_some_and(|t| matches_kind(&t))
                    {
                        return true;
                    }
                }
            }
        }
        self.get_expr_type_name(expr)
            .is_some_and(|t| matches_kind(&t))
    }

    pub(super) fn is_declared_mailbox(&self, expr: &Expression) -> bool {
        self.is_declared_builtin_container(expr, "mailbox")
    }

    pub(super) fn is_declared_weak_reference(&self, expr: &Expression) -> bool {
        self.is_declared_builtin_container(expr, "weak_reference")
    }

    /// Element class of a bare module-scoped / package-scoped unpacked
    /// collection of a class type, resolved from the variable's DECLARED
    /// DataType. `var_decl_types` is keyed by the BASE name and stores the
    /// ELEMENT type (for `K m [string]` it holds the `TypeReference` "K"), so
    /// a `= new` assigning into an element slot can construct the right class.
    ///
    /// Without this the ARRAY-element type maps
    /// `array_elem_class` / `var_class_types` are keyed only for ranged / local
    /// arrays and class-member collections; a MODULE/PACKAGE-scope assoc
    /// array of a class (e.g. UVM's `uvm_seed_map uvm_random_seed_table_lookup
    /// [string]`) has no entry, `elem_cls` resolved the element type as unknown,
    /// and `uvm_random_seed_table_lookup[inst_id] = new;` fell through to an
    /// OPAQUE "unknown-LHS" instance, so the stored handle deref'd null the
    /// moment a seed was read back (`seed_map.seed_table` null deref at t=0).
    pub(super) fn declared_collection_elem_class(&self, name: &str) -> Option<String> {
        // Package-scoped collections (e.g. UVM's
        // `uvm_seed_map uvm_random_seed_table_lookup [string]` inside
        // `package uvm_pkg`) may be keyed under a QUALIFIED name
        // (`uvm_pkg::uvm_random_seed_table_lookup`). Try the bare name
        // first, then a leaf-name match so a bare in-scope reference finds
        // its declared type either way.
        //
        // The leaf-name match goes through a ONE-TIME index
        // (`var_decl_leaf_index`): the id-collision-in-heap gates call
        // here on every member/indexed access, and scanning the whole
        // `var_decl_types` map with an `rsplit(':')` per key was ~5.5ms
        // per access on a 370K-signal SoC — 96% of the run's CPU. The
        // index only PROPOSES candidate keys; the live map stays
        // authoritative, so runtime insertions (formal / foreach
        // metadata, always keyed by the exact bare name the direct probe
        // above already covers) cannot be missed, and a key removed since
        // the index was built (`clear_formal_metadata`) simply fails the
        // live get and is skipped, exactly like a key the old scan never
        // saw. The first candidate still present decides the answer, as
        // the old scan's first leaf match did.
        if let Some(dt) = self.module.var_decl_types.get(name) {
            return self.declared_elem_class_of_dt(dt);
        }
        let leaf = name.rsplit(':').next().unwrap_or(name);
        let candidates = self.var_decl_leaf_index().get(leaf)?;
        for key in candidates {
            if let Some(dt) = self.module.var_decl_types.get(key) {
                return self.declared_elem_class_of_dt(dt);
            }
        }
        None
    }

    /// Resolution half of `declared_collection_elem_class`: a
    /// `TypeReference` DataType naming a registered class or covergroup.
    pub(super) fn declared_elem_class_of_dt(&self, dt: &DataType) -> Option<String> {
        let cn = match dt {
            DataType::TypeReference { name, .. } => name.name.name.clone(),
            _ => return None,
        };
        if self.module.classes.contains_key(&cn) || self.module.covergroups.contains_key(&cn) {
            Some(cn)
        } else {
            None
        }
    }

    /// Storage names under which an enum receiver's member list may be keyed
    /// when it has no typedef: its resolved name and its bare leaf.
    pub(super) fn enum_receiver_keys(&self, expr: &Expression) -> Vec<String> {
        let mut keys = Vec::new();
        if let ExprKind::Ident(h) = &expr.kind {
            keys.push(self.resolve_hier_name(h).into_owned());
            if let Some(leaf) = h.path.last() {
                if h.path.len() > 1 || keys[0] != leaf.name.name {
                    keys.push(leaf.name.name.clone());
                }
            }
        }
        keys
    }
}

impl Simulator {
    // Width zero denotes a string whose bytes are sized by the stored value.
    fn gather_vm_fields(
        &self,
        su: &crate::ast::types::StructUnionType,
        prefix: &str,
        depth: usize,
        fields: &mut Vec<(String, u32, bool)>,
    ) -> bool {
        if depth >= 8 {
            return false;
        }
        for m in &su.members {
            let dt = self.resolve_dt_ref(&m.data_type);
            if self.type_is_unpacked_collection(&m.data_type) {
                return false;
            }
            for d in &m.declarators {
                let key = format!("{prefix}{}", d.name.name);
                if let DataType::Struct(inner) = dt
                    && Self::spreads_member_wise(inner)
                {
                    if !d.dimensions.is_empty()
                        || !self.gather_vm_fields(inner, &format!("{key}."), depth + 1, fields)
                    {
                        return false;
                    }
                    continue;
                }
                let width = if Self::is_string_data_type(dt) {
                    0
                } else {
                    if !Self::integral_dt(dt) {
                        return false;
                    }
                    let w = super::elaborate::resolve_type_width(
                        &m.data_type,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    if w == 0 {
                        return false;
                    }
                    w
                };
                let signed = super::elaborate::is_type_signed_resolved(
                    &m.data_type,
                    &self.module.typedef_types,
                );
                match d.dimensions.as_slice() {
                    [] => fields.push((key, width, signed)),
                    [dim] => {
                        let Some((l, r)) = self.fixed_dim_span(dim) else {
                            return false;
                        };
                        if l.abs_diff(r) > 63 {
                            return false;
                        }
                        for i in l.min(r)..=l.max(r) {
                            fields.push((format!("{key}[{i}]"), width, signed));
                        }
                    }
                    _ => return false,
                }
                if fields.len() > 128 {
                    return false;
                }
            }
        }
        true
    }

    // §7.2.2: use a fixed list of integral leaves only for invariant layouts.
    fn compiled_struct_shapes(&self, class: &str) -> HashMap<String, super::bytecode::StructShape> {
        use super::bytecode::{CellStorage, StructShape};
        let mut shapes = HashMap::default();
        let mut cur = Some(class);
        let mut seen = HashSet::default();
        for _ in 0..64 {
            let Some(cd) = cur.and_then(|c| self.module.classes.get(c)) else {
                break;
            };
            if !cd.param_order.is_empty() || !cd.type_param_names.is_empty() {
                break;
            }
            for (name, dt) in cd.property_types.iter() {
                if !seen.insert(name.clone())
                    || cd.param_sized_props.contains_key(name)
                    || self.class_member_names().hidden_colls.contains(name)
                {
                    continue;
                }
                let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
                    continue;
                };
                if !Self::spreads_member_wise(su) {
                    continue;
                }
                let storage = if cd.static_fixed_arrays.iter().any(|(n, ..)| n == name) {
                    CellStorage::StaticFixed(class.to_owned())
                } else if cd.static_properties.contains(name) {
                    if cd.static_collections.iter().any(|(n, ..)| n == name) {
                        CellStorage::StaticCollection
                    } else {
                        CellStorage::Static(class.to_owned())
                    }
                } else if cd.assoc_properties.contains_key(name) {
                    CellStorage::Assoc
                } else if let Some((dims, _)) = cd.array_nd_properties.get(name) {
                    CellStorage::FixedNd(dims.len())
                } else if cd.array_properties.contains_key(name) {
                    CellStorage::Fixed
                } else if cd.queue_properties.contains_key(name) {
                    CellStorage::Sequence
                } else {
                    CellStorage::Object
                };
                let mut fields = Vec::new();
                if !self.gather_vm_fields(su, "", 0, &mut fields) {
                    continue;
                }
                if !fields.is_empty() {
                    shapes.insert(name.clone(), StructShape { storage, fields });
                }
            }
            cur = cd.extends.as_deref();
        }
        shapes
    }
}

impl Simulator {
    // §7.4.1: derive the context width of an indexed property member.
    // Offsets are resolved against the object's layout by the VM.
    fn vm_indexed_fields(
        &self,
        su: &crate::ast::types::StructUnionType,
        prefix: &str,
        depth: u8,
        out: &mut HashMap<String, u32>,
        seq: &mut HashMap<String, u32>,
    ) {
        if depth > 8 || !su.dimensions.is_empty() {
            return;
        }
        for m in &su.members {
            let dt = self.resolve_dt_ref(&m.data_type);
            for d in &m.declarators {
                let key = format!("{prefix}.{}", d.name.name);
                if let DataType::Struct(inner) = dt {
                    if d.dimensions.is_empty() {
                        self.vm_indexed_fields(inner, &key, depth + 1, out, seq);
                    }
                    continue;
                }
                if !Self::integral_dt(dt) || self.type_is_unpacked_collection(&m.data_type) {
                    continue;
                }
                let w = super::elaborate::resolve_type_width(
                    &m.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                if d.dimensions.len() == 1 && Self::coll_kind_of(&d.dimensions).is_some() {
                    seq.insert(key, w);
                    continue;
                }
                let width = match d.dimensions.as_slice() {
                    [dim] if self.fixed_dim_span(dim).is_some() => w,
                    [] => {
                        let Some(dims) = super::elaborate::packed_full_dims_chained(
                            dt,
                            &self.module.parameters,
                            &self.module.typedef_types,
                        ) else {
                            continue;
                        };
                        let Some(&(l, r)) = dims.first() else {
                            continue;
                        };
                        let Some(n) = l
                            .abs_diff(r)
                            .checked_add(1)
                            .and_then(|n| u32::try_from(n).ok())
                        else {
                            continue;
                        };
                        w / n
                    }
                    _ => continue,
                };
                if width != 0 {
                    out.insert(key, width);
                }
            }
        }
    }
}

impl Simulator {
    // §7.4, §8.9: record the declared shape separately from the store
    // selected at execution by the active object or specialization.
    fn configure_method_collections<'a>(
        &'a self,
        cname: &str,
        compiler: &mut super::bytecode::BytecodeCompiler<'a>,
    ) {
        let mut record = |name: &str, store: String, su: &crate::ast::types::StructUnionType| {
            let fields = su
                .members
                .iter()
                .flat_map(|m| m.declarators.iter())
                .filter(|d| d.dimensions.is_empty())
                .map(|d| d.name.name.clone())
                .collect();
            compiler.loop_fields.insert(
                name.to_owned(),
                (store, !Self::spreads_member_wise(su), fields),
            );
        };
        if cname.starts_with("__free_fn__")
            && let Some((pkg, _)) = &compiler.method_pkg
        {
            let prefix = format!("{pkg}::");
            for key in self.module.associative_arrays.keys() {
                let name = key.strip_prefix(&prefix).unwrap_or(key);
                if !name.contains(['.', ':', '#', '['])
                    && !self.contested_pkg_vars.contains(name)
                    && let Some(su) = self.queue_elem_struct_cow(key)
                {
                    record(name, format!("\0pkg:{key}"), &su);
                }
            }
        } else if let Some(cd) = self.module.classes.get(cname) {
            for (name, (bounds, _)) in cd.static_nd_arrays.iter() {
                if bounds.len() == 2 && !self.class_member_names().hidden_colls.contains(name) {
                    compiler.matrix_members.insert(name.clone(), true);
                }
            }
            for (name, shape) in cd.prop_coll_shapes.iter() {
                use super::elaborate::Dim;
                if !cd.static_properties.contains(name)
                    && cd.param_order.is_empty()
                    && cd
                        .property_types
                        .get(name)
                        .is_some_and(|dt| Self::integral_dt(self.resolve_dt_ref(dt)))
                {
                    match shape.dims.as_slice() {
                        [Dim::Assoc(_), Dim::Queue] => {
                            compiler.row_pushes.insert(name.clone(), true);
                        }
                        [Dim::Queue, Dim::Queue | Dim::Dyn] => {
                            compiler.row_pushes.insert(name.clone(), false);
                        }
                        _ => {}
                    }
                }
                if matches!(
                    shape.dims.as_slice(),
                    [
                        Dim::Dyn | Dim::Queue,
                        Dim::Dyn | Dim::Queue | Dim::Fixed(Some(_))
                    ]
                ) && !self.class_member_names().hidden_colls.contains(name)
                    && cd
                        .property_types
                        .get(name)
                        .is_some_and(|dt| Self::integral_dt(self.resolve_dt_ref(dt)))
                {
                    compiler.matrix_members.insert(name.clone(), false);
                }
            }
            for (name, dt) in cd.property_types.iter() {
                if self.class_member_names().hidden_colls.contains(name) {
                    continue;
                }
                let store = if cd.static_collections.iter().any(|(n, ..)| n == name) {
                    format!("\0static:{name}")
                } else if cd.queue_properties.contains_key(name) {
                    name.clone()
                } else {
                    continue;
                };
                let dt = match dt {
                    DataType::TypeReference { name: tn, .. } => {
                        cd.typedef_targets.get(&tn.name.name).unwrap_or(dt)
                    }
                    _ => dt,
                };
                if let DataType::Struct(su) = self.resolve_dt_ref(dt) {
                    record(name, store, su);
                }
            }
        }
        if let Some(cd) = self.module.classes.get(cname) {
            let mut owner = Some(cd);
            for _ in 0..64 {
                let Some(decl) = owner else { break };
                if !decl.param_order.is_empty() {
                    break;
                }
                for (n, _, _, w) in decl.static_fixed_arrays.iter() {
                    if self.class_member_names().hidden_colls.contains(n) {
                        continue;
                    }
                    if let Some((signed, _)) = self.static_array_integral_elem(decl, n, None) {
                        let dims = decl
                            .static_nd_arrays
                            .get(n)
                            .map_or(1, |(bounds, _)| bounds.len());
                        compiler
                            .fixed_cells
                            .entry(n.clone())
                            .or_insert_with(|| (format!("{}::{n}", decl.name), dims, *w, signed));
                    }
                }
                owner = decl
                    .extends
                    .as_ref()
                    .and_then(|c| self.module.classes.get(c));
            }
            if !compiler.fixed_cells.is_empty() {
                compiler.set_tasks(&self.module.tasks);
            }
            if cd.param_order.is_empty() {
                for (n, (dims, w)) in cd.array_nd_properties.iter() {
                    if cd
                        .property_types
                        .get(n)
                        .is_some_and(|dt| Self::integral_dt(self.resolve_dt_ref(dt)))
                    {
                        let signed = super::elaborate::is_type_signed_resolved(
                            &cd.property_types[n],
                            &self.module.typedef_types,
                        );
                        compiler
                            .fixed_cells
                            .insert(n.clone(), (format!("\0this:{n}"), dims.len(), *w, signed));
                    }
                }
            }
        }
    }
}
