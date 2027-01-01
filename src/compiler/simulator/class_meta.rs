//! O(1) subtype and interface-cast metadata (`ClassMeta`, Cohen's display).
//!
//! Each canonical `ElaboratedClass` (excluding specializations of dependent-base
//! classes with per-spec chains only when needed) receives a dense `u32` ID,
//! a fixed-depth ancestor display `ancestors[0..=depth]` where
//! `ancestors[depth] == id`, and a sorted slice of all transitively implemented
//! or extended interface-class IDs, stored in flat arena `Vec<u32>` pools.
//! `$cast` and `class_is_a` resolve aliases lazily into IDs (invalidated if
//! `type_tables_gen` advances due to a runtime `typedef`) and answer subtype
//! queries in O(1) without per-class heap allocations.

use super::*;

const META_FLAG_INTERFACE: u8 = 1 << 0;
const META_FLAG_FINAL: u8 = 1 << 1;
const META_FLAG_HAS_PARAMS: u8 = 1 << 2;
const META_FLAG_IS_DEP: u8 = 1 << 3;

#[derive(Clone, Copy, Debug)]
pub(super) struct ClassMeta {
    pub(super) id: u32,
    pub(super) anc_off: u32,
    pub(super) if_off: u32,
    pub(super) orig_off: u32,
    pub(super) depth: u16,
    pub(super) if_len: u16,
    pub(super) orig_len: u16,
    pub(super) flags: u8,
}

impl ClassMeta {
    #[inline]
    pub(super) fn is_interface(&self) -> bool {
        self.flags & META_FLAG_INTERFACE != 0
    }

    #[inline]
    pub(super) fn has_params(&self) -> bool {
        self.flags & META_FLAG_HAS_PARAMS != 0
    }

    #[inline]
    pub(super) fn is_dep(&self) -> bool {
        self.flags & META_FLAG_IS_DEP != 0
    }
}

#[derive(Default, Debug)]
pub(super) struct ClassMetaTable {
    pub(super) metas: Vec<ClassMeta>,
    pub(super) ancestors_pool: Vec<u32>,
    pub(super) ifaces_pool: Vec<u32>,
    pub(super) origins_pool: Vec<u32>,
    pub(super) canon_to_id: HashMap<String, u32>,
    pub(super) alias_to_id: HashMap<String, Option<u32>>,
    pub(super) exact_to_id: HashMap<String, u32>,
    pub(super) type_gen: u64,
}

impl ClassMetaTable {
    #[inline]
    pub(super) fn is_a_ids(&self, sub_id: u32, sup_id: u32) -> bool {
        if sub_id == sup_id {
            return true;
        }
        let sub = &self.metas[sub_id as usize];
        let sup = &self.metas[sup_id as usize];
        if sub.depth >= sup.depth
            && self.ancestors_pool[sub.anc_off as usize + sup.depth as usize] == sup.id
        {
            return true;
        }
        if sup.is_interface() && sub.if_len > 0 {
            let start = sub.if_off as usize;
            let end = start + sub.if_len as usize;
            if self.ifaces_pool[start..end].binary_search(&sup.id).is_ok() {
                return true;
            }
        }
        if sub.orig_len > 0 {
            let start = sub.orig_off as usize;
            let end = start + sub.orig_len as usize;
            if self.origins_pool[start..end].contains(&sup.id) {
                return true;
            }
        }
        false
    }

    #[inline]
    pub(super) fn meta(&self, id: u32) -> &ClassMeta {
        &self.metas[id as usize]
    }
}

impl Simulator {
    /// Lazily resolve the `ClassMeta` ID of an instance from its `ClassLayout`
    /// (caching the resolved ID or sentinel in `layout.meta_id`).
    #[inline]
    pub(super) fn instance_meta_id(&self, inst: &super::class_state::ClassInstance) -> Option<u32> {
        let layout = inst.layout.as_deref()?;
        let raw = layout.meta_id.get();
        if raw == 0 {
            let resolved = self.resolve_class_meta_id(inst.class_name.as_str());
            let encoded = resolved.map_or(u32::MAX, |id| id + 1);
            layout.meta_id.set(encoded);
            resolved
        } else if raw == u32::MAX {
            None
        } else {
            Some(raw - 1)
        }
    }

