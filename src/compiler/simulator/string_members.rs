//! §6.16, §7.2: a `string` member of an unpacked struct keeps its whole
//! text wherever the struct lives.
//!
//! The dynamic type `string` has a 1024-bit placeholder width
//! (`resolve_type_width`), and the member cells of an unpacked struct are
//! sized by it. A store that fits a value to its cell must not cut a longer
//! text to that width when the cell is a `string` member. The elaborator flags
//! the member cells of the variables it allocates (`string_signals`), but a
//! cell made at run time — the member of a queue, dynamic or fixed array
//! element, of a class property, of a local or a formal — carries no flag, so
//! the stores ask the member's declared type through the name of the cell.

use super::*;

/// The placeholder width of a `string` cell (`resolve_type_width`).
pub(super) const STRING_CELL_WIDTH: u32 = 1024;

impl Simulator {
    /// Member names of the unpacked struct types of the design that some
    /// struct declares `string` (or an unpacked array of `string`), each
    /// with whether some other struct declares a member of that name with
    /// another type. Built once the types are known.
    pub(super) fn build_string_member_names(&self) -> HashMap<String, bool> {
        let mut kinds: HashMap<String, (bool, bool)> = HashMap::default();
        let mut work: Vec<DataType> = Vec::new();
        work.extend(self.module.typedef_types.values().cloned());
        work.extend(self.module.var_decl_types.values().cloned());
        for cd in self.module.classes.values() {
            work.extend(cd.property_types.values().cloned());
            work.extend(cd.typedef_targets.values().cloned());
        }
        for fd in self.module.functions.values() {
            work.push(fd.return_type.clone());
        }
        let mut seen: HashSet<String> = HashSet::default();
        let mut budget = 65536usize;
        while let Some(dt) = work.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(su) = self.unpacked_struct_of(&dt) else {
                continue;
            };
            // A struct type reached from many declarations is walked once.
            if !seen.insert(format!("{:?}", su.span)) {
                continue;
            }
            for m in &su.members {
                let is_str = self.typedef_chain_is_string(&m.data_type);
                for d in &m.declarators {
                    let e = kinds.entry(d.name.name.clone()).or_default();
                    if is_str {
                        e.0 = true;
                    } else {
                        e.1 = true;
                    }
                }
                work.push(m.data_type.clone());
            }
        }
        kinds
            .into_iter()
            .filter(|(_, (s, _))| *s)
            .map(|(n, (_, other))| (n, other))
            .collect()
    }

    /// The member a flattened cell name ends in (`name` of `q[0].name`,
    /// `names` of `<h>#v.names[1]`), or `None` for a name that selects no
    /// member.
    fn cell_member_name(cell: &str) -> Option<&str> {
        let bytes = cell.as_bytes();
        let mut end = bytes.len();
        // Peel trailing selects (an element of an array member).
        while end > 0 && bytes[end - 1] == b']' {
            let mut depth = 0usize;
            let mut i = end;
            loop {
                if i == 0 {
                    return None;
                }
                i -= 1;
                match bytes[i] {
                    b']' => depth += 1,
                    b'[' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            end = i;
        }
        let head = &cell[..end];
        let dot = head.rfind('.')?;
        let member = &head[dot + 1..];
        (!member.is_empty() && !member.contains(['[', ']', '#'])).then_some(member)
    }

    /// Whether the cell `cell` is a `string` member of an unpacked struct
    /// (or an element of a `string` array member), from its declared type.
    pub(super) fn member_cell_is_string(&self, cell: &str) -> bool {
        if self.string_member_names.is_empty() {
            return false;
        }
        if self.string_signals.contains(cell) {
            return true;
        }
        let Some(member) = Self::cell_member_name(cell) else {
            return false;
        };
        match self.string_member_names.get(member) {
            None => false,
            Some(false) => true,
            // Another struct declares the name with another type: only a
            // declaration that resolves through the path decides.
            Some(true) => self.flat_path_type_ref(cell).is_some_and(|dt| {
                matches!(
                    self.resolve_dt_ref(dt),
                    DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
                )
            }),
        }
    }

    /// §6.16: whether `base` of `base[i]` names a `string` member of an
    /// unpacked struct by a dotted path (`h.p.name`, `p.name` in a method of
    /// the class that holds `p`), so the select reads a character. The leaf
    /// name gates the declared-type walk.
    pub(super) fn string_member_char_base(&self, base: &Expression) -> bool {
        if self.string_member_names.is_empty() {
            return false;
        }
        let leaf = match &base.kind {
            ExprKind::MemberAccess(bx_member_access) => { let member = &bx_member_access.member; member.name.as_str() },
            ExprKind::Ident(h) if h.path.len() >= 2 => match h.path.last() {
                Some(s) if s.selects.is_empty() => s.name.name.as_str(),
                _ => return false,
            },
            _ => return false,
        };
        self.string_member_names.contains_key(leaf) && self.member_chain_is_string(base)
    }

    /// Whether storing `val` in the member cell `cell` of width `w` keeps the
    /// value whole: a text longer than the placeholder width of a `string`
    /// cell (§6.16), or any text over one a cell without a declared width
    /// holds. Every other value is fitted to the cell.
    #[inline]
    pub(super) fn member_text_overflows(&self, cell: &str, w: u32, val: &Value) -> bool {
        if val.is_real || self.string_member_names.is_empty() {
            return false;
        }
        if w == STRING_CELL_WIDTH {
            val.width > w && self.member_cell_is_string(cell)
        } else {
            val.width != w && self.member_cell_declared_string(cell)
        }
    }

    /// Whether the declaration of the member cell `cell` makes it a `string`.
    /// The cell of a struct in a class collection is as wide as its present
    /// text, so its width does not tell; a member name alone does not either,
    /// as a signal or a packed member can have the same one.
    fn member_cell_declared_string(&self, cell: &str) -> bool {
        if !Self::cell_member_name(cell).is_some_and(|m| self.string_member_names.contains_key(m)) {
            return false;
        }
        if let Some(dt) = self
            .coll_elem_leaf_decl(cell)
            .or_else(|| self.flat_path_type_ref(cell))
        {
            return self.typedef_chain_is_string(dt);
        }
        // §8.25: an element typed by a type parameter has the struct the
        // object binds to it.
        cell.find("].").is_some_and(|close| {
            let coll = cell[..close].split('[').next().unwrap_or(cell);
            self.queue_elem_struct_cow(coll)
                .is_some_and(|su| self.struct_leaf_is_string(&su, &cell[close + 1..]))
        })
    }

    /// §6.16, §10.4.2: whether a non-blocking write of `val` to `lv`, sized
    /// `w`, targets a `string` member of an unpacked struct or an element of
    /// a `string` array member, so the queued text keeps its own length.
    pub(super) fn nba_member_text_kept(&mut self, lv: &Expression, w: u32, val: &Value) -> bool {
        if val.is_real || val.width == w || self.string_member_names.is_empty() {
            return false;
        }
        let mut root = lv;
        while let ExprKind::Index { expr, .. } = &root.kind {
            root = expr;
        }
        let member = match &root.kind {
            ExprKind::MemberAccess(m) => m.member.name.as_str(),
            ExprKind::Ident(h) if h.path.len() >= 2 => match h.path.last() {
                Some(seg) => seg.name.name.as_str(),
                None => return false,
            },
            _ => return false,
        };
        self.string_member_names.contains_key(member) && self.lvalue_is_string_target(lv)
    }

    /// §6.16, §10.4.2: whether the target `lv` of a non-blocking write is a
    /// `string` member of an unpacked struct (`v.name`, `h.one.name`), whose
    /// queued value must keep a text longer than the placeholder width.
    pub(super) fn lvalue_member_is_string(&mut self, lv: &Expression) -> bool {
        if self.string_member_names.is_empty() {
            return false;
        }
        let member = match &lv.kind {
            ExprKind::MemberAccess(bx_member_access1) => { let member = &bx_member_access1.member; member.name.as_str() },
            ExprKind::Ident(h) if h.path.len() >= 2 => match h.path.last() {
                Some(seg) if seg.selects.is_empty() => seg.name.name.as_str(),
                _ => return false,
            },
            _ => return false,
        };
        match self.string_member_names.get(member) {
            None => false,
            Some(false) => true,
            Some(true) => self
                .flat_member_name(lv)
                .is_some_and(|n| self.member_cell_is_string(&n)),
        }
    }

    /// `val` fitted to the member cell `cell` of width `w` as an assignment
    /// fits it, except that a `string` member keeps a longer text whole.
    #[inline]
    pub(super) fn fit_member_cell(&self, cell: &str, w: u32, val: &Value) -> Value {
        if self.member_text_overflows(cell, w, val) {
            val.clone()
        } else {
            val.resize_for_assign(w)
        }
    }

    /// Whether the leaf `tail` of `su` (`.name`, `.inner.name`, `.names[1]`,
    /// as `struct_leaf_layout` spells a key after its base) is a `string`.
    pub(super) fn struct_leaf_is_string(
        &self,
        su: &crate::ast::types::StructUnionType,
        tail: &str,
    ) -> bool {
        let Some(rest) = tail.strip_prefix('.') else {
            return false;
        };
        let mut cur = su.clone();
        let mut segs = rest.split('.').peekable();
        while let Some(seg) = segs.next() {
            let name = seg.split('[').next().unwrap_or(seg);
            let Some(m) = cur
                .members
                .iter()
                .find(|m| m.declarators.iter().any(|d| d.name.name == name))
            else {
                return false;
            };
            if segs.peek().is_none() {
                return matches!(
                    self.resolve_dt_ref(&m.data_type),
                    DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
                );
            }
            match self.unpacked_struct_of(&m.data_type) {
                Some(inner) => cur = inner,
                None => return false,
            }
        }
        false
    }

    /// The positions in `fields` (a `struct_leaf_layout` of `su` under a base
    /// of `base_len` bytes: ascending offsets) of the `string` leaves, the
    /// order of a by-value struct's text tail (see
    /// [`append_struct_string_tail`]).
    pub(super) fn struct_string_leaf_positions(
        &self,
        su: &crate::ast::types::StructUnionType,
        fields: &[(String, u32, u32, bool)],
        base_len: usize,
    ) -> Vec<usize> {
        fields
            .iter()
            .enumerate()
            .filter(|(_, (k, _, w, real))| {
                *w == STRING_CELL_WIDTH
                    && !*real
                    && k.get(base_len..)
                        .is_some_and(|t| self.struct_leaf_is_string(su, t))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// §6.16, §7.2: a struct that travels by value is one packed value with
    /// every leaf at its cell width, which has no room for a `string` member
    /// longer than its placeholder. Such texts ride in a tail after the
    /// fixed layout of `total` bits: for each string leaf in layout order
    /// (`positions` into the layout), a 32-bit character count (0 when the
    /// text fits its cell) and then that many characters. `overflow` holds
    /// the longer texts by layout position. A value with no longer text is
    /// returned as it was, exactly `total` bits wide, so a producer or a
    /// consumer that knows nothing of the tail sees what it always saw.
    pub(super) fn append_struct_string_tail(
        packed: Value,
        total: u32,
        positions: &[usize],
        overflow: &[(usize, Value)],
    ) -> Value {
        let texts: Vec<Option<&Value>> = positions
            .iter()
            .map(|p| overflow.iter().find(|(i, _)| i == p).map(|(_, v)| v))
            .collect();
        if texts.iter().all(Option::is_none) {
            return packed;
        }
        let extra: u32 = texts
            .iter()
            .map(|t| 32 + t.map_or(0, |v| v.width.div_ceil(8) * 8))
            .sum();
        let mut out = Value::zero(total + extra);
        out.copy_bits_from(0, &packed, 0, total.min(packed.width) as usize);
        let mut at = total;
        for t in texts {
            let chars = t.map_or(0, |v| v.width.div_ceil(8));
            out.copy_bits_from(at as usize, &Value::from_u64(chars as u64, 32), 0, 32);
            at += 32;
            if let Some(v) = t {
                out.copy_bits_from(at as usize, v, 0, v.width as usize);
                at += chars * 8;
            }
        }
        out
    }

    /// The texts a by-value struct `v` carries past its fixed layout of
    /// `total` bits, one per string leaf of `positions` (`None` when that
    /// leaf fits its cell): the inverse of [`append_struct_string_tail`].
    /// Empty when `v` has no tail.
    pub(super) fn struct_string_tail(v: &Value, total: u32, n: usize) -> Vec<Option<Value>> {
        if v.width <= total || n == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(n);
        let mut at = total;
        for _ in 0..n {
            if at + 32 > v.width {
                return Vec::new();
            }
            let mut c = Value::zero(32);
            c.copy_bits_from(0, v, at as usize, 32);
            at += 32;
            let chars = c.to_u64().unwrap_or(0) as u32;
            if chars == 0 {
                out.push(None);
                continue;
            }
            let w = chars * 8;
            if at + w > v.width {
                return Vec::new();
            }
            let mut t = Value::zero(w);
            t.copy_bits_from(0, v, at as usize, w as usize);
            at += w;
            out.push(Some(t));
        }
        out
    }

    /// The longer `string` texts a by-value struct `v` of `su` carries in its
    /// tail, by position in `fields` (its `struct_leaf_layout` under a base
    /// of `base_len` bytes). Empty for a value without a tail.
    pub(super) fn struct_value_texts(
        &self,
        su: &crate::ast::types::StructUnionType,
        fields: &[(String, u32, u32, bool)],
        base_len: usize,
        v: &Value,
    ) -> Vec<(usize, Value)> {
        let total = fields.iter().map(|(_, o, w, _)| o + w).max().unwrap_or(0);
        if v.width <= total || v.is_real {
            return Vec::new();
        }
        let pos = self.struct_string_leaf_positions(su, fields, base_len);
        let texts = Self::struct_string_tail(v, total, pos.len());
        pos.into_iter()
            .zip(texts)
            .filter_map(|(p, t)| Some((p, t?)))
            .collect()
    }
}
