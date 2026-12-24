//! `XEZIM_SENS_CHECK`: a debug check on bit-granular comb sensitivity.
//!
//! A settle skips a dependent when the bits a write changed and the bits the
//! dependent reads do not overlap (`DepEdge::mask`, §4.5, §9.2.2.2). A change
//! mask that is too narrow on either side, the writer's or the reader's,
//! silently leaves the reader's outputs stale. With the check on, every
//! skipped dependent is run once more after its settle converges, and a run
//! that changes one of its outputs is reported as a stale value and ends the
//! simulation, like any fatal error.
//!
//! `XEZIM_SENS_CHECK=1` turns it on; any other value except `0` also names a
//! file each failure is appended to, one line each, so a whole test suite
//! can share one log. A summary line goes to the end of the log, or to
//! stderr without one, when the run ends.
//! The check costs a branch per skipped edge while it is off.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// One dependent a change mask skipped: the dependent (and its lane gate
/// plus one, or zero), the signal written, the writing entry, the bits that
/// changed and the bits the dependent reads.
#[derive(Clone, Copy)]
pub(super) struct SensSkip {
    pub(super) reader: u32,
    pub(super) gate: u32,
    pub(super) sig: u32,
    pub(super) writer: u32,
    pub(super) chg: u64,
    pub(super) mask: u64,
}

#[derive(Default)]
pub(super) struct SensCheck {
    /// Skips since the last check, oldest first.
    pub(super) pending: Vec<SensSkip>,
    /// Entries being run again, each with the first skip that queued it.
    pub(super) verify: HashMap<u32, SensSkip>,
    /// Lane gates being run again, by gate index.
    pub(super) verify_gates: HashMap<u32, SensSkip>,
    /// Outputs of the entries being run again, from before the run:
    /// (entry, signal, value).
    pub(super) snap: Vec<(u32, u32, Value)>,
    log: Option<String>,
    /// Dependents run again, rounds (one per checked settle), runs of an
    /// entry that lists no outputs (unchecked), and failures.
    pub(super) reruns: u64,
    pub(super) rounds: u64,
    pub(super) no_outputs: u64,
    pub(super) fails: u64,
    /// Runs again of each entry with no outputs to compare, by entry.
    no_output_entries: HashMap<u32, u64>,
    /// The signals each entry that lists no outputs has been seen to write,
    /// compared in place of its outputs.
    seen_writes: HashMap<u32, Vec<u32>>,
    /// Runs again compared through `seen_writes`.
    pub(super) seen_compared: u64,
    /// Evaluations the check added in this settle.
    pub(super) evals: u64,
}

impl SensCheck {
    pub(super) fn from_env() -> Option<Box<SensCheck>> {
        let v = std::env::var("XEZIM_SENS_CHECK").ok()?;
        if v.is_empty() || v == "0" {
            return None;
        }
        Some(Box::new(SensCheck {
            log: (v != "1").then_some(v),
            ..Default::default()
        }))
    }