    /// Resolve any class name, typedef alias, or `C#(...)` spelling to its
    /// dense `ClassMeta` id, lazily building the Cohen's display entry and
    /// caching non-canonical spellings in `alias_to_id` (invalidated on
    /// `type_tables_gen` changes). Returns `None` if `name` does not resolve to
    /// an entry in `self.module.classes`.
    pub(super) fn resolve_class_meta_id(&self, name: &str) -> Option<u32> {
        {
            let mut tbl = self.class_meta.borrow_mut();
            if tbl.type_gen != self.type_tables_gen {
                tbl.alias_to_id.clear();
                tbl.type_gen = self.type_tables_gen;
            } else if let Some(&cached) = tbl.canon_to_id.get(name) {
                return Some(cached);
            } else if let Some(&cached) = tbl.alias_to_id.get(name) {
                return cached;
            }
        }
        let mut stack: Vec<String> = Vec::new();
        let ans = self.resolve_or_build_class_meta(name, &mut stack);
        let mut tbl = self.class_meta.borrow_mut();
        if tbl.type_gen == self.type_tables_gen && !tbl.canon_to_id.contains_key(name) {
            tbl.alias_to_id.insert(name.to_string(), ans);
        }
        ans
    }

    /// Resolve an exact `self.module.classes` key to a dense `u32` ID
    /// without unrolling typedefs, stripping `#(...)`, or collapsing
    /// package/outer-class aliases onto `cd.name`.
    #[inline]
    pub(super) fn exact_class_meta_id(&self, class_name: &str) -> Option<u32> {
        if let Some(&id) = self.class_meta.borrow().exact_to_id.get(class_name) {
            return Some(id);
        }
        if !self.module.classes.contains_key(class_name) {
            return None;
        }
        let mut tbl = self.class_meta.borrow_mut();
        if let Some(&id) = tbl.exact_to_id.get(class_name) {
            return Some(id);
        }
        let id = tbl.exact_to_id.len() as u32;
        tbl.exact_to_id.insert(class_name.to_string(), id);
        Some(id)
    }

