//! Transition bins (IEEE 1800-2023 §19.5.2) and the sequences that
//! `ignore_bins` and `illegal_bins` take out of them (§19.5.5, §19.5.6).
use super::*;
use crate::ast::decl::{CoverBin, CoverBinKind, Coverpoint, TransRepeatKind};

/// Steps spent looking for a sequence that an ignored one leaves in a bin;
/// past it the bin is taken to have one.
const REMAINS_BUDGET: u32 = 1 << 16;

fn removes_sequences(bin: &CoverBin) -> bool {
    matches!(bin.kind, CoverBinKind::Ignore | CoverBinKind::Illegal) && !bin.transitions.is_empty()
}

/// The longest match of a sequence, or 0 for one whose length has no fixed
/// bound, which an ignored bin cannot specify.
fn bounded_len(atoms: &[TransAtom]) -> u32 {
    atoms
        .iter()
        .map(|a| match a.kind {
            TransRepeatKind::Consecutive => a.max,
            _ => None,
        })
        .sum::<Option<u32>>()
        .unwrap_or(0)
}

fn poisoned(run: u32, ignored: Option<u32>) -> bool {
    ignored.is_some_and(|len| run >= len)
}

/// Values that stand for every value of `ranges`: the ignored sequences
/// treat all values between two of them alike.
fn representatives(ranges: &[(i64, i64)], cuts: &[i64]) -> Vec<i64> {
    let mut out = Vec::new();
    for &(l, h) in ranges.iter().filter(|(l, h)| l <= h) {
        out.push(l);
        out.extend(cuts.iter().copied().filter(|&c| l < c && c <= h));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The search of [`Simulator::cg_trans_remains`].
struct Remains<'a> {
    atoms: &'a [TransAtom],
    ignored: &'a [Vec<TransAtom>],
    cuts: Vec<i64>,
    longest: u32,
    budget: u32,
}

impl Remains<'_> {
    /// Can the sequence be finished from `(step, count, run)` without
    /// matching an ignored sequence, whose attempts are in `pos`?
    fn from(&mut self, (i, c, run): TransPos, pos: &[HashSet<TransPos>]) -> bool {
        let Some(a) = self.atoms.get(i as usize) else {
            return true;
        };
        if self.budget == 0 {
            return true;
        }
        self.budget -= 1;
        // Any samples may follow the last match of `[=n]`.
        let run_after = if a.kind == TransRepeatKind::NonConsecutive {
            0
        } else {
            run
        };
        if c >= a.min && self.from((i + 1, 0, run_after), pos) {
            return true;
        }
        if c >= a.max.unwrap_or(a.min.saturating_add(self.longest).max(1)) {
            return false;
        }
        // Any samples may come before a match of `[->n]` and `[=n]`.
        let run = if a.kind == TransRepeatKind::Consecutive {
            run + 1
        } else {
            1
        };
        let (values, ignored) = (representatives(&a.ranges, &self.cuts), self.ignored);
        for v in values {
            let mut next = pos.to_vec();
            let hit = ignored
                .iter()
                .zip(&mut next)
                .filter_map(|(atoms, p)| Simulator::cg_trans_step(atoms, p, Some(v), None, u32::MAX))
                .min();
            if !poisoned(run, hit) && self.from((i, c + 1, run), &next) {
                return true;
            }
        }
        false
    }
}

impl Simulator {
    /// §19.5.5, §19.5.6: the sequences that `ignore_bins` and `illegal_bins`
    /// remove from the other bins of the coverpoint. A bin with an `iff`
    /// guard removes them only while the guard holds, so it does not change
    /// which bins there are.
    pub(super) fn cg_ignored_sequences(
        &self,
        cp: &Coverpoint,
        ctor: &[(String, Value)],
    ) -> Vec<Vec<TransAtom>> {
        cp.bins
            .iter()
            .filter(|b| removes_sequences(b) && b.iff_guard.is_none())
            .flat_map(|b| self.cg_trans_sequences(b, ctor))
            .map(|(_, atoms)| atoms)
            .filter(|atoms| bounded_len(atoms) > 0)
            .collect()
    }

    /// §19.5.5: a sequence is removed when it cannot be matched without
    /// also matching an ignored sequence. True when `atoms`, a set of
    /// sequences, keeps at least one.
    pub(super) fn cg_trans_remains(atoms: &[TransAtom], ignored: &[Vec<TransAtom>]) -> bool {
        if ignored.is_empty() {
            return true;
        }
        let mut cuts: Vec<i64> = ignored
            .iter()
            .flatten()
            .flat_map(|a| &a.ranges)
            .flat_map(|&(l, h)| [Some(l), h.checked_add(1)])
            .flatten()
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        let longest = ignored.iter().map(|a| bounded_len(a)).max().unwrap_or(0);
        Remains {
            atoms,
            ignored,
            cuts,
            longest,
            budget: REMAINS_BUDGET,
        }
        .from((0, 0, 0), &vec![HashSet::default(); ignored.len()])
    }

    /// Start of atom `i` of a transition (with any zero-count atoms after
    /// it); true when that completes the sequence.
    fn cg_trans_enter(
        atoms: &[TransAtom],
        i: usize,
        run: u32,
        next: &mut HashSet<TransPos>,
    ) -> bool {
        if i >= atoms.len() {
            return true;
        }
        next.insert((i as u32, 0, run));
        atoms[i].min == 0 && Self::cg_trans_enter(atoms, i + 1, run, next)
    }

