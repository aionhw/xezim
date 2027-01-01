//! Simulator inspection.

use super::*;

impl Simulator {
    /// Work counters for performance REGRESSION testing.
    ///
    /// `(comb entry evaluations, bytecode instructions executed)`. Both are
    /// deterministic for a given design and run length, which is what makes
    /// them testable — wall-clock is not. A change that makes the simulator
    /// do more work to reach the same answer (a broken dirty-set, a
    /// re-introduced dead instruction, a lost fusion) moves these even when
    /// every functional test still passes.
    pub fn work_counters(&self) -> (u64, u64) {
        (self.entry_evals, self.prof_insns_executed)
    }

    /// Work counters for expression-backed procedural assignments:
    /// `(RHS evaluations, clean dependency checks skipped)`.
    pub fn active_force_work_counters(&self) -> (u64, u64) {
        (self.active_force_evals, self.active_force_skips)
    }

    /// Deterministic aggregate work: (specialized declarations resolved,
    /// root packed layouts built). Repeated member accesses reuse both.
    pub fn aggregate_type_work_counters(&self) -> (u64, u64) {
        (self.aggregate_type_work[0].get(), self.aggregate_type_work[1].get())
    }

    /// Deterministic specialization-caching work counters:
    /// (runtime lexer/parser calls in `fold_const_spec_text`,
    ///  uncached `canonicalize_spec_sig` calls,
    ///  design-wide `handle_member_types` clones).
    pub fn spec_opt_work_counters(&self) -> (u64, u64, u64) {
        (
            self.spec_opt_work[0].get(),
            self.spec_opt_work[1].get(),
            self.spec_opt_work[2].get(),
        )
    }

    /// Deterministic §23.10 work: the parameter-table rows read or copied to
    /// size declarations in their instance scopes.
    pub fn decl_param_rows(&self) -> u64 {
        self.decl_param_rows.get()
    }

    /// Deterministic §10.3 work: the reads visited to defer the continuous
    /// assignments a process's blocking writes trigger.
    pub fn deferred_read_visits(&self) -> u64 {
        self.deferred_read_visits
    }

    /// Deterministic §7.6 work: the elements whole-collection copies moved one
    /// by one, each by its name.
    pub fn coll_elem_copies(&self) -> u64 {
        self.coll_elem_copies
    }

    /// Deterministic §4.4 work: the hashes of the whole simulation state taken
    /// to tell a cycling cascade or process from one that makes progress.
    pub fn state_hashes(&self) -> u64 {
        self.state_hashes.get()
    }

    /// Deterministic §8.4 work: the receivers of a member select evaluated in
    /// full to find out whether they hold a class handle.
    pub fn member_receiver_reads(&self) -> u64 {
        self.member_receiver_reads
    }

    /// Deterministic §23.9 work: the design-wide signals compared to find a
    /// bare name by its last segment.
    pub fn leaf_name_candidates(&self) -> u64 {
        self.leaf_name_candidates.get()
    }

    /// Deterministic §6.21 work: the names process loops have asked about as
    /// static variables of their blocks (`load_static_cells`).
    pub fn process_loop_cell_lookups(&self) -> u64 {
        self.process_loop_cell_lookups.get()
    }

    /// Deterministic §8.25 work (#1734): total parameter-table rows cloned by
    /// whole-table copies of `self.module.parameters`.
    pub fn param_table_rows_copied(&self) -> u64 {
        self.param_table_rows_copied.get()
    }

    /// The `name.member` keys the packed element-width and dimension tables
    /// hold under `name`, sorted: what a local's or formal's struct members
    /// left registered there (§6.21, §13.5).
    pub fn packed_member_meta_keys(&self, name: &str) -> Vec<String> {
        let pfx = format!("{name}.");
        let mut keys: Vec<String> = (self.module.packed_signal_elem_widths.keys())
            .chain(self.module.packed_full_dims.keys())
            .filter(|k| k.starts_with(&pfx))
            .cloned()
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// Clone `self.module.parameters` while recording the table size in
    /// [`Self::param_table_rows_copied`].
    pub(super) fn copy_param_table(&self) -> HashMap<String, Value> {
        self.param_table_rows_copied.set(
            self.param_table_rows_copied
                .get()
                .saturating_add(self.module.parameters.len() as u64),
        );
        self.module.parameters.clone()
    }

    pub fn get_signal(&self, name: &str) -> Option<&Value> {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return Some(&self.signal_table[id]);
        }
        if self.has_any_assoc_tables()
            && name.ends_with(']')
            && let Some((base, rest)) = name.rsplit_once('[')
            && let Some(table) = self.assoc_table(base)
        {
            let canon = &rest[..rest.len() - 1];
            if let Some((_, super::assoc_store::AssocEntry::Scalar(v))) = table
                .entries
                .iter()
                .find(|(k, _)| k.to_canon_string() == canon)
            {
                return Some(v);
            }
        }
        self.sig_get(name)
    }

