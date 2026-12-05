//! `$bits` of an associative array or a collection of collections (§20.6.2).
//!
//! §20.6.2 sizes a dynamically sized operand by what it holds when `$bits`
//! is called, 0 when it is empty. An associative array holds its entries
//! (`int aa[int]` with three entries is 96 bits) and a collection of
//! collections the elements of every row (`int qa[2][$]`); a row of one
//! (`qa[1]`) is sized the same way.

use super::*;

impl Simulator {
    /// §20.6.2: `$bits` of an associative array, a collection of collections
    /// or a row of one, from their current contents; `None` for any other
    /// operand.
    pub(super) fn dyn_aggregate_bits(&mut self, arg: &Expression) -> Option<u64> {
        if self.module.associative_arrays.is_empty() && self.module.coll_shapes.is_empty() {
            let names = self.class_member_names();
            if names.assoc_props.is_empty() && names.shaped_props.is_empty() {
                return None;
            }
        }
        let (base, index) = match &arg.kind {
            ExprKind::Index { expr, index } => (expr.as_ref(), Some(index.as_ref())),
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| s.selects.is_empty()) => {
                (arg, None)
            }
            ExprKind::MemberAccess { .. } => (arg, None),
            _ => return None,
        };
        let mut name = self.dyn_aggregate_store(base)?;
        if let Some(ix) = index {
            // A row is named by its integral index; an associative row is
            // keyed otherwise and keeps the general path.
            if self.is_associative_array(&name) {
                return None;
            }
            let i = self.eval_expr(ix);
            if i.has_xz() {
                return None;
            }
            name = format!("{name}[{}]", i.to_i64()?);
        }
        let root_end = name.find('[').unwrap_or(name.len());
        let ew = u64::from(self.coll_elem_width(&name[..root_end]).or_else(|| {
            self.module
                .assoc_elem_widths
                .get(&name[..root_end])
                .copied()
        })?);
        if let Some((shape, depth)) = self.coll_shape_at(&name) {
            let dims = shape.dims.get(depth..)?.to_vec();
            return self.dims_bits(&name, &dims, ew);
        }
        if self.is_associative_array(&name) {
            return Some(self.assoc_len(&name) as u64 * ew);
        }
        None
    }

    /// The store of an associative array or a collection of collections
    /// that `e` names: a property of an object (`<handle>#m`) or a design
    /// variable.
    fn dyn_aggregate_store(&mut self, e: &Expression) -> Option<String> {
        let prop = match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let n = h.path[0].name.name.as_str();
                let local = self.local_stack.last().is_some_and(|l| l.contains_key(n));
                match self.this_stack.last().copied().flatten() {
                    Some(this) if !local && self.class_prop_declarer(this, n).is_some() => {
                        Some((this, n.to_string()))
                    }
                    _ => None,
                }
            }
            ExprKind::Ident(_) | ExprKind::MemberAccess { .. } => self.class_prop_receiver(e),
            _ => None,
        };
        if let Some((h, p)) = prop {
            let key = Self::handle_member_key(h, &p);
            return (self.is_associative_array(&key) || self.root_coll_shape(&key).is_some())
                .then_some(key);
        }
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if self.ident_shadowed_by_non_collection(h) {
            return None;
        }
        let nm = self.resolve_hier_name(h).to_string();
        let nm = self.instance_assoc_member(&nm).unwrap_or(nm);
        (self.is_associative_array(&nm) || self.module.coll_shapes.contains_key(&nm)).then_some(nm)
    }

    /// The bits the elements of row `name` with the remaining dimensions
    /// `dims` hold now, `ew` bits each.
    fn dims_bits(&self, name: &str, dims: &[Dim], ew: u64) -> Option<u64> {
        let rest = &dims[1..];
        match dims.first()? {
            Dim::Fixed(Some((lo, hi))) => {
                if rest.is_empty() {
                    return Some(((hi - lo).unsigned_abs() + 1) * ew);
                }
                let mut total = 0u64;
                for i in *lo..=*hi {
                    total =
                        total.saturating_add(self.dims_bits(&format!("{name}[{i}]"), rest, ew)?);
                }
                Some(total)
            }
            Dim::Fixed(None) => None,
            Dim::Dyn | Dim::Queue => {
                let n = self.get_queue_size(name);
                if rest.is_empty() {
                    return Some(n * ew);
                }
                let mut total = 0u64;
                for k in 0..n {
                    total =
                        total.saturating_add(self.dims_bits(&format!("{name}[{k}]"), rest, ew)?);
                }
                Some(total)
            }
            Dim::Assoc(_) => rest.is_empty().then(|| self.assoc_len(name) as u64 * ew),
        }
    }
}