    /// Advance the in-flight attempts `pos` of one transition sequence by a
    /// sample (None: x or z, which matches no value); every sample also
    /// starts a new attempt. `ignored` is the length of the shortest ignored
    /// sequence that ends at this sample: an attempt that has to contain it
    /// is dropped. `Some` when an attempt completes at this sample, with the
    /// least number of adjacent samples (at most `run_cap`) of those that do.
    pub(super) fn cg_trans_step(
        atoms: &[TransAtom],
        pos: &mut HashSet<TransPos>,
        v: Option<i64>,
        ignored: Option<u32>,
        run_cap: u32,
    ) -> Option<u32> {
        if atoms.is_empty() {
            return None;
        }
        let mut cur = std::mem::take(pos);
        let _ = Self::cg_trans_enter(atoms, 0, 0, &mut cur);
        let mut matched: Option<u32> = None;
        for (i, c, run) in cur {
            let a = &atoms[i as usize];
            let inset = v.is_some_and(|v| Self::cg_in_ranges(v, &a.ranges));
            // Above an unbounded minimum every count behaves alike.
            let cap = |n: u32| if a.max.is_none() { n.min(a.min) } else { n };
            let below_max = |n: u32| a.max.is_none_or(|m| n < m);
            let in_range = |n: u32| n >= a.min && a.max.is_none_or(|m| n <= m);
            // Any samples may come before a match of `[->n]` and `[=n]`.
            let run = match (inset, a.kind) {
                (false, _) => 0,
                (true, TransRepeatKind::Consecutive) => run.saturating_add(1),
                (true, _) => 1,
            };
            if inset && poisoned(run, ignored) {
                continue;
            }
            let run = run.min(run_cap);
            let complete = match a.kind {
                TransRepeatKind::Consecutive => {
                    if !inset {
                        continue;
                    }
                    if below_max(c + 1) {
                        pos.insert((i, cap(c + 1), run));
                    }
                    in_range(c + 1)
                }
                TransRepeatKind::Goto => {
                    if !inset {
                        pos.insert((i, c, 0));
                        continue;
                    }
                    if below_max(c + 1) {
                        pos.insert((i, cap(c + 1), 0));
                    }
                    in_range(c + 1)
                }
                TransRepeatKind::NonConsecutive => {
                    let c1 = if inset { c + 1 } else { c };
                    if a.max.is_some_and(|m| c1 > m) {
                        continue;
                    }
                    pos.insert((i, cap(c1), 0));
                    in_range(c1) && (c1 > 0 || !inset)
                }
            };
            // Any samples may follow the last match of `[=n]`.
            let run_after = if a.kind == TransRepeatKind::NonConsecutive {
                0
            } else {
                run
            };
            if complete && Self::cg_trans_enter(atoms, i as usize + 1, run_after, pos) {
                matched = Some(matched.map_or(run, |m| m.min(run)));
            }
        }
        matched
    }

    /// Advance the transition bins of coverpoint `cp` by the sample `vi`;
    /// returns the keys (and kinds) of the transition bins it completes.
    pub(super) fn cg_step_transitions(
        &mut self,
        handle: usize,
        cp: &Coverpoint,
        cp_name: &str,
        vi: Option<i64>,
        ctor: &[(String, Value)],
    ) -> Vec<(String, CoverBinKind)> {
        let mut out = Vec::new();
        // The ignored sequences first: those that end at this sample take
        // it from the other bins.
        let mut ignored: Option<u32> = None;
        let mut longest = 0u32;
        for removes in [true, false] {
            for bin in &cp.bins {
                if bin.transitions.is_empty() || removes_sequences(bin) != removes {
                    continue;
                }
                // §19.5: a transition bin's own `iff` guard — while it is
                // false the bin does not count and does not step, exactly as
                // a coverpoint guard suppresses the whole sample.
                if let Some(g) = &bin.iff_guard
                    && !self.eval_expr(g).is_true()
                {
                    continue;
                }
                let base = format!("{}.{}", cp_name, bin.name.name);
                let seqs = self.cg_trans_sequences(bin, ctor);
                let Some(Some(inst)) = self.cg_heap.get_mut(handle) else {
                    return out;
                };
                let mut hit = false;
                for (si, (label, atoms)) in seqs.iter().enumerate() {
                    let state = match label {
                        Some(l) => format!("{}[{}]", base, l),
                        None => format!("{}#{}", base, si),
                    };
                    let len = bounded_len(atoms);
                    let (taken, run_cap) = if removes {
                        longest = longest.max(len);
                        (None, len)
                    } else {
                        (ignored, longest)
                    };
                    let pos = inst.trans_pos.entry(state.clone()).or_default();
                    let Some(run) = Self::cg_trans_step(atoms, pos, vi, taken, run_cap) else {
                        continue;
                    };
                    if removes && len > 0 {
                        ignored = Some(ignored.map_or(run, |i| i.min(run)));
                    }
                    match label {
                        Some(_) => out.push((state, bin.kind)),
                        None => hit = true,
                    }
                }
                if hit {
                    out.push((base, bin.kind));
                }
            }
        }
        out
    }
}
