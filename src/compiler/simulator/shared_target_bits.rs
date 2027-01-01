//! §6.6.1: continuous assignments that drive the same bits of a signal and
//! that elaboration has not resolved into one driver.
//!
//! Elaboration resolves overlapping drivers of a whole net, of a bit- or
//! part-select of a vector and of a member of a packed struct. Drivers of a
//! select inside one of these (`w[3].f`, `s.m[1]`), of an element of a net with
//! several packed dimensions, or of an unpacked array or its elements reach the
//! simulator as separate assignments, and the one that runs last wins. The
//! order comes from sorting all combinational code by what it reads and writes,
//! which depends on what is compiled. So a design with such drivers leaves out
//! the lowerings that would change it
//! (`BytecodeCompiler::unresolved_drivers`), until elaboration resolves them
//! too.
//!
//! An overlap that is missed can change values, one that is not there only
//! costs speed. So when `count_unresolved_drivers` returns 0, no two continuous
//! assignments, port connections and gates included, drive the same bit of a
//! signal of which one of them selects a part as above. An assignment counts
//! for more than it drives where its bits are not known exactly:
//!
//! - An index that is not constant here, such as a member of an element of a
//!   parameter array, or that is outside the declared range: the assignment
//!   counts as driving all that the select is taken from.
//! - A slice of an unpacked array (`z[1:2]`): as driving the whole array.
//! - A part of a member whose place or ranges `member_part_bits` does not find:
//!   as driving the whole member, element or signal.
//! - A target for which no signal is found, a streaming concatenation, and a
//!   whole unpacked structure that is not compiled into stores to its members:
//!   as sharing bits with another driver.

use super::*;
use crate::compiler::elaborate::{
    ContinuousAssignment, FullContinuousAssignment, PendingContAssign,
};

/// By signal, the bit ranges `(high, low)` that drivers write.
type DrivenRanges = HashMap<usize, Vec<(u32, u32)>>;