    fn append(&self, path: &str, line: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            // One write per line: suite runs share the log.
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    #[inline(always)]
    pub(super) fn note_skip(&mut self, e: &DepEdge, sig: usize, writer: usize, chg: u64) {
        self.pending.push(SensSkip {
            reader: e.entry,
            gate: e.gate_slot,
            sig: sig as u32,
            writer: writer as u32,
            chg,
            mask: e.mask,
        });
    }

    /// Queue every pending skip to run again: entries on the next pass's
    /// list, lane gates on the gate queue.
    pub(super) fn queue(
        &mut self,
        lane_on: bool,
        triggered: &mut [bool],
        next_list: &mut Vec<usize>,
        gate_queue: &mut Vec<u32>,
        gate_queued: &mut [bool],
    ) {
        self.rounds += 1;
        for s in std::mem::take(&mut self.pending) {
            if lane_on && s.gate != 0 {
                let g = s.gate - 1;
                if let std::collections::hash_map::Entry::Vacant(v) = self.verify_gates.entry(g) {
                    v.insert(s);
                    self.reruns += 1;
                    if !gate_queued[g as usize] {
                        gate_queued[g as usize] = true;
                        gate_queue.push(g);
                    }
                }
            } else if let std::collections::hash_map::Entry::Vacant(v) = self.verify.entry(s.reader)
            {
                v.insert(s);
                self.reruns += 1;
                let r = s.reader as usize;
                if !triggered[r] {
                    triggered[r] = true;
                    next_list.push(r);
                }
            }
        }
    }

    /// Signals written by an entry that lists no outputs (`dirty`, from one
    /// of its evaluations): kept to compare when it runs again.
    #[cold]
    #[inline(never)]
    pub(super) fn learn_writes(&mut self, eidx: usize, dirty: &[usize]) {
        let seen = self.seen_writes.entry(eidx as u32).or_default();
        for &id in dirty {
            if !seen.contains(&(id as u32)) {
                seen.push(id as u32);
            }
        }
    }

    /// `learn_writes` for the write records of a two-state evaluation: the
    /// first, and all of `rest` when there are several.
    #[cold]
    #[inline(never)]
    pub(super) fn learn_ts_writes(
        &mut self,
        eidx: usize,
        first: usize,
        n: usize,
        rest: &[(usize, u64)],
    ) {
        self.learn_writes(eidx, &[first]);
        if n > 1 {
            for &(id, _) in rest {
                self.learn_writes(eidx, &[id]);
            }
        }
    }

    /// Before an entry queued by `queue` runs: keep its outputs, or for an
    /// entry that lists none, the signals it has been seen to write.
    #[inline(never)]
    pub(super) fn snap_outputs(&mut self, eidx: usize, writes: &[u32], table: &[Value]) {
        self.evals += 1;
        if !self.verify.contains_key(&(eidx as u32)) {
            return;
        }
        let mut seen = Vec::new();
        let writes = if writes.is_empty() {
            match self.seen_writes.get(&(eidx as u32)) {
                Some(w) if !w.is_empty() => {
                    self.seen_compared += 1;
                    seen.extend_from_slice(w);
                    &seen[..]
                }
                _ => {
                    self.no_outputs += 1;
                    *self.no_output_entries.entry(eidx as u32).or_insert(0) += 1;
                    writes
                }
            }
        } else {
            writes
        };
        for &w in writes {
            if let Some(v) = table.get(w as usize) {
                self.snap.push((eidx as u32, w, v.clone()));
            }
        }
    }
}

impl Simulator {
    /// After the pass that ran the queued entries: any output that moved
    /// is a stale value.
    #[cold]
    #[inline(never)]
    pub(super) fn sens_check_compare(&mut self, sc: &mut SensCheck, entries: &[CombEntry]) {
        for (e, sig, old) in std::mem::take(&mut sc.snap) {
            let Some(cur) = self.signal_table.get(sig as usize) else {
                continue;
            };
            if *cur == old {
                continue;
            }
            let cur = cur.clone();
            let skip = sc.verify.get(&e).copied();
            self.sens_check_fail(sc, entries, e as usize, sig as usize, &old, &cur, skip);
        }
        sc.verify.clear();
        sc.verify_gates.clear();
    }

    /// A lane gate queued by `SensCheck::queue` changed its output.
    #[cold]
    #[inline(never)]
    pub(super) fn sens_check_gate_fail(
        &mut self,
        sc: &mut SensCheck,
        entries: &[CombEntry],
        gate: u32,
        dst: usize,
        old: &Value,
    ) {
        let Some(skip) = sc.verify_gates.get(&gate).copied() else {
            return;
        };
        let cur = self
            .signal_table
            .get(dst)
            .cloned()
            .unwrap_or_else(|| Value::zero(1));
        self.sens_check_fail(
            sc,
            entries,
            skip.reader as usize,
            dst,
            old,
            &cur,
            Some(skip),
        );
    }