    fn canonical_class_entry<'a>(
        &'a self,
        raw: &str,
    ) -> Option<&'a Arc<crate::compiler::elaborate::ElaboratedClass>> {
        let unrolled = self.typedef_unroll(raw);
        let stripped = unrolled.split('#').next().unwrap_or(unrolled.as_str());
        self.module
            .classes
            .get(stripped)
            .or_else(|| self.module.classes.get(unrolled.as_str()))
    }

    fn resolve_or_build_class_meta(&self, raw: &str, active: &mut Vec<String>) -> Option<u32> {
        let cd = self.canonical_class_entry(raw)?;
        let canon = cd.name.as_str();
        if let Some(&id) = self.class_meta.borrow().canon_to_id.get(canon) {
            return Some(id);
        }
        if active.iter().any(|s| s == canon) {
            return None;
        }
        if active.len() >= 128 {
            return None;
        }
        active.push(canon.to_string());

        let parent_id = cd
            .extends
            .as_deref()
            .and_then(|ext| self.resolve_or_build_class_meta(ext, active));

        let mut ancestors: Vec<u32> = match parent_id {
            Some(pid) => {
                let tbl = self.class_meta.borrow();
                let pm = tbl.metas[pid as usize];
                let off = pm.anc_off as usize;
                let len = pm.depth as usize + 1;
                tbl.ancestors_pool[off..off + len].to_vec()
            }
            None => Vec::new(),
        };

        let mut ifaces: Vec<u32> = match parent_id {
            Some(pid) => {
                let tbl = self.class_meta.borrow();
                let pm = tbl.metas[pid as usize];
                let off = pm.if_off as usize;
                let len = pm.if_len as usize;
                let mut v = tbl.ifaces_pool[off..off + len].to_vec();
                if pm.is_interface() {
                    v.push(pid);
                }
                v
            }
            None => Vec::new(),
        };

        let mut iface_queue: Vec<String> = (*cd.implements).clone();
        if cd.is_interface {
            if let Some(ext) = &cd.extends {
                iface_queue.push(ext.clone());
            }
        }
        let mut seen_ifaces: HashSet<String> = HashSet::default();
        while let Some(iface_name) = iface_queue.pop() {
            if seen_ifaces.len() > 128 || !seen_ifaces.insert(iface_name.clone()) {
                continue;
            }
            if let Some(icd) = self.canonical_class_entry(&iface_name) {
                iface_queue.extend(icd.extends.iter().chain(icd.implements.iter()).cloned());
                if let Some(iid) = self.resolve_or_build_class_meta(&iface_name, active) {
                    ifaces.push(iid);
                    let tbl = self.class_meta.borrow();
                    let im = tbl.metas[iid as usize];
                    let off = im.if_off as usize;
                    let len = im.if_len as usize;
                    ifaces.extend_from_slice(&tbl.ifaces_pool[off..off + len]);
                }
            }
        }
        ifaces.sort_unstable();
        ifaces.dedup();

        let mut ancestor_origins: Vec<u32> = match parent_id {
            Some(pid) => {
                let tbl = self.class_meta.borrow();
                let pm = tbl.metas[pid as usize];
                let off = pm.orig_off as usize;
                let len = pm.orig_len as usize;
                tbl.origins_pool[off..off + len].to_vec()
            }
            None => Vec::new(),
        };
        let origin = self.class_origin(canon);
        if origin != canon {
            if let Some(oid) = self.resolve_or_build_class_meta(origin, active) {
                if !ancestor_origins.contains(&oid) {
                    ancestor_origins.push(oid);
                }
            }
        }

        active.pop();

        let has_params = !cd.param_order.is_empty()
            || !cd.param_defaults.is_empty()
            || !cd.type_param_names.is_empty();
        let is_dep = self.is_dep_class(canon);
        let mut flags = 0u8;
        if cd.is_interface {
            flags |= META_FLAG_INTERFACE;
        }
        if cd.is_final {
            flags |= META_FLAG_FINAL;
        }
        if has_params {
            flags |= META_FLAG_HAS_PARAMS;
        }
        if is_dep {
            flags |= META_FLAG_IS_DEP;
        }

        let mut tbl = self.class_meta.borrow_mut();
        if let Some(&id) = tbl.canon_to_id.get(canon) {
            return Some(id);
        }
        let id = tbl.metas.len() as u32;
        let depth = ancestors.len() as u16;
        ancestors.push(id);
        let anc_off = tbl.ancestors_pool.len() as u32;
        tbl.ancestors_pool.extend_from_slice(&ancestors);
        let if_off = tbl.ifaces_pool.len() as u32;
        let if_len = ifaces.len() as u16;
        tbl.ifaces_pool.extend_from_slice(&ifaces);
        let orig_off = tbl.origins_pool.len() as u32;
        let orig_len = ancestor_origins.len() as u16;
        tbl.origins_pool.extend_from_slice(&ancestor_origins);
        tbl.metas.push(ClassMeta {
            id,
            anc_off,
            if_off,
            orig_off,
            depth,
            if_len,
            orig_len,
            flags,
        });
        tbl.canon_to_id.insert(canon.to_string(), id);
        Some(id)
    }

    #[inline]
    pub(super) fn class_meta_flags(&self, id: u32) -> (bool, bool) {
        let tbl = self.class_meta.borrow();
        let m = tbl.meta(id);
        (m.has_params(), m.is_dep())
    }

    #[inline]
    pub(super) fn is_current_class_type_param(&self, name: &str) -> bool {
        let Some(Some(cc)) = self.class_context_stack.last() else {
            return false;
        };
        let base = cc.split('#').next().unwrap_or(cc.as_str());
        self.module
            .classes
            .get(base)
            .is_some_and(|cd| cd.type_param_names.iter().any(|tp| tp == name))
    }
}