    /// Read a signal or unpacked array cell by name, returning an owned `Value`
    /// so `PackedMem` cells and unmaterialized array elements work uniformly.
    pub fn get_signal_value(&self, name: &str) -> Option<Value> {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return Some(if packed_mem::is_packed_id(id) {
                self.packed.read(id)
            } else {
                self.signal_table[id].clone()
            });
        }
        if let Some(id) = signal_map::resolve_array_elem_id(name, &self.array_first_id)
            .or_else(|| signal_map::resolve_nd_array_elem_id(name, &self.array_nd_first_id))
        {
            return Some(if packed_mem::is_packed_id(id) {
                self.packed.read(id)
            } else {
                self.signal_table[id].clone()
            });
        }
        if self.has_any_assoc_tables()
            && name.ends_with(']')
            && let Some((base, rest)) = name.rsplit_once('[')
            && self.assoc_table_contains(base)
        {
            let canon = &rest[..rest.len() - 1];
            if let Some(v) = self.assoc_get_by_canon(base, canon) {
                return Some(v);
            }
        }
        if let Some((h, slot)) = self.parse_class_seq_size(name) {
            let len = self.heap[h].as_deref().map_or(0, |i| i.seq_len(slot) as u64);
            return Some(Self::int_count(len));
        }
        self.sig_get(name).cloned()
    }

    // ---- assertion + coverage accessors (for regression tests + tools) ----

    /// Number of distinct source positions that fired an immediate
    /// `assert` / `assume` / `cover` at least once.
    pub fn assertion_site_count(&self) -> usize {
        self.assertion_stats.len()
    }
    /// Total pass count across all assertion sites.
    pub fn assertion_pass_total(&self) -> u64 {
        self.assertion_stats.values().map(|s| s.pass_count).sum()
    }
    /// Total fail count across all assertion sites.
    pub fn assertion_fail_total(&self) -> u64 {
        self.assertion_stats.values().map(|s| s.fail_count).sum()
    }
    /// Number of allocated covergroup instances (index 0 is the null
    /// sentinel; skipped here).
    pub fn covergroup_instance_count(&self) -> usize {
        self.cg_heap.iter().skip(1).filter(|x| x.is_some()).count()
    }
    /// Total `sample()` invocations across every covergroup instance.
    pub fn covergroup_sample_total(&self) -> u64 {
        self.cg_heap.iter().flatten().map(|i| i.sample_count).sum()
    }
    /// Hit cardinality for a named coverpoint on the first instance whose
    /// covergroup matches `cg_name`. Returns 0 if none found.
    pub fn coverpoint_hits(&self, cg_name: &str, cp_name: &str) -> usize {
        for inst in self.cg_heap.iter().flatten() {
            if inst.cg_name == cg_name {
                if let Some(set) = inst.point_hits.get(cp_name) {
                    return set.len();
                }
            }
        }
        0
    }
    /// Cross-tuple cardinality for a named cross on the first matching
    /// covergroup instance.
    pub fn cross_hits(&self, cg_name: &str, cr_name: &str) -> usize {
        for inst in self.cg_heap.iter().flatten() {
            if inst.cg_name == cg_name {
                if let Some(set) = inst.cross_hits.get(cr_name) {
                    return set.len();
                }
            }
        }
        0
    }
    /// LRM §19.6: hit count for a specific cross body bin filter.
    /// `key` is `<cross_name>.<bin_name>`.
    pub fn cross_bin_hits(&self, cg_name: &str, key: &str) -> u64 {
        for inst in self.cg_heap.iter().flatten() {
            if inst.cg_name == cg_name {
                if let Some(&n) = inst.cross_bin_hits.get(key) {
                    return n;
                }
            }
        }
        0
    }
    /// Hit count of the coverpoint bin `key` (`cp.bin`, `cp.bin[v]`) on the
    /// first instance of covergroup `cg_name` that recorded it.
    pub fn coverpoint_bin_hits(&self, cg_name: &str, key: &str) -> u64 {
        self.cg_heap
            .iter()
            .flatten()
            .filter(|i| i.cg_name == cg_name)
            .find_map(|i| i.bin_hits.get(key).copied())
            .unwrap_or(0)
    }
    pub fn set_signal(&mut self, name: &str, val: Value) {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            let w = self.signal_widths[id];
            write_sig!(self, id, val.resize(w));
            self.table_modified = true;
            self.mark_dirty_id(id);
            return;
        }
        if let Some(w) = self.widths.get(name) {
            self.sig_insert(name.to_string(), val.resize(*w));
        } else {
            self.widths.insert(name.to_string(), val.width);
            self.sig_insert(name.to_string(), val);
        }
    }
}
