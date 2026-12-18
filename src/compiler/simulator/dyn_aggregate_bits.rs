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
        if self.no_dyn_aggregates(arg) {
            return None;
        }
        let (base, index) = match &arg.kind {
            ExprKind::Index { expr, index } => (expr.as_ref(), Some(index.as_ref())),
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| s.selects.is_empty()) => {
                (arg, None)
            }
            ExprKind::MemberAccess(_bx_member_access) => { (arg, None) },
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
        let ew = u64::from(
            self.coll_elem_width(&name[..root_end])
                .or_else(|| self.assoc_elem_width(&name[..root_end]))?,
        );
        if let Some((shape, depth)) = self.coll_shape_at(&name) {
            let dims = shape.dims.get(depth..)?.to_vec();
            return self.dims_bits(&name, &dims, ew);
        }
        if self.is_associative_array(&name) {
            return Some(self.assoc_len(&name) as u64 * ew);
        }
        None
    }

    /// No associative array or collection of collections can be named by
    /// `e`: none in the design tables, no class property of that shape, and
    /// `e` does not end in a member some struct declares as a collection
    /// (`obj.st.aa` lives only in the object's own storage).
    fn no_dyn_aggregates(&self, e: &Expression) -> bool {
        if !self.module.associative_arrays.is_empty() || !self.module.coll_shapes.is_empty() {
            return false;
        }
        let names = self.class_member_names();
        if !names.assoc_props.is_empty() || !names.shaped_props.is_empty() {
            return false;
        }
        let mut base = e;
        while let ExprKind::Index { expr, .. } | ExprKind::Paren(expr) = &base.kind {
            base = expr;
        }
        let trailing = match &base.kind {
            ExprKind::MemberAccess(bx_member_access1) => { let member = &bx_member_access1.member; member.name.as_str() },
            ExprKind::Ident(h) if h.path.len() > 1 => {
                h.path.last().map_or("", |s| s.name.name.as_str())
            }
            _ => return true,
        };
        !self.struct_coll_member_possible(trailing)
    }

    /// The store of an associative array or a collection of collections
    /// that `e` names: a property of an object (`<handle>#m`) or a design
    /// variable.
    pub(super) fn dyn_aggregate_store(&mut self, e: &Expression) -> Option<String> {
        // §7.2: a collection member of an object's struct property
        // (`obj.st.aa`) is stored as `<handle>#st.aa`; the property arms
        // below would take `st` for the object.
        if let Some(n) = self.class_struct_coll_name(e)
            && (self.is_associative_array(&n) || self.root_coll_shape(&n).is_some())
        {
            return Some(n);
        }
        let prop = match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let n = h.path[0].name.name.as_str();
                let local = self.frame_declares(n);
                match self.this_stack.last().copied().flatten() {
                    Some(this) if !local && self.class_prop_declarer(this, n).is_some() => {
                        Some((this, n.to_string()))
                    }
                    _ => None,
                }
            }
            ExprKind::Ident(_) => self.class_prop_receiver(e),
            ExprKind::MemberAccess(_bx_member_access2) => self.class_prop_receiver(e),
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

    /// §11.4.14.1: a stream operand that is a whole associative array or
    /// collection of collections: its store and element width. `None` for
    /// any other operand, or a shape the element walk below does not cover.
    pub(super) fn dyn_stream_operand(&mut self, e: &Expression) -> Option<(String, u32)> {
        if self.no_dyn_aggregates(e) {
            return None;
        }
        let e = match &e.kind {
            ExprKind::Paren(i) => i.as_ref(),
            _ => e,
        };
        match &e.kind {
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| s.selects.is_empty()) => {}
            ExprKind::MemberAccess(_bx_member_access3) => {}
            _ => return None,
        }
        let name = self.dyn_aggregate_store(e)?;
        let ew = self
            .coll_elem_width(&name)
            .or_else(|| self.assoc_elem_width(&name))?
            .max(1);
        if let Some((shape, 0)) = self.coll_shape_at(&name) {
            // Rows of one dynamic, queue or associative level under fixed
            // dimensions.
            let dyn_levels = shape
                .dims
                .iter()
                .filter(|d| !matches!(d, Dim::Fixed(_)))
                .count();
            if dyn_levels != 1
                || shape.dims.iter().any(|d| matches!(d, Dim::Fixed(None)))
                || matches!(shape.dims.last(), Some(Dim::Fixed(_)))
            {
                return None;
            }
            return Some((name, ew));
        }
        self.is_associative_array(&name).then_some((name, ew))
    }

    /// The element stores of the dynamic aggregate `name` in stream order
    /// (§11.4.14.1): an associative array in index order, any other array
    /// in `foreach` order. An associative element is `(array, canonical
    /// key)`, any other `(element name, "")`.
    pub(super) fn dyn_stream_elems(&self, name: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        match self.coll_shape_at(name) {
            Some((shape, 0)) => {
                let dims = shape.dims.clone();
                self.dyn_stream_walk(name, &dims, &mut out);
            }
            _ => {
                for k in self.assoc_top_level_keys_shared(name).iter() {
                    out.push((name.to_string(), k.clone()));
                }
            }
        }
        out
    }

    fn dyn_stream_walk(&self, name: &str, dims: &[Dim], out: &mut Vec<(String, String)>) {
        let Some(d) = dims.first() else {
            out.push((name.to_string(), String::new()));
            return;
        };
        let rest = &dims[1..];
        match d {
            Dim::Fixed(Some((lo, hi))) => {
                for i in *lo..=*hi {
                    self.dyn_stream_walk(&format!("{name}[{i}]"), rest, out);
                }
            }
            Dim::Fixed(None) => {}
            Dim::Dyn | Dim::Queue => {
                for k in 0..self.get_queue_size(name) {
                    self.dyn_stream_walk(&format!("{name}[{k}]"), rest, out);
                }
            }
            Dim::Assoc(_) => {
                for k in self.assoc_top_level_keys_shared(name).iter() {
                    if rest.is_empty() {
                        out.push((name.to_string(), k.clone()));
                    } else {
                        self.dyn_stream_walk(&format!("{name}[{k}]"), rest, out);
                    }
                }
            }
        }
    }

    /// The value of one element `dyn_stream_elems` listed.
    pub(super) fn dyn_stream_read(&self, elem: &(String, String), ew: u32) -> Value {
        let v = if elem.1.is_empty() {
            self.get_signal_value_by_name(&elem.0)
        } else {
            self.assoc_get_by_canon(&elem.0, &elem.1)
        };
        v.unwrap_or_else(|| Value::zero(ew)).resize(ew)
    }

    /// §11.4.14.3, §11.4.14.4: unpack the top `avail` bits below `msb` of
    /// `stream` into the dynamic aggregate `name`, `ew` bits an element. An
    /// associative array takes its present entries in index order. Among
    /// rows that are queues or dynamic arrays, the first is resized to take
    /// what the fixed rows leave and every later one is left empty. Returns
    /// the bits taken.
    pub(super) fn dyn_stream_unpack(
        &mut self,
        name: &str,
        ew: u32,
        stream: &Value,
        msb: usize,
        avail: usize,
    ) -> usize {
        let ewu = ew as usize;
        // Resize the dynamic rows first: the first takes the bits the
        // fixed elements leave, the rest none.
        if let Some((shape, 0)) = self.coll_shape_at(name)
            && let Some(pos) = shape
                .dims
                .iter()
                .position(|d| matches!(d, Dim::Dyn | Dim::Queue))
        {
            let dims = shape.dims.clone();
            // The rows sit under the fixed levels before `pos`; a dynamic
            // outer level (`pos == 0`) is the one row.
            let mut rows = vec![name.to_string()];
            for d in &dims[..pos] {
                if let Dim::Fixed(Some((lo, hi))) = d {
                    rows = rows
                        .iter()
                        .flat_map(|r| (*lo..=*hi).map(move |i| format!("{r}[{i}]")))
                        .collect();
                }
            }
            let per_elem: usize = dims[pos + 1..]
                .iter()
                .map(|d| match d {
                    Dim::Fixed(Some((lo, hi))) => (hi - lo).unsigned_abs() as usize + 1,
                    _ => 1,
                })
                .product::<usize>()
                * ewu;
            let n = if per_elem == 0 { 0 } else { avail / per_elem };
            for (k, r) in rows.iter().enumerate() {
                self.set_queue_size(r, if k == 0 { n as u64 } else { 0 });
            }
        }
        let elems = self.dyn_stream_elems(name);
        let mut taken = 0usize;
        for elem in &elems {
            if taken + ewu > avail {
                break;
            }
            let hi = msb - taken - 1;
            let lo = msb - taken - ewu;
            let v = stream.range_select(hi, lo);
            if elem.1.is_empty() {
                self.set_signal_value_by_name(&elem.0, v);
            } else {
                self.assoc_set_by_canon(&elem.0, &elem.1, v);
            }
            taken += ewu;
        }
        taken
    }
}