    /// Report a stale value and end the run: running `reader` once more
    /// changed its output `out` from `old` to `cur`. The report also names
    /// the write that `skip` says the reader did not see, and both masks.
    /// The first five reports go to stderr, and every one to the log.
    #[allow(clippy::too_many_arguments)]
    fn sens_check_fail(
        &mut self,
        sc: &mut SensCheck,
        entries: &[CombEntry],
        reader: usize,
        out: usize,
        old: &Value,
        cur: &Value,
        skip: Option<SensSkip>,
    ) {
        sc.fails += 1;
        let mut line = format!(
            "[SENS-CHECK] stale value at time {}: {} changes {} from {} to {} when run again",
            self.time,
            self.sens_entry_desc(entries, reader),
            self.name_for_id(out),
            old.to_hex_string(),
            cur.to_hex_string(),
        );
        if let Some(s) = skip {
            let w = self.signal_widths.get(s.sig as usize).copied().unwrap_or(0);
            line.push_str(&format!(
                "; it skipped a write of {} ({} bits, changed mask {:#x}, read mask {:#x}) by {}",
                self.name_for_id(s.sig as usize),
                w,
                s.chg,
                s.mask,
                self.sens_entry_desc(entries, s.writer as usize),
            ));
        }
        if sc.fails <= 5 {
            eprintln!("{}", line);
        }
        if let Some(path) = &sc.log {
            sc.append(path, &line);
        }
        self.abort_run();
    }

    /// Kind, source line and scope of comb entry `eidx`, for the report.
    fn sens_entry_desc(&self, entries: &[CombEntry], eidx: usize) -> String {
        let Some(entry) = entries.get(eidx) else {
            return format!("entry {}", eidx);
        };
        let kind = match &entry.item {
            CombItem::AlwaysBlock { is_always_comb, .. }
            | CombItem::CompiledAlwaysBlock { is_always_comb, .. } => {
                if *is_always_comb {
                    "always_comb block"
                } else {
                    "always block"
                }
            }
            CombItem::FusedGate { .. }
            | CombItem::CtlGate { .. }
            | CombItem::GateRegion { .. }
            | CombItem::VectorGate { .. }
            | CombItem::ScatterGate { .. } => "gate",
            _ => "cont-assign",
        };
        let mut s = format!("{} (entry {})", kind, eidx);
        let src_file = self.scope_src_file(entry.cold.scope_hint.as_deref());
        if let Some(loc) = self.span_file_line_in(entry.cold.span, src_file) {
            s.push_str(" at ");
            s.push_str(&loc);
        }
        if let Some(scope) = entry.cold.scope_hint.as_deref().filter(|x| !x.is_empty()) {
            s.push_str(&format!(" in {}", scope));
        }
        s
    }

    /// End-of-run summary of `XEZIM_SENS_CHECK`; nothing while it is off.
    pub fn sens_check_report(&self) {
        if let Some(sc) = &self.sens_check {
            // The entries run again without a comparison, most often first,
            // then the summary.
            let mut unchecked: Vec<(u32, u64)> =
                sc.no_output_entries.iter().map(|(&e, &n)| (e, n)).collect();
            unchecked.sort_unstable_by_key(|&(e, n)| (std::cmp::Reverse(n), e));
            let mut lines: Vec<String> = unchecked
                .iter()
                .take(5)
                .map(|&(e, n)| {
                    format!(
                        "[SENS-CHECK]   {} times with nothing to compare: {}",
                        n,
                        self.sens_entry_desc(&self.comb_entries, e as usize)
                    )
                })
                .collect();
            lines.push(format!(
                "[SENS-CHECK] {} skipped dependents run again in {} settles ({} through the signals they were seen to write, {} with nothing to compare), {} stale",
                sc.reruns, sc.rounds, sc.seen_compared, sc.no_outputs, sc.fails
            ));
            for line in &lines {
                match &sc.log {
                    Some(path) => sc.append(path, line),
                    None => eprintln!("{}", line),
                }
            }
        }
    }
}
