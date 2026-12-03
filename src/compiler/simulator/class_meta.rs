//! O(1) subtype and interface-cast metadata (`ClassMeta`, Cohen's display).
//!
//! Each canonical `ElaboratedClass` (excluding specializations of dependent-base
//! classes with per-spec chains only when needed) receives a dense `u32` ID,
//! a fixed-depth ancestor display `ancestors[0..=depth]` where
//! `ancestors[depth] == id`, and a sorted slice of all transitively implemented
//! or extended interface-class IDs. `$cast` and `class_is_a` resolve aliases
//! once into IDs (invalidated if `type_tables_gen` advances due to a runtime
//! `typedef`) and answer subtype queries in O(1) without heap allocation.

use super::*;

#[derive(Clone, Debug)]
pub(super) struct ClassMeta {
    pub(super) id: u32,
    pub(super) depth: u16,
    pub(super) ancestors: Box<[u32]>,
    pub(super) ifaces: Box<[u32]>,
    pub(super) ancestor_origins: Box<[u32]>,
    pub(super) is_interface: bool,
    pub(super) is_final: bool,
    pub(super) has_params: bool,
    pub(super) is_dep: bool,
}

#[derive(Default, Debug)]
pub(super) struct ClassMetaTable {
    pub(super) metas: Vec<ClassMeta>,
    pub(super) canon_to_id: HashMap<String, u32>,
    pub(super) alias_to_id: HashMap<String, Option<u32>>,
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
        if sub.depth >= sup.depth && sub.ancestors[sup.depth as usize] == sup.id {
            return true;
        }
        if sup.is_interface && sub.ifaces.binary_search(&sup.id).is_ok() {
            return true;
        }
        if !sub.ancestor_origins.is_empty() && sub.ancestor_origins.contains(&sup.id) {
            return true;
        }
        false
    }

    #[inline]
    pub(super) fn meta(&self, id: u32) -> &ClassMeta {
        &self.metas[id as usize]
    }
}

impl Simulator {
    /// Resolve any class name, typedef alias, or `C#(...)` spelling to its
    /// dense `ClassMeta` id, lazily building the Cohen's display entry and
    /// caching the raw spelling in `alias_to_id` (invalidated on `type_tables_gen`
    /// changes). Returns `None` if `name` does not resolve to an entry in
    /// `self.module.classes`.
    pub(super) fn resolve_class_meta_id(&self, name: &str) -> Option<u32> {
        {
            let mut tbl = self.class_meta.borrow_mut();
            if tbl.type_gen != self.type_tables_gen {
                tbl.alias_to_id.clear();
                tbl.type_gen = self.type_tables_gen;
            } else if let Some(&cached) = tbl.alias_to_id.get(name) {
                return cached;
            }
        }
        let mut stack: Vec<String> = Vec::new();
        let ans = self.resolve_or_build_class_meta(name, &mut stack);
        let mut tbl = self.class_meta.borrow_mut();
        if tbl.type_gen == self.type_tables_gen {
            tbl.alias_to_id.insert(name.to_string(), ans);
        }
        ans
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
            Some(pid) => self.class_meta.borrow().metas[pid as usize]
                .ancestors
                .to_vec(),
            None => Vec::new(),
        };

        let mut ifaces: Vec<u32> = match parent_id {
            Some(pid) => self.class_meta.borrow().metas[pid as usize].ifaces.to_vec(),
            None => Vec::new(),
        };
        if let Some(pid) = parent_id {
            if self.class_meta.borrow().metas[pid as usize].is_interface {
                ifaces.push(pid);
            }
        }

        let mut iface_queue: Vec<String> = cd.implements.clone();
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
                iface_queue.extend(icd.extends.iter().chain(&icd.implements).cloned());
                if let Some(iid) = self.resolve_or_build_class_meta(&iface_name, active) {
                    ifaces.push(iid);
                    let sub_ifs = self.class_meta.borrow().metas[iid as usize].ifaces.to_vec();
                    ifaces.extend(sub_ifs);
                }
            }
        }
        ifaces.sort_unstable();
        ifaces.dedup();

        let mut ancestor_origins: Vec<u32> = match parent_id {
            Some(pid) => self.class_meta.borrow().metas[pid as usize]
                .ancestor_origins
                .to_vec(),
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

        let mut tbl = self.class_meta.borrow_mut();
        if let Some(&id) = tbl.canon_to_id.get(canon) {
            return Some(id);
        }
        let id = tbl.metas.len() as u32;
        let depth = ancestors.len() as u16;
        ancestors.push(id);
        tbl.metas.push(ClassMeta {
            id,
            depth,
            ancestors: ancestors.into_boxed_slice(),
            ifaces: ifaces.into_boxed_slice(),
            ancestor_origins: ancestor_origins.into_boxed_slice(),
            is_interface: cd.is_interface,
            is_final: cd.is_final,
            has_params,
            is_dep,
        });
        tbl.canon_to_id.insert(canon.to_string(), id);
        Some(id)
    }

    #[inline]
    pub(super) fn class_meta_flags(&self, id: u32) -> (bool, bool) {
        let tbl = self.class_meta.borrow();
        let m = tbl.meta(id);
        (m.has_params, m.is_dep)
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