impl Simulator {
    /// Whether elaboration leaves overlapping drivers of `target` unresolved
    /// (see the module comment). For a concatenation, whether it does so for
    /// any part.
    fn is_nested_select_target(&self, target: &Expression) -> bool {
        let whole = |e: &Expression| matches!(&e.kind, ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()));
        let nested_select = |base: &Expression| match &base.kind {
            ExprKind::Ident(h) if whole(base) => {
                let name = Self::flat_ident_name(h, &self.module);
                let dims = self.module.packed_full_dims.get(name.as_ref());
                dims.is_some_and(|d| d.len() > 1) || self.array_cells(&name).is_some()
            }
            _ => true,
        };
        match &target.kind {
            ExprKind::Paren(inner) => self.is_nested_select_target(inner),
            ExprKind::Concatenation(parts) => {
                parts.iter().any(|part| self.is_nested_select_target(part))
            }
            ExprKind::MemberAccess(m) => !whole(&m.expr),
            ExprKind::Index { expr, .. } => nested_select(expr),
            ExprKind::RangeSelect(r) => nested_select(&r.expr),
            ExprKind::Ident(_) => !whole(target),
            // A streaming concatenation.
            _ => true,
        }
    }

    /// Whether an assignment to `target` can drive a signal of `ranges`: true
    /// also when the signal is not found under the target's own name, and has
    /// to be looked up in a scope.
    fn may_drive(&self, target: &Expression, ranges: &DrivenRanges) -> bool {
        let base = match &target.kind {
            ExprKind::Ident(h) => {
                let name = Self::flat_ident_name(h, &self.module);
                // `s.f` is a member of the signal `s`, unless it is a signal.
                let cells = std::iter::once(name.len())
                    .chain(name.rmatch_indices('.').map(|(end, _)| end))
                    .find_map(|end| Some((&name[..end], self.cells_named(&name[..end])?)));
                return cells.is_none_or(|(name, cells)| {
                    self.holds_members(name) || Self::holds_any(ranges, &cells)
                });
            }
            ExprKind::Concatenation(parts) => {
                return parts.iter().any(|part| self.may_drive(part, ranges));
            }
            ExprKind::Paren(inner) => inner,
            ExprKind::MemberAccess(m) => &m.expr,
            ExprKind::Index { expr, .. } => expr,
            ExprKind::RangeSelect(r) => &r.expr,
            _ => return true,
        };
        self.may_drive(base, ranges)
    }

    /// Whether `name`, or the array that it is an element of, is an unpacked
    /// structure or an array of them: each member is a signal of its own, and
    /// the signal called `name` holds nothing.
    fn holds_members(&self, name: &str) -> bool {
        let mut array = name;
        while let Some(index) = array.strip_suffix(']').and_then(|name| name.rfind('[')) {
            array = &array[..index];
        }
        [name, array].into_iter().any(|name| {
            let first = self.cells_named(name).map(|cells| cells.start);
            first.is_some_and(|id| self.unpacked_struct_leaves.contains_key(&id))
        })
    }

    /// Whether `ranges` has an entry for one of the signals `cells`.
    fn holds_any(ranges: &DrivenRanges, cells: &std::ops::Range<usize>) -> bool {
        if cells.len() <= ranges.len() {
            cells.clone().any(|id| ranges.contains_key(&id))
        } else {
            ranges.keys().any(|id| cells.contains(id))
        }
    }

    /// All bits of the signal `id`, as `(signal, high, low)`. The elements of a
    /// large memory (`is_packed_id`) are not in the table of widths.
    fn all_bits(&self, id: usize) -> (usize, u32, u32) {
        let width = self.signal_widths.get(id);
        (id, width.map_or(u32::MAX, |w| w.saturating_sub(1)), 0)
    }

    /// The bits `(signal, high, low)` that `target` selects by constant indices
    /// (`hit[2][0]`, `hit[1 + Cfg.N]`) from a whole packed signal, from an
    /// unpacked array of them, whose elements are signals of their own, or
    /// from a member (`w[3].f[7:4]`). None for any other target, and when an
    /// index is outside the range.
    fn packed_index_bits(
        &self,
        target: &Expression,
        scope: Option<&str>,
    ) -> Option<(usize, u32, u32)> {
        // The last select in the source is the first here.
        let mut selects = Vec::new();
        let mut base = target;
        let hier = loop {
            let inner = match &base.kind {
                ExprKind::Index { expr, .. } => expr,
                ExprKind::RangeSelect(r) => &r.expr,
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => break h,
                ExprKind::MemberAccess(_) if !selects.is_empty() => {
                    return self.member_part_bits(base, &selects, scope);
                }
                _ => return None,
            };
            selects.push(base);
            base = inner;
        };
        let name = Self::flat_ident_name(hier, &self.module);
        let scoped = scope.map(|s| format!("{s}.{name}"));
        let unpacked_dims = |n: &str| {
            if self.array_first_id.contains_key(n) {
                Some(1)
            } else if let Some((_, shape)) = self.array_nd_first_id.get(n) {
                Some(shape.len())
            } else {
                self.signal_name_to_id.contains_key(n).then_some(0)
            }
        };
        let (name, unpacked) = [scoped.as_deref(), Some(name.as_ref())]
            .into_iter()
            .flatten()
            .find_map(|n| Some((n, unpacked_dims(n)?)))?;
        if self.holds_members(name) {
            return None;
        }
        let compiler = self.cont_assign_compiler(scope.map(str::to_string));
        let label = |index: &Expression| compiler.const_elem_label(index);
        let (packed, unpacked) = selects.split_at(selects.len().checked_sub(unpacked)?);
        let element = unpacked.iter().rev().map(|select| match &select.kind {
            ExprKind::Index { index, .. } => label(index),
            _ => None,
        });
        let id = self.elem_cell(name, &element.collect::<Option<Vec<_>>>()?)?;
        if packed.is_empty() || is_packed_id(id) {
            return Some(self.all_bits(id));
        }
        let width = self.signal_widths[id];
        let dims = self.module.packed_full_dims.get(name)?;
        let (low, width, ..) = Self::member_select_slice(dims, width, packed, label)?;
        Some((id, low + width - 1, low))
    }

    /// The bits that a compiled assignment to `target` writes
    /// (`BytecodeCompiler::stored_bits`). None also when it writes none, or the
    /// signal that has the name of an unpacked array and holds nothing.
    fn stored_bits(
        &self,
        target: &Expression,
        scope: Option<&str>,
    ) -> Option<Vec<(usize, u32, u32)>> {
        let bits = self
            .cont_assign_compiler(scope.map(str::to_string))
            .stored_bits(target)?;
        let names_array = |&(id, ..): &(usize, u32, u32)| {
            let name = self.name_opt(id);
            name.is_some_and(|name| self.array_cells(name).is_some())
        };
        (!bits.is_empty() && !bits.iter().any(names_array)).then_some(bits)
    }

    /// The bits `(signal, high, low)` that `selects`, the last one in the
    /// source first, select from `member` of a structure. None when the
    /// member's place or its ranges are unknown, and when an index is not
    /// constant or outside the range.
    fn member_part_bits(
        &self,
        member: &Expression,
        selects: &[&Expression],
        scope: Option<&str>,
    ) -> Option<(usize, u32, u32)> {
        let types = self.cont_assign_compiler(scope.map(str::to_string));
        let dims = types
            .member_chain_dims(member)
            .or_else(|| types.member_chain_struct_elem_dims(member))?;
        let &[(id, high, low)] = self.stored_bits(member, scope)?.as_slice() else {
            return None;
        };
        let label = |index: &Expression| types.const_elem_label(index);
        let (offset, width, ..) = Self::member_select_slice(&dims, high - low + 1, selects, label)?;
        Some((id, low + offset + width - 1, low + offset))
    }

    /// `target` with the path to its signal written as one name. In
    /// `bus[2].data[3:0]`, where `bus` is an array of interfaces, the bits are
    /// those of the signal `bus[2].data`; `bus` can be a signal too, but one
    /// that holds nothing. The path is looked up in `scope` first, and may
    /// start with the name of the top module (`$root.top.u.w`). None when the
    /// first name of the target is that of its signal, and when no part of the
    /// target names one.
    fn with_signal_name(&self, target: &Expression, scope: Option<&str>) -> Option<Expression> {
        // The selects and members after the first name, outermost first.
        let mut steps = Vec::new();
        let mut base = target;
        let first = loop {
            let inner = match &base.kind {
                ExprKind::Ident(h) => break Self::flat_ident_name(h, &self.module),
                ExprKind::MemberAccess(m) => &m.expr,
                ExprKind::Index { expr, .. } => expr,
                ExprKind::RangeSelect(r) => &r.expr,
                _ => return None,
            };
            steps.push(base);
            base = inner;
        };
        let scoped = scope.map(|s| format!("{s}.{first}"));
        let below_top = first.strip_prefix(self.module.name.as_str());
        let below_top = below_top.and_then(|name| name.strip_prefix('.'));
        let names_signal = |name: &str| self.cells_named(name).is_some();
        let known = names_signal(&first) || scoped.as_deref().is_some_and(names_signal);
        // The longest path that names a signal and the number of steps in it.
        // After a name that is a signal itself, only a member can lead to
        // another one: an index selects from it.
        let longest = |start: &str| {
            let mut name = start.to_string();
            let mut found = (!known && names_signal(start)).then(|| (name.clone(), 0));
            for (i, step) in steps.iter().rev().enumerate() {
                let is_member = match &step.kind {
                    ExprKind::MemberAccess(m) => {
                        name = format!("{name}.{}", m.member.name);
                        true
                    }
                    ExprKind::Index { index, .. } => {
                        let params = Some(&self.module.parameters);
                        let Some(index) =
                            super::elaborate::const_eval_i64_with_params(index, params)
                        else {
                            break;
                        };
                        name = Self::elem_name(&name, &[index]);
                        false
                    }
                    _ => break,
                };
                if (is_member || (!known && found.is_none())) && names_signal(&name) {
                    found = Some((name.clone(), i + 1));
                }
            }
            found
        };
        let starts = [scoped.as_deref(), Some(first.as_ref()), below_top];
        let (name, used) = starts.into_iter().flatten().find_map(longest)?;
        let signal = Self::flat_name_ident(name, base.span);
        let rest = steps.iter().rev().skip(used);
        Some(rest.fold(signal, |inner, step| {
            let mut step = (*step).clone();
            match &mut step.kind {
                ExprKind::MemberAccess(m) => *m.expr = inner,
                ExprKind::Index { expr, .. } => **expr = inner,
                ExprKind::RangeSelect(r) => *r.expr = inner,
                _ => unreachable!("collected above"),
            }
            step
        }))
    }

    /// The bits that a continuous assignment to `target`, whose names are
    /// looked up in `scope` first, drives, as `(signal, high, low)`. A select
    /// whose bits are not known before the run counts as all it selects from.
    /// None when no signal is found for `target`, or for a part of it, and for
    /// a whole unpacked structure whose members are not found.
    fn driven_bits(
        &self,
        target: &Expression,
        scope: Option<&str>,
    ) -> Option<Vec<(usize, u32, u32)>> {
        let base = match &target.kind {
            ExprKind::Concatenation(parts) => {
                let parts = parts.iter().map(|part| self.driven_bits(part, scope));
                return Some(parts.collect::<Option<Vec<_>>>()?.concat());
            }
            ExprKind::Ident(_) => None,
            ExprKind::Paren(inner) => return self.driven_bits(inner, scope),
            ExprKind::MemberAccess(m) => Some(&m.expr),
            ExprKind::Index { expr, .. } => Some(expr),
            ExprKind::RangeSelect(r) => Some(&r.expr),
            _ => return None,
        };
        if let Some(target) = self.with_signal_name(target, scope) {
            return self.driven_bits(&target, None);
        }
        if let Some(bits) = self.stored_bits(target, scope) {
            return Some(bits);
        }
        if let Some(bits) = self.packed_index_bits(target, scope) {
            return Some(vec![bits]);
        }
        if let Some(base) = base {
            return self.driven_bits(base, scope);
        }
        let mut names = HashSet::default();
        Self::collect_lhs_writes(target, &self.module, &mut names);
        let cells = names.iter().map(|name| {
            let scoped = scope.map(|s| format!("{s}.{name}"));
            [scoped.as_deref(), Some(name.as_str())]
                .into_iter()
                .flatten()
                .find_map(|n| Some((self.cells_named(n)?, self.holds_members(n))))
                .and_then(|(cells, holds_members)| (!holds_members).then_some(cells))
        });
        let cells = cells.collect::<Option<Vec<_>>>()?;
        Some(
            cells
                .into_iter()
                .flatten()
                .map(|id| self.all_bits(id))
                .collect(),
        )
    }

    /// The signals of the elements of the unpacked array `name`. None when it
    /// is no unpacked array.
    fn array_cells(&self, name: &str) -> Option<std::ops::Range<usize>> {
        let count = |&(low, high): &(i64, i64)| high.abs_diff(low) as usize + 1;
        if let Some(&(first, low, high)) = self.array_first_id.get(name) {
            return Some(first..first + count(&(low, high)));
        }
        let (first, shape) = self.array_nd_first_id.get(name)?;
        Some(*first..first + shape.iter().map(count).product::<usize>())
    }

    /// The signals that `name` stands for: one, or those of the elements of an
    /// unpacked array, whose own name is a signal that holds nothing. None
    /// when it names neither.
    fn cells_named(&self, name: &str) -> Option<std::ops::Range<usize>> {
        self.array_cells(name)
            .or_else(|| self.elem_cell(name, &[]).map(|id| id..id + 1))
    }

    /// `driven_bits` of `ca`, in the scope its names belong to: None when no
    /// signal is found for its target. Empty for a port connection whose two
    /// sides are one signal, or one element of an unpacked array
    /// (`collapse_array_port_nets`): it drives nothing.
    fn cont_assign_bits(&self, ca: &FullContinuousAssignment) -> Option<Vec<(usize, u32, u32)>> {
        let signal = |e: &Expression| match &e.kind {
            ExprKind::Ident(h) => {
                let name = Self::flat_ident_name(h, &self.module);
                self.signal_name_to_id.get(name.as_ref()).copied()
            }
            _ => {
                let (array, index) = Self::const_elem_ref(e, &self.module)?;
                self.elem_cell(&array, &index)
            }
        };
        let target = signal(&ca.lhs);
        if target.is_some() && target == signal(&ca.rhs) {
            return Some(Vec::new());
        }
        let scope = if ca.rhs_parent_scoped || self.names_top_level_signal(&ca.lhs) {
            None
        } else {
            // As `build_comb_entries` finds it.
            self.infer_contassign_scope_hint(&ca.lhs, &ca.rhs)
                .or_else(|| {
                    let (mut writes, mut reads) = (HashSet::default(), HashSet::default());
                    Self::collect_lhs_writes(&ca.lhs, &self.module, &mut writes);
                    Self::collect_expr_reads(&ca.rhs, &self.module, &mut reads);
                    self.infer_scope_from_rw_sets(&writes, &reads)
                })
        };
        self.driven_bits(&ca.lhs, scope.as_deref())
    }

    /// The signals of the elements of the unpacked array that `ca` assigns as a
    /// whole. None for any other target, and for an array assigned to itself.
    fn whole_array(&self, ca: &FullContinuousAssignment) -> Option<std::ops::Range<usize>> {
        let array = |e: &Expression| match &e.kind {
            ExprKind::Ident(h) => self.array_cells(&Self::flat_ident_name(h, &self.module)),
            _ => None,
        };
        array(&ca.lhs).filter(|cells| array(&ca.rhs).as_ref() != Some(cells))
    }

    /// How many drivers among the continuous assignments `cas` and `pending`
    /// share bits with another one and stay unresolved (see the module
    /// comment). 0, after one look at each target, for a design in which none
    /// drives a nested select.
    pub(super) fn count_unresolved_drivers(
        &self,
        cas: &[ContinuousAssignment],
        pending: &[PendingContAssign],
    ) -> usize {
        let mut ranges = DrivenRanges::default();
        // How many assignments drive a whole unpacked array, by the signal of
        // its first element: two of them share all bits.
        let mut whole_arrays: HashMap<usize, usize> = HashMap::default();
        let mut others: Vec<FullContinuousAssignment> = Vec::new();
        // Targets for which no signal is found: any other driver can share bits
        // with them.
        let mut unknown: Vec<Expression> = Vec::new();
        // The nested selects first: they give the signals to look for.
        for ca in cas {
            let array = match ca {
                ContinuousAssignment::PlainLink { lhs, rhs, .. } if lhs != rhs => {
                    self.array_cells(lhs.as_str())
                }
                ContinuousAssignment::PlainLink { .. } => None,
                ContinuousAssignment::Full(f) if self.is_nested_select_target(&f.lhs) => {
                    match self.cont_assign_bits(f) {
                        Some(bits) => {
                            for (id, hi, lo) in bits {
                                ranges.entry(id).or_default().push((hi, lo));
                            }
                        }
                        None => unknown.push(f.lhs.clone()),
                    }
                    None
                }
                ContinuousAssignment::Full(f) => self.whole_array(f),
            };
            if let Some(cells) = array {
                *whole_arrays.entry(cells.start).or_default() += 1;
            }
        }
        // A plain name stands for a select only if it is a port, and a select
        // is connected to it, and for an array only if one ends in this name.
        let array_names: HashSet<&str> = self
            .array_first_id
            .keys()
            .chain(self.array_nd_first_id.keys())
            .map(|name| name.rsplit('.').next().unwrap_or(name))
            .collect();
        let plain_signal = |p: &PendingContAssign| {
            matches!(&p.lhs_source.kind, ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !p.ctx.port_map.contains_key(&h.path[0].name.name)
                    && !array_names.contains(h.path[0].name.name.as_str()))
        };
        let mut nested = vec![false; pending.len()];
        for (p, nested) in pending.iter().zip(&mut nested) {
            if plain_signal(p) {
                continue;
            }
            let ca = p.materialize_ref(&self.module.parameters).into_full();
            *nested = self.is_nested_select_target(&ca.lhs);
            if *nested {
                match self.cont_assign_bits(&ca) {
                    Some(bits) => {
                        for (id, hi, lo) in bits {
                            ranges.entry(id).or_default().push((hi, lo));
                        }
                    }
                    None => unknown.push(ca.lhs),
                }
            } else if let Some(cells) = self.whole_array(&ca) {
                *whole_arrays.entry(cells.start).or_default() += 1;
            }
        }
        let of_whole_arrays: usize = whole_arrays.values().filter(|&&n| n > 1).sum();
        if ranges.is_empty() {
            return of_whole_arrays + unknown.len();
        }
        // Then the other drivers of these signals.
        for ca in cas {
            let may_drive = match ca {
                ContinuousAssignment::PlainLink { lhs, .. } => {
                    self.cells_named(lhs.as_str()).is_none_or(|cells| {
                        self.holds_members(lhs.as_str()) || Self::holds_any(&ranges, &cells)
                    })
                }
                ContinuousAssignment::Full(f) => {
                    !self.is_nested_select_target(&f.lhs) && self.may_drive(&f.lhs, &ranges)
                }
            };
            if may_drive {
                others.push(ca.clone().into_full());
            }
        }
        for (p, _) in pending.iter().zip(&nested).filter(|(_, nested)| !**nested) {
            if self.may_drive(&p.materialize_lhs(), &ranges) {
                others.push(p.materialize_ref(&self.module.parameters).into_full());
            }
        }
        for ca in others {
            let Some(bits) = self.cont_assign_bits(&ca) else {
                unknown.push(ca.lhs);
                continue;
            };
            for (id, hi, lo) in bits {
                if let Some(ranges) = ranges.get_mut(&id) {
                    ranges.push((hi, lo));
                }
            }
        }
        let shared = |of_signal: &mut Vec<(u32, u32)>| {
            of_signal.sort_unstable_by_key(|&(_, lo)| lo);
            // The highest bit of the ranges seen so far.
            let mut top = None;
            let mut count = 0;
            for (i, &(hi, lo)) in of_signal.iter().enumerate() {
                let with_earlier = top.is_some_and(|top| lo <= top);
                let with_later = of_signal.get(i + 1).is_some_and(|&(_, next)| next <= hi);
                count += usize::from(with_earlier || with_later);
                top = top.max(Some(hi));
            }
            count
        };
        let mut counts: Vec<(usize, usize)> = ranges
            .iter_mut()
            .map(|(&id, of_signal)| (shared(of_signal), id))
            .filter(|&(count, _)| count > 0)
            .collect();
        if std::env::var_os("XEZIM_COMPILE_FAIL_STATS").is_some() {
            counts.sort_unstable_by(|a, b| b.cmp(a));
            for &(count, id) in counts.iter().take(5) {
                let name = self.name_for_id(id);
                eprintln!("[COMPILE_FAIL_SAMPLE] {count} drivers share bits of {name}");
            }
            for target in unknown.iter().take(5) {
                let target = self.expr_snippet_in(target, None);
                eprintln!("[COMPILE_FAIL_SAMPLE] no signal found for the target {target}");
            }
        }
        unknown.len() + of_whole_arrays + counts.iter().map(|&(count, _)| count).sum::<usize>()
    }
}
