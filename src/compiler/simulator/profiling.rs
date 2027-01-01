//! Simulator profiling.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    /// Phase-1 multicore exploration: dump the edge-block dependency
    /// graph as an hMETIS hypergraph (vertex = parallel-eligible edge
    /// block, hyperedge = signal connecting all blocks that read or
    /// NBA-write it). Vertex weight = bytecode-instruction count
    /// (static cost estimate). Hyperedge weight = signal width.
    ///
    /// Only blocks marked `edge_block_parallel[i] = true` participate;
    /// non-pure blocks (StmtFallback / blocking writes) cannot
    /// safely cross-core anyway and stay on the sequential path.
    /// The vertex-id space is dense over those blocks, with mapping
    /// `mt_kahypar_vid → original edge_block_idx` written to a sibling
    /// file `<path>.vmap` so the partition file can be inverted back.
    /// Phase-2 profile snapshot: per-block runtime (ns) and per-signal
    /// toggle counts collected during a stats-enabled run. Serialized
    /// as a tiny line-oriented text format (no JSON dep). Symmetric
    /// with `--write-profile` / `--profile-input`.
    pub fn write_phase2_profile(&self, path: &str) -> Result<(), String> {
        use std::io::Write;
        if !self.edge_block_stats_enabled {
            return Err(
                "profile collection requires XEZIM_EDGE_BLOCK_STATS=1 at run time".to_string(),
            );
        }
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(path).map_err(|e| format!("create {}: {}", path, e))?,
        );
        writeln!(out, "# xezim phase2/4 profile v2").map_err(|e| e.to_string())?;
        writeln!(
            out,
            "# blocks={} signals={}",
            self.edge_block_exec_ns.len(),
            self.signal_toggle_count.len()
        )
        .map_err(|e| e.to_string())?;
        writeln!(out, "[edge_block_exec]").map_err(|e| e.to_string())?;
        for (bi, ns) in self.edge_block_exec_ns.iter().enumerate() {
            if *ns == 0 {
                continue;
            }
            let count = self.edge_block_exec_counts.get(bi).copied().unwrap_or(0);
            writeln!(out, "{} {} {}", bi, *ns, count).map_err(|e| e.to_string())?;
        }
        writeln!(out, "[signal_toggle]").map_err(|e| e.to_string())?;
        for (sid, t) in self.signal_toggle_count.iter().enumerate() {
            if *t == 0 {
                continue;
            }
            writeln!(out, "{} {}", sid, *t).map_err(|e| e.to_string())?;
        }
        // Phase-4 sections.
        writeln!(out, "[nba_count_per_block]").map_err(|e| e.to_string())?;
        for (bi, n) in self.nba_count_per_block.iter().enumerate() {
            if *n == 0 {
                continue;
            }
            writeln!(out, "{} {}", bi, *n).map_err(|e| e.to_string())?;
        }
        writeln!(out, "[sensitivity_trigger]").map_err(|e| e.to_string())?;
        for (sid, t) in self.sensitivity_trigger_count.iter().enumerate() {
            if *t == 0 {
                continue;
            }
            writeln!(out, "{} {}", sid, *t).map_err(|e| e.to_string())?;
        }
        writeln!(out, "[cross_block_wakeup]").map_err(|e| e.to_string())?;
        for (bi, w) in self.cross_block_wakeup_count.iter().enumerate() {
            if *w == 0 {
                continue;
            }
            writeln!(out, "{} {}", bi, *w).map_err(|e| e.to_string())?;
        }
        // Boundary packet count + local quiescence iters: derived from
        // the current partition if one is loaded. Boundary packets are
        // signals NBA-written by partition P that are read by some
        // other partition. Local quiescence is the count of settle
        // iterations whose NBAs landed entirely within one partition.
        if self.edge_block_partition_count > 0 {
            let k = self.edge_block_partition_count as usize;
            let mut boundary = vec![0u64; k];
            // Build sets: writers by partition × readers by partition.
            for (sid, _) in self.signal_toggle_count.iter().enumerate() {
                let writers: ahash::AHashSet<u32> = (0..self.edge_blocks.len())
                    .filter(|&bi| self.edge_block_parallel.get(bi).copied().unwrap_or(false))
                    .filter(|&bi| {
                        self.compiled_edge_blocks
                            .get(bi)
                            .and_then(|c| c.as_ref())
                            .is_some_and(|cb| {
                                cb.instructions.iter().any(|i| match i {
                                    super::bytecode::Insn::NbaAssign(s, _, _) => {
                                        let s = &(*s as usize);
                                        *s == sid
                                    }, super::bytecode::Insn::NbaAssignConst(b_nba_assign_const) => { let (s, _, _) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width); {
                                        let s = &(*s as usize);
                                        *s == sid
                                    } }, super::bytecode::Insn::NbaAssignArrayRead(b_nba_assign_array_read) => { let (s, _, _, _) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width); {
                                        let s = &(*s as usize);
                                        *s == sid
                                    } }, super::bytecode::Insn::NbaAssignRange(b_nba_assign_range) => { let (s, _, _, _) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); {
                                        let s = &(*s as usize);
                                        *s == sid
                                    } }
                                    _ => false,
                                })
                            })
                    })
                    .map(|bi| self.edge_block_partition.get(bi).copied().unwrap_or(0))
                    .collect();
                let readers: ahash::AHashSet<u32> = (0..self.edge_blocks.len())
                    .filter(|&bi| self.edge_block_parallel.get(bi).copied().unwrap_or(false))
                    .filter(|&bi| {
                        self.compiled_edge_blocks
                            .get(bi)
                            .and_then(|c| c.as_ref())
                            .is_some_and(|cb| {
                                cb.instructions.iter().any(|i| match i {
                                    super::bytecode::Insn::LoadSignal(_, s)
                                    | super::bytecode::Insn::LoadSignalSigned(_, s)
                                    | super::bytecode::Insn::LoadSignalBit(_, s, _)
                                    | super::bytecode::Insn::BranchIfSignalFalse(s, _, _) => {
                                        *s as usize == sid
                                    }
                                    super::bytecode::Insn::LoadSignalRange(bx) => {
                                        bx.signal_id as usize == sid
                                    }
                                    super::bytecode::Insn::NbaAssignArrayRead(bx) => {
                                        bx.idx_sig as usize == sid
                                    }
                                    _ => false,
                                })
                            })
                    })
                    .map(|bi| self.edge_block_partition.get(bi).copied().unwrap_or(0))
                    .collect();
                // For each writer partition, if any READER is in a
                // different partition, count one boundary packet.
                for &wp in &writers {
                    if readers.iter().any(|&rp| rp != wp) && (wp as usize) < boundary.len() {
                        boundary[wp as usize] += 1;
                    }
                }
            }
            writeln!(out, "[boundary_packet]").map_err(|e| e.to_string())?;
            for (p, b) in boundary.iter().enumerate() {
                writeln!(out, "{} {}", p, *b).map_err(|e| e.to_string())?;
            }
            writeln!(out, "[local_quiescence]").map_err(|e| e.to_string())?;
            for (p, q) in self.local_quiescence_iterations.iter().enumerate() {
                writeln!(out, "{} {}", p, *q).map_err(|e| e.to_string())?;
            }
        }
        out.flush().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Phase-3 event-island analysis: detect groups of edge blocks
    /// that MUST be co-located on the same partition because splitting
    /// them across cores would require an illegal or expensive
    /// zero-time barrier mid-cycle. Returns Union-Find roots: per-block
    /// representative id (canonical block_idx). Two blocks are in the
    /// same island iff `roots[a] == roots[b]`.
    ///
    /// What's collapsed:
    /// - **Async-reset cones**: any block whose sensitivity list has
    ///   ≥2 distinct edge signals (e.g. `posedge clk or negedge rst`)
    ///   merges with every other parallel-eligible block driven by
    ///   the SAME secondary signal. This catches the classic FF-with-
    ///   async-reset family — splitting them risks the reset edge
    ///   firing on one core while the dependent FFs are mid-update on
    ///   another.
    /// - **Combinational SCCs**: builds a directed graph
    ///   `A → B` when A NBA-writes a signal B reads. Tarjan SCCs of
    ///   size ≥2 (mutual recursion through NBA) are collapsed.
    /// - Clock-gating cones and latch cones are detected indirectly:
    ///   a gated clock arrives via a comb assign which currently
    ///   marks its driven block non-pure (already sequential), and
    ///   latches are SystemVerilog `always @*` with conditional NBA
    ///   that we similarly treat as non-pure. Phase 3 doesn't need
    ///   to handle them explicitly — they don't enter the parallel
    ///   set in the first place.
    pub fn compute_phase3_islands(&self) -> Vec<usize> {
        let n = self.edge_blocks.len();
        // Union-Find over block_idx. Path compression + union-by-rank.
        let mut parent: Vec<usize> = (0..n).collect();
        let mut rank: Vec<u8> = vec![0; n];
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        fn union(parent: &mut [usize], rank: &mut [u8], a: usize, b: usize) {
            let (ra, rb) = (find(parent, a), find(parent, b));
            if ra == rb {
                return;
            }
            if rank[ra] < rank[rb] {
                parent[ra] = rb;
            } else if rank[ra] > rank[rb] {
                parent[rb] = ra;
            } else {
                parent[rb] = ra;
                rank[ra] += 1;
            }
        }

        // --- 3b: async-reset cones ---
        // Build map sig_id → list of parallel block_idxs that have it
        // in their sensitivity list. Then for any block with multiple
        // sensitivities, union all blocks sharing each of those sigs.
        let mut sens_to_blocks: ahash::AHashMap<usize, Vec<usize>> = ahash::AHashMap::default();
        for (bi, blk) in self.edge_blocks.iter().enumerate() {
            if !self.edge_block_parallel.get(bi).copied().unwrap_or(false) {
                continue;
            }
            for s in &blk.resolved_sensitivities {
                sens_to_blocks.entry(s.signal_id).or_default().push(bi);
            }
        }
        let mut cone_unions = 0usize;
        for (bi, blk) in self.edge_blocks.iter().enumerate() {
            if !self.edge_block_parallel.get(bi).copied().unwrap_or(false) {
                continue;
            }
            // Distinct sensitivity signals (a clock or reset, etc).
            let mut sids: Vec<usize> = blk
                .resolved_sensitivities
                .iter()
                .map(|s| s.signal_id)
                .collect();
            sids.sort();
            sids.dedup();
            if sids.len() < 2 {
                continue; // single-signal sensitivity = clean clock domain
            }
            // For each sensitivity signal, merge bi with every other
            // parallel block also driven by that signal — that's the
            // "cone" for this trigger source.
            for &sid in &sids {
                if let Some(peers) = sens_to_blocks.get(&sid) {
                    for &peer in peers {
                        if peer != bi {
                            union(&mut parent, &mut rank, bi, peer);
                            cone_unions += 1;
                        }
                    }
                }
            }
        }

        // --- 3a: combinational SCCs over the NBA dataflow graph ---
        // Edge bi → bj when `bi` NBA-writes a signal `bj` reads.
        // For parallel-eligible blocks only.
        let mut writes_of: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut reads_of: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut writers_of_sig: ahash::AHashMap<usize, Vec<usize>> = ahash::AHashMap::default();
        let mut readers_of_sig: ahash::AHashMap<usize, Vec<usize>> = ahash::AHashMap::default();
        for bi in 0..n {
            if !self.edge_block_parallel.get(bi).copied().unwrap_or(false) {
                continue;
            }
            let cb = match self.compiled_edge_blocks.get(bi).and_then(|c| c.as_ref()) {
                Some(c) => c,
                None => continue,
            };
            for insn in cb.instructions.iter() {
                match insn {
                    // The fused array-read NBA both READS its index signal and
                    // WRITES its destination, so it has to land in BOTH sets —
                    // the alternations below are mutually exclusive per insn.
                    super::bytecode::Insn::NbaAssignArrayRead(b_nba_assign_array_read1) => {let (wsid, _, rsid, _) = (&b_nba_assign_array_read1.dst_sig, &b_nba_assign_array_read1.array, &b_nba_assign_array_read1.idx_sig, &b_nba_assign_array_read1.width);
                        let (w, r) = (*wsid as usize, *rsid as usize);
                        if !reads_of[bi].contains(&r) {
                            reads_of[bi].push(r);
                            readers_of_sig.entry(r).or_default().push(bi);
                        }
                        if !writes_of[bi].contains(&w) {
                            writes_of[bi].push(w);
                            writers_of_sig.entry(w).or_default().push(bi);
                        }
                    }
                    super::bytecode::Insn::LoadSignal(_, sid) if !reads_of[bi].contains(&(*sid as usize)) => {
                        reads_of[bi].push(*sid as usize);
                        readers_of_sig.entry(*sid as usize).or_default().push(bi);
                    }, super::bytecode::Insn::LoadSignalSigned(_, sid) if !reads_of[bi].contains(&(*sid as usize)) => {
                        reads_of[bi].push(*sid as usize);
                        readers_of_sig.entry(*sid as usize).or_default().push(bi);
                    }, super::bytecode::Insn::LoadSignalRange(b_load_signal_range) if !reads_of[bi].contains(&(b_load_signal_range.signal_id as usize)) => { let (_, sid, _, _) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right); {
                        reads_of[bi].push(*sid as usize);
                        readers_of_sig.entry(*sid as usize).or_default().push(bi);
                    } }, super::bytecode::Insn::LoadSignalBit(_, sid, _) if !reads_of[bi].contains(&(*sid as usize)) => {
                        reads_of[bi].push(*sid as usize);
                        readers_of_sig.entry(*sid as usize).or_default().push(bi);
                    }, super::bytecode::Insn::BranchIfSignalFalse(sid, _, _) if !reads_of[bi].contains(&(*sid as usize)) => {
                        reads_of[bi].push(*sid as usize);
                        readers_of_sig.entry(*sid as usize).or_default().push(bi);
                    }
                    super::bytecode::Insn::NbaAssign(sid, _, _) if !writes_of[bi].contains(&(*sid as usize)) => {
                        writes_of[bi].push(*sid as usize);
                        writers_of_sig.entry(*sid as usize).or_default().push(bi);
                    }, super::bytecode::Insn::NbaAssignConst(b_nba_assign_const1) if !writes_of[bi].contains(&(b_nba_assign_const1.signal_id as usize)) => { let (sid, _, _) = (&b_nba_assign_const1.signal_id, &b_nba_assign_const1.val, &b_nba_assign_const1.width); {
                        writes_of[bi].push(*sid as usize);
                        writers_of_sig.entry(*sid as usize).or_default().push(bi);
                    } }, super::bytecode::Insn::NbaAssignRange(b_nba_assign_range1) if !writes_of[bi].contains(&(b_nba_assign_range1.signal_id as usize)) => { let (sid, _, _, _) = (&b_nba_assign_range1.signal_id, &b_nba_assign_range1.hi, &b_nba_assign_range1.lo, &b_nba_assign_range1.value_reg); {
                        writes_of[bi].push(*sid as usize);
                        writers_of_sig.entry(*sid as usize).or_default().push(bi);
                    } }
                    _ => {}
                }
            }
        }
        // Build adjacency `succ[bi]` = blocks that read something bi writes.
        let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
        for bi in 0..n {
            for &sid in &writes_of[bi] {
                if let Some(readers) = readers_of_sig.get(&sid) {
                    for &r in readers {
                        if r != bi && !succ[bi].contains(&r) {
                            succ[bi].push(r);
                        }
                    }
                }
            }
        }
        // Tarjan iterative SCC. Skips non-parallel blocks (no out-edges).
        let mut index = 0i64;
        let mut stack: Vec<usize> = Vec::new();
        let mut on_stack = vec![false; n];
        let mut idx_of: Vec<i64> = vec![-1; n];
        let mut low: Vec<i64> = vec![-1; n];
        let mut scc_unions = 0usize;
        // Recursion-as-stack: (node, child_iter_pos)
        for start in 0..n {
            if idx_of[start] != -1 {
                continue;
            }
            if !self
                .edge_block_parallel
                .get(start)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let mut work: Vec<(usize, usize)> = Vec::new();
            idx_of[start] = index;
            low[start] = index;
            index += 1;
            stack.push(start);
            on_stack[start] = true;
            work.push((start, 0));
            while let Some(&(v, ci)) = work.last() {
                if ci < succ[v].len() {
                    let w = succ[v][ci];
                    work.last_mut().unwrap().1 += 1;
                    if idx_of[w] == -1 {
                        idx_of[w] = index;
                        low[w] = index;
                        index += 1;
                        stack.push(w);
                        on_stack[w] = true;
                        work.push((w, 0));
                    } else if on_stack[w] && idx_of[w] < low[v] {
                        low[v] = idx_of[w];
                    }
                } else {
                    // Done with v: maybe pop SCC.
                    if low[v] == idx_of[v] {
                        let mut comp: Vec<usize> = Vec::new();
                        loop {
                            let x = stack.pop().expect("stack underflow");
                            on_stack[x] = false;
                            comp.push(x);
                            if x == v {
                                break;
                            }
                        }
                        if comp.len() > 1 {
                            // Union all members.
                            let head = comp[0];
                            for &m in &comp[1..] {
                                union(&mut parent, &mut rank, head, m);
                                scc_unions += 1;
                            }
                        }
                    }
                    work.pop();
                    if let Some(&(p, _)) = work.last() {
                        if low[v] < low[p] {
                            low[p] = low[v];
                        }
                    }
                }
            }
        }

        // Path-compress so callers can read `parent[bi]` directly.
        for i in 0..n {
            let r = find(&mut parent, i);
            parent[i] = r;
        }
        // Stats line — useful for confirming the analysis fired.
        let mut roots: ahash::AHashSet<usize> = ahash::AHashSet::default();
        for &p in &parent {
            roots.insert(p);
        }
        eprintln!(
            "[PART] phase-3 islands: {} blocks → {} super-vertices (cone_unions={}, scc_unions={})",
            n,
            roots.len(),
            cone_unions,
            scc_unions
        );
        parent
    }

    pub fn emit_edge_block_hypergraph(&self, path: &str) -> Result<(usize, usize), String> {
        self.emit_edge_block_hypergraph_with_profile(path, None)
    }

    /// Phase-2 profile-guided variant of `emit_edge_block_hypergraph`.
    /// When `profile` is `Some`, vertex weights come from measured
    /// runtime (ns) × fire-count and hyperedge weights from
    /// signal toggle count × signal width — both are real-workload
    /// proxies, much better than the static insn-count / width
    /// estimates the unprofiled path uses.
    ///
    /// The profile is the JSON written by a prior run with
    /// `--write-profile`. Vertices missing from the profile fall
    /// back to the static estimate so a partial profile still works.
    pub fn emit_edge_block_hypergraph_with_profile(
        &self,
        path: &str,
        profile: Option<&Phase2Profile>,
    ) -> Result<(usize, usize), String> {
        self.emit_edge_block_hypergraph_full(path, profile, None)
    }

    /// Phase-3 hypergraph emit: when `islands` is `Some`, blocks
    /// sharing an island root collapse into one super-vertex with
    /// summed weights. The vmap then records the canonical block_idx
    /// for each super-vertex; load_partition_file already inherits
    /// partition assignments via the vmap so all members of a
    /// super-vertex get the same partition automatically.
    pub fn emit_edge_block_hypergraph_full(
        &self,
        path: &str,
        profile: Option<&Phase2Profile>,
        islands: Option<&[usize]>,
    ) -> Result<(usize, usize), String> {
        use std::io::Write;
        use xezim_core::hasher::HashMap;

        // Step 1: collect parallel-eligible block ids. With Phase 3
        // islands, dedup by island root so each super-vertex (group
        // of must-co-locate blocks) takes exactly one vid. Members
        // of the same island map to the same vid.
        let mut all_eligible: Vec<usize> = Vec::new();
        for (idx, &is_parallel) in self.edge_block_parallel.iter().enumerate() {
            if is_parallel
                && self
                    .compiled_edge_blocks
                    .get(idx)
                    .and_then(|cb| cb.as_ref())
                    .is_some()
            {
                all_eligible.push(idx);
            }
        }
        if all_eligible.is_empty() {
            return Err("no parallel-eligible edge blocks to partition".to_string());
        }

        // `blocks` = canonical representative per super-vertex.
        // `island_of[bi]` = the canonical block_idx for bi's island.
        // When `islands` is None each block is its own island.
        let n = self.edge_blocks.len();
        let island_of: Vec<usize> = match islands {
            Some(roots) if roots.len() == n => roots.to_vec(),
            _ => (0..n).collect(),
        };
        let mut blocks: Vec<usize> = Vec::new();
        let mut seen_root: ahash::AHashSet<usize> = ahash::AHashSet::default();
        for &bi in &all_eligible {
            let r = island_of[bi];
            if seen_root.insert(r) {
                blocks.push(r);
            }
        }
        let vid_of: HashMap<usize, usize> = blocks
            .iter()
            .enumerate()
            .map(|(i, &root)| (root, i + 1))
            .collect();
        // Map every eligible block to its super-vertex's vid via root.
        let block_vid = |bi: usize| -> Option<usize> { vid_of.get(&island_of[bi]).copied() };
        // Members per island (for vmap output and weight summing).
        let mut members_of: HashMap<usize, Vec<usize>> = HashMap::default();
        for &bi in &all_eligible {
            members_of.entry(island_of[bi]).or_default().push(bi);
        }

        // Step 2: walk each ELIGIBLE block's bytecode (not just the
        // representative) and collect signal ids. Map each (sid,
        // super-vertex_vid) pair so the hyperedge captures the
        // COMBINED read/write set of the island. Dedup so each vid
        // appears at most once per signal.
        let mut sig_to_vids: HashMap<usize, Vec<usize>> = HashMap::default();
        for &bi in &all_eligible {
            let vid = match block_vid(bi) {
                Some(v) => v,
                None => continue,
            };
            let cb = self.compiled_edge_blocks[bi].as_ref().unwrap();
            let mut seen: Vec<usize> = Vec::with_capacity(16);
            for insn in cb.instructions.iter() {
                let sid = match insn {
                    super::bytecode::Insn::LoadSignal(_, sid) => *sid, super::bytecode::Insn::LoadSignalSigned(_, sid) => *sid, super::bytecode::Insn::LoadSignalRange(b_load_signal_range1) => { let (_, sid, _, _) = (&b_load_signal_range1.dest, &b_load_signal_range1.signal_id, &b_load_signal_range1.left, &b_load_signal_range1.right); *sid }, super::bytecode::Insn::LoadSignalBit(_, sid, _) => *sid, super::bytecode::Insn::BranchIfSignalFalse(sid, _, _) => *sid,
                    super::bytecode::Insn::NbaAssign(sid, _, _) => *sid, super::bytecode::Insn::NbaAssignConst(b_nba_assign_const2) => { let (sid, _, _) = (&b_nba_assign_const2.signal_id, &b_nba_assign_const2.val, &b_nba_assign_const2.width); *sid }, super::bytecode::Insn::NbaAssignRange(b_nba_assign_range2) => { let (sid, _, _, _) = (&b_nba_assign_range2.signal_id, &b_nba_assign_range2.hi, &b_nba_assign_range2.lo, &b_nba_assign_range2.value_reg); *sid },
                    // Fused array-read NBA touches TWO signals: the index it
                    // reads and the destination it writes.
                    super::bytecode::Insn::NbaAssignArrayRead(b_nba_assign_array_read2) => {let (wsid, _, rsid, _) = (&b_nba_assign_array_read2.dst_sig, &b_nba_assign_array_read2.array, &b_nba_assign_array_read2.idx_sig, &b_nba_assign_array_read2.width);
                        for s in [*wsid as usize, *rsid as usize] {
                            if !seen.contains(&s) {
                                seen.push(s);
                            }
                        }
                        continue;
                    }
                    _ => continue,
                };
                let sid = sid as usize;
                if !seen.contains(&sid) {
                    seen.push(sid);
                }
            }
            for sid in seen {
                let vs = sig_to_vids.entry(sid).or_default();
                if !vs.contains(&vid) {
                    vs.push(vid);
                }
            }
        }

        // Step 3: drop singleton-edges (only one block touches the
        // signal — they contribute zero to the cut and just bloat the
        // file). Sort the remaining hyperedges by smallest first vid
        // for deterministic output.
        let mut edges: Vec<(usize, Vec<usize>)> = sig_to_vids
            .into_iter()
            .filter(|(_, vs)| vs.len() >= 2)
            .collect();
        edges.sort_by_key(|(sid, _)| *sid);

        // Step 4: emit hMETIS format.
        // Header: "<num_edges> <num_vertices> <fmt>"
        //   fmt = 11 → both edge weights AND vertex weights present.
        // Each edge line: "<weight> v1 v2 ... vk"
        // Each vertex line (after edges): "<weight>"
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(path).map_err(|e| format!("create {}: {}", path, e))?,
        );
        writeln!(out, "{} {} 11", edges.len(), blocks.len()).map_err(|e| e.to_string())?;
        for (sid, vs) in &edges {
            // Edge weight: phase-4 prefers MEASURED COST over hierarchy.
            // The user spec says "repartition based on measured cost,
            // not hierarchy", so when a profile is present we use:
            //   sensitivity_trigger_count × signal_width
            // (signals that actually woke blocks × bytes per packet).
            // Falls back to phase-2's toggle×width when sensitivity
            // counter wasn't populated, and finally to static width.
            let static_w = if *sid < self.signal_widths.len() {
                self.signal_widths[*sid].max(1)
            } else {
                1
            };
            let w = if let Some(p) = profile {
                let triggers = p.sensitivity_trigger_count.get(sid).copied();
                let toggles = p.signal_toggle_count.get(sid).copied().unwrap_or(0);
                let measured = triggers.unwrap_or(toggles);
                let raw = (measured.saturating_mul(static_w as u64)).max(1);
                raw.min(u32::MAX as u64 - 1) as u32
            } else {
                static_w
            };
            write!(out, "{}", w).map_err(|e| e.to_string())?;
            for v in vs {
                write!(out, " {}", v).map_err(|e| e.to_string())?;
            }
            writeln!(out).map_err(|e| e.to_string())?;
        }
        for &root in &blocks {
            // Vertex weight: phase-4 measured cost = runtime_ns
            // + (NBA_count × fire_count × NBA_FIXED_COST_NS).
            // The static NBA term gives every block a non-zero floor
            // (fixes phase 2's 1868-cold-blocks-bunched problem) while
            // still letting hot blocks dominate.
            const NBA_FIXED_COST_NS: u64 = 50; // empirical: ~50 ns/NBA
            let empty: Vec<usize> = Vec::new();
            let members = members_of.get(&root).unwrap_or(&empty);
            let w = if let Some(p) = profile {
                let ns: u64 = members
                    .iter()
                    .map(|&bi| {
                        let exec = p.edge_block_exec_ns.get(&bi).copied().unwrap_or(0);
                        let nba = p.nba_count_per_block.get(&bi).copied().unwrap_or(0);
                        let fires = p.edge_block_exec_count.get(&bi).copied().unwrap_or(0);
                        let nba_cost = nba.saturating_mul(fires).saturating_mul(NBA_FIXED_COST_NS);
                        exec.saturating_add(nba_cost)
                    })
                    .sum();
                let us = (ns / 1000).max(1);
                us.min(u32::MAX as u64 - 1) as u32
            } else {
                let total: u32 = members
                    .iter()
                    .map(|&bi| {
                        self.compiled_edge_blocks[bi]
                            .as_ref()
                            .map(|cb| cb.instructions.len() as u32)
                            .unwrap_or(0)
                    })
                    .sum();
                total.max(1)
            };
            writeln!(out, "{}", w).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
        drop(out);

        // Step 5: emit a sibling vmap file. With phase-3, each vid
        // maps to MULTIPLE original block_idxs (the island's members).
        // Format: `vid root_block_idx member1,member2,... total_insns`.
        // load_partition_file parses the comma-list and propagates
        // the partition assignment to every member.
        let vmap_path = format!("{}.vmap", path);
        let mut vmap = std::io::BufWriter::new(
            std::fs::File::create(&vmap_path)
                .map_err(|e| format!("create {}: {}", vmap_path, e))?,
        );
        writeln!(vmap, "# vid root_block_idx members(comma) total_insns")
            .map_err(|e| e.to_string())?;
        for (i, &root) in blocks.iter().enumerate() {
            let empty: Vec<usize> = Vec::new();
            let members = members_of.get(&root).unwrap_or(&empty);
            let n_insns: usize = members
                .iter()
                .map(|&bi| {
                    self.compiled_edge_blocks[bi]
                        .as_ref()
                        .map(|cb| cb.instructions.len())
                        .unwrap_or(0)
                })
                .sum();
            let mlist = members
                .iter()
                .map(|&bi| bi.to_string())
                .collect::<Vec<_>>()
                .join(",");
            writeln!(vmap, "{} {} {} {}", i + 1, root, mlist, n_insns)
                .map_err(|e| e.to_string())?;
        }
        vmap.flush().map_err(|e| e.to_string())?;

        Ok((blocks.len(), edges.len()))
    }

    /// Load a partition file in mt-kahypar's standard format: one
    /// line per vertex, each line is the partition id (0..k-1).
    /// The vertex order matches the hypergraph emitted by
    /// `emit_edge_block_hypergraph`. Pairs the partition with the
    /// `.vmap` sibling so we can route back to original block ids.
    ///
    /// On success populates `edge_block_partition` (indexed by
    /// edge_block_idx) and returns `(num_assignments, num_partitions)`.
    pub fn load_partition_file(&mut self, path: &str) -> Result<(usize, u32), String> {
        let part_text =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path, e))?;
        let parts: Vec<u32> = part_text
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| l.trim().parse::<u32>().unwrap_or(0))
            .collect();

        // Try to read the .vmap (preferred — anchors vid → block_idx
        // even if the simulator state has shifted). Fall back to
        // assuming the partition file's i-th line maps to the i-th
        // parallel-eligible block in current order.
        let vmap_path = path
            .trim_end_matches(".part")
            .trim_end_matches(".partition");
        let vmap_path = format!(
            "{}.vmap",
            vmap_path.trim_end_matches(&format!(".part.{}", parts.len()).as_str())
        );
        let vmap = std::fs::read_to_string(&vmap_path).ok();

        // Default-sized to the full edge_blocks Vec so the dispatcher
        // can index by the original block id.
        let n_blocks = self.edge_blocks.len();
        self.edge_block_partition = vec![0u32; n_blocks];
        let mut assigned = 0usize;

        if let Some(vmap) = vmap {
            // vmap formats supported:
            //   Phase 1/2: "vid block_idx insn_count"      — 3 fields
            //   Phase 3:   "vid root member,member,... ic" — 4 fields with members at idx 2
            for line in vmap.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let mut it = line.split_whitespace();
                let vid: usize = match it.next().and_then(|s| s.parse().ok()) {
                    Some(v) => v,
                    None => continue,
                };
                let _root: usize = match it.next().and_then(|s| s.parse().ok()) {
                    Some(v) => v,
                    None => continue,
                };
                if vid == 0 || vid > parts.len() {
                    continue;
                }
                let part = parts[vid - 1];
                // Third token is either insn_count (phase 1/2) or
                // a comma-separated members list (phase 3). Tell them
                // apart by presence of a comma.
                let third = match it.next() {
                    Some(s) => s,
                    None => continue,
                };
                if third.contains(',') {
                    for m in third.split(',') {
                        if let Ok(bi) = m.parse::<usize>() {
                            if bi < n_blocks {
                                self.edge_block_partition[bi] = part;
                                assigned += 1;
                            }
                        }
                    }
                } else {
                    // Phase 1/2: third was insn_count → root_block_idx
                    // is the only member. But we already consumed the
                    // root field; re-route partition assignment there.
                    if _root < n_blocks {
                        self.edge_block_partition[_root] = part;
                        assigned += 1;
                    }
                }
            }
        } else {
            // Fall back: i-th parallel block gets the i-th part id.
            let mut pidx = 0usize;
            for (bi, &is_p) in self.edge_block_parallel.iter().enumerate() {
                if !is_p {
                    continue;
                }
                if pidx < parts.len() {
                    self.edge_block_partition[bi] = parts[pidx];
                    assigned += 1;
                    pidx += 1;
                }
            }
        }
        let k = parts.iter().copied().max().map(|m| m + 1).unwrap_or(0);
        self.edge_block_partition_count = k;
        Ok((assigned, k))
    }

    /// XEZIM_PARTITION_BY_CLOCK=1 auto-bucket parallel-eligible edge blocks
    /// by their primary posedge sensitivity. Each unique clock signal gets
    /// its own partition (modulo XEZIM_PARTITION_BY_CLOCK_MAX_K, default 8).
    /// Blocks within the same clock domain are tightly coupled and run in
    /// the same thread; blocks across domains are mostly independent and
    /// can run concurrently. Skipped if --load-partition was already used.
    pub(super) fn auto_partition_by_clock(&mut self) {
        if std::env::var("XEZIM_PARTITION_BY_CLOCK").as_deref() != Ok("1") {
            return;
        }
        if !self.edge_block_partition.is_empty() && self.edge_block_partition_count > 0 {
            // External partition file was loaded — respect it.
            return;
        }
        let max_k: u32 = std::env::var("XEZIM_PARTITION_BY_CLOCK_MAX_K")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(8);
        let n_blocks = self.edge_blocks.len();
        self.edge_block_partition = vec![0u32; n_blocks];
        let mut clock_to_part: HashMap<usize, u32> = HashMap::default();
        let mut next_part: u32 = 0;
        let mut max_used: u32 = 0;
        for (bi, block) in self.edge_blocks.iter().enumerate() {
            // Primary clock = first Posedge sensitivity. Fall back to first
            // any-edge / negedge if no posedge.
            let primary = block
                .resolved_sensitivities
                .iter()
                .find(|s| s.edge == EdgeKind::Posedge)
                .or_else(|| block.resolved_sensitivities.first())
                .map(|s| s.signal_id);
            let part = if let Some(clk) = primary {
                *clock_to_part.entry(clk).or_insert_with(|| {
                    let p = next_part;
                    next_part = (next_part + 1) % max_k;
                    p
                })
            } else {
                0
            };
            self.edge_block_partition[bi] = part;
            if part > max_used {
                max_used = part;
            }
        }
        self.edge_block_partition_count = max_used + 1;
        eprintln!(
            "[OPT] auto-partition-by-clock: {} blocks, {} unique clock domains, k={}",
            n_blocks,
            clock_to_part.len(),
            self.edge_block_partition_count
        );
    }

    /// Manual scope-based edge-block partition, selected by
    /// `XEZIM_PARTITION_SCOPES="<scope0>;<scope1>;..."`. Each edge block whose
    /// hierarchical scope equals or sits under prefix `i` is assigned partition
    /// `i`; blocks under none land in a final "rest" partition. This aligns the
    /// parallel edge dispatch with the design's structure (e.g. c910:
    /// core0 | core1 | rest) so each worker thread touches a disjoint region of
    /// the signal table — better cache locality than the generic block chunk.
    pub(super) fn auto_partition_by_scope(&mut self) {
        let spec = match std::env::var("XEZIM_PARTITION_SCOPES") {
            Ok(s) if !s.is_empty() => s,
            _ => return,
        };
        if !self.edge_block_partition.is_empty() && self.edge_block_partition_count > 0 {
            return; // already partitioned (clock auto-part or external file)
        }
        let prefixes: Vec<(String, String)> = spec
            .split(';')
            .filter(|s| !s.is_empty())
            .map(|s| (s.to_string(), format!("{}.", s)))
            .collect();
        if prefixes.is_empty() {
            return;
        }
        let rest_part = prefixes.len() as u32;
        let n_blocks = self.edge_blocks.len();
        self.edge_block_partition = vec![rest_part; n_blocks];
        let mut counts = vec![0usize; prefixes.len() + 1];
        for bi in 0..n_blocks {
            let part = match self.edge_block_scope.get(bi).and_then(|s| s.as_ref()) {
                Some(sc) => prefixes
                    .iter()
                    .position(|(p, pdot)| {
                        sc.as_str() == p.as_str() || sc.starts_with(pdot.as_str())
                    })
                    .map(|i| i as u32)
                    .unwrap_or(rest_part),
                None => rest_part,
            };
            self.edge_block_partition[bi] = part;
            counts[part as usize] += 1;
        }
        self.edge_block_partition_count = prefixes.len() as u32 + 1;
        eprintln!(
            "[OPT] auto-partition-by-scope: k={} buckets, block counts {:?}",
            self.edge_block_partition_count, counts
        );
    }

    /// Per comb entry: `CombEntry::reads_own_writes`, for the self-dependency
    /// skips of both settle loops. Called with the levels and by the canonical
    /// settle whenever the entry table changed length (first settle, cache
    /// load, checkpoint restore).
    pub(super) fn build_comb_self_exempt(&mut self) {
        self.comb_self_exempt = self
            .comb_entries
            .iter()
            .map(CombEntry::reads_own_writes)
            .collect();
        self.build_self_latch();
    }

    /// `comb_observer` for the current `comb_entries`: a level-sensitive
    /// procedural block no other entry reads a write of (`always @* assert
    /// (...) else n_err++;`, `always @(y) $display(...)`). Nothing in the
    /// settle depends on what it does, so it can wait until the rest has
    /// converged.
    pub(super) fn build_comb_observer(&mut self) {
        let offs = &self.comb_dep_offsets;
        let deps = &self.comb_dep_entries;
        self.comb_observer = (self.comb_entries.iter().enumerate())
            .map(|(i, e)| {
                // Only hold back entries that can observe transient values
                // (AST blocks, assertions/displays/fallbacks, coverage hits,
                // NBAs, or self-reading accumulators). Pure next-state
                // `always @*` / `always_comb` blocks whose writes feed only
                // flops are idempotent and settle in-place in pass 0.
                let has_side_effect = match &e.item {
                    CombItem::AlwaysBlock { .. } => true,
                    CombItem::CompiledAlwaysBlock { compiled, .. } => {
                        compiled.has_fallback
                            || e.has_unresolved_reads
                            || compiled.instructions.iter().any(|ins| {
                                matches!(
                                    ins,
                                    super::bytecode::Insn::CovHit(_)
                                        | super::bytecode::Insn::Format(..)
                                        | super::bytecode::Insn::NbaAssign(..)
                                        | super::bytecode::Insn::NbaAssignConst(..)
                                        | super::bytecode::Insn::NbaAssignRange(..)
                                        | super::bytecode::Insn::NbaAssignRangeDyn(..)
                                        | super::bytecode::Insn::NbaAssignBitDyn(..)
                                        | super::bytecode::Insn::NbaAssignArray(..)
                                        | super::bytecode::Insn::NbaAssignArrayRange(..)
                                        | super::bytecode::Insn::NbaAssignArrayRead(..)
                                )
                            })
                            || e.cold
                                .write_signal_ids
                                .iter()
                                .any(|w| e.cold.read_signal_ids.contains(w))
                    }
                    _ => false,
                };
                has_side_effect
                    && e.cold.write_signal_ids.iter().all(|&w| {
                        let w = w as usize;
                        w + 1 >= offs.len()
                            || deps[offs[w] as usize..offs[w + 1] as usize]
                                .iter()
                                .all(|&d| d as usize == i)
                    })
            })
            .collect();
        self.comb_has_observer = self.comb_observer.iter().any(|&o| o);
    }

    /// Feasibility probe for levelized / bulk-synchronous parallel settle
    /// (XEZIM_SETTLE_LEVELS=1). Assigns each comb entry a static level =
    /// longest producer chain (entries in stored topo order; cyclic back-edges
    /// ignored), then reports the per-level width distribution. WIDE levels =
    /// many mutually-independent entries that could evaluate in parallel behind
    /// a barrier; NARROW levels (long dependency chains) mean little exploitable
    /// parallelism. Static (all entries) — an upper bound on the dynamic
    /// per-pass parallelism (settle only fires triggered entries).
    pub(super) fn report_comb_levels(&mut self) {
        let n = self.comb_entries.len();
        if n == 0 {
            return;
        }
        // signal_id -> highest producer level seen so far (topo order).
        let mut sig_prod_level: HashMap<usize, u32> = HashMap::default();
        let mut unresolved = 0usize;
        self.comb_level = vec![0u32; n];
        self.comb_has_nba = vec![false; n];
        self.build_comb_self_exempt();
        self.comb_par_safe = vec![false; n];
        // Count resolved copy targets in addition to the general dependency
        // metadata, which can predate fanout lowering.
        let mut comb_writer_count: HashMap<usize, u32> = HashMap::default();
        if self.bsp_par {
            for e in &self.comb_entries {
                for &w in &e.cold.write_signal_ids {
                    *comb_writer_count.entry(w as usize).or_insert(0) += 1;
                }
                if let Some((_, dsts)) = super::isolated_gates::parallel_copy(&e.item) {
                    for &dst in dsts {
                        if !e.cold.write_signal_ids.iter().any(|&w| w as usize == dst) {
                            *comb_writer_count.entry(dst).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        for i in 0..n {
            let e = &self.comb_entries[i];
            use super::bytecode::Insn;
            if let CombItem::CompiledContAssign { compiled, .. }
            | CombItem::CompiledAlwaysBlock { compiled, .. } = &e.item
            {
                self.comb_has_nba[i] = compiled.instructions.iter().any(|ins| {
                    matches!(ins,
                        Insn::NbaAssign(..)
                        | Insn::NbaAssignConst(..)
                        | Insn::NbaAssignRange(..)
                        | Insn::NbaAssignRangeDyn(..)
                        | Insn::NbaAssignBitDyn(..)
                        | Insn::NbaAssignArray(..)
                        | Insn::NbaAssignArrayRange(..)
                        | Insn::NbaAssignArrayRead(..)
                    )
                });
            }
            if e.has_unresolved_reads {
                unresolved += 1;
            }
            let mut lvl = 0u32;
            for &rs in &e.cold.read_signal_ids {
                if let Some(&pl) = sig_prod_level.get(&(rs as usize)) {
                    if pl + 1 > lvl {
                        lvl = pl + 1;
                    }
                }
            }
            let copy = self.bsp_par.then(|| super::isolated_gates::parallel_copy(&e.item)).flatten();
            if let Some((src, dsts)) = copy {
                if let Some(&producer) = sig_prod_level.get(&src) {
                    lvl = lvl.max(producer + 1);
                }
                for &dst in dsts {
                    let producer = sig_prod_level.entry(dst).or_insert(0);
                    *producer = (*producer).max(lvl);
                }
            }
            for &ws in &e.cold.write_signal_ids {
                let producer = sig_prod_level.entry(ws as usize).or_insert(0);
                *producer = (*producer).max(lvl);
            }
            self.comb_level[i] = lvl;
        }
        if self.bsp_par {
            // Back-edges ignored during level assignment also stay serial.
            for (i, e) in self.comb_entries.iter().enumerate() {
                let Some((src, dsts)) = super::isolated_gates::parallel_copy(&e.item) else {
                    continue;
                };
                let read_before = |id| {
                    sig_prod_level.get(&id).is_none_or(|&producer| producer < self.comb_level[i])
                };
                self.comb_par_safe[i] = !e.has_unresolved_reads
                    && dsts.iter().all(|dst| comb_writer_count.get(dst) == Some(&1))
                    && read_before(src)
                    && e.cold.read_signal_ids.iter().all(|&id| read_before(id as usize));
            }
        }
        if std::env::var_os("XEZIM_SETTLE_LEVELS").is_none() {
            return; // levels computed/stored; skip the diagnostic print
        }
        // Diagnostic: comb entries whose compiled body contains NBA insns.
        // The isolated settle eval drops these (deferred) → BSP divergence
        // candidate. If c910 has them and c906/static don't, that's the bug.
        {
            use super::bytecode::Insn;
            let mut nba_blocks = 0usize;
            for e in &self.comb_entries {
                let cb = match &e.item {
                    CombItem::CompiledContAssign { compiled, .. }
                    | CombItem::CompiledAlwaysBlock { compiled, .. } => compiled,
                    _ => continue,
                };
                if cb.instructions.iter().any(|i| {
                    matches!(
                        i,
                        Insn::NbaAssign(..)
                            | Insn::NbaAssignConst(..)
                            | Insn::NbaAssignRange(..)
                            | Insn::NbaAssignRangeDyn(..)
                            | Insn::NbaAssignBitDyn(..)
                            | Insn::NbaAssignArray(..)
                            | Insn::NbaAssignArrayRange(..)
                            | Insn::NbaAssignArrayRead(..)
                    )
                }) {
                    nba_blocks += 1;
                }
            }
            eprintln!(
                "[SETTLE-LEVELS] comb entries with NBA insns (dropped by isolated eval): {}",
                nba_blocks
            );
        }
        let level = &self.comb_level;
        let max_level = level.iter().copied().max().unwrap_or(0);
        let num_levels = max_level as usize + 1;
        let mut width = vec![0usize; num_levels];
        for &l in level.iter() {
            width[l as usize] += 1;
        }
        let max_width = width.iter().copied().max().unwrap_or(0);
        let avg_width = n as f64 / num_levels as f64;
        // Parallelizable mass: entries in levels wide enough to amortize a
        // per-level barrier.
        let mass_ge = |t: usize| -> usize { width.iter().filter(|&&w| w >= t).sum() };
        eprintln!(
            "[SETTLE-LEVELS] {} entries, {} levels, max_width={}, avg_width={:.1}, unresolved(always-fire)={} ({:.0}%)",
            n,
            num_levels,
            max_width,
            avg_width,
            unresolved,
            100.0 * unresolved as f64 / n as f64
        );
        eprintln!(
            "[SETTLE-LEVELS] entries in levels of width >=16: {} ({:.0}%), >=64: {} ({:.0}%), >=256: {} ({:.0}%)",
            mass_ge(16),
            100.0 * mass_ge(16) as f64 / n as f64,
            mass_ge(64),
            100.0 * mass_ge(64) as f64 / n as f64,
            mass_ge(256),
            100.0 * mass_ge(256) as f64 / n as f64,
        );
    }

    /// Scope an edge block's fallback statements run under: the block's own
    /// inlining scope, else the instance prefix of its first sensitivity.
    /// Shared by the `edge_block_scope` table and the native compile of the
    /// block, so `%m`, bare names and `%t` agree between the two paths.
    pub(super) fn edge_block_scope_for(&self, idx: usize) -> Option<String> {
        self.edge_blocks.get(idx).and_then(|b| {
            if !b.scope.is_empty() {
                Some(b.scope.clone())
            } else {
                b.resolved_sensitivities
                    .first()
                    .and_then(|sid| self.name_opt(sid.signal_id))
                    .map(|full| {
                        full.rsplit_once('.')
                            .map(|(p, _)| p.to_string())
                            .unwrap_or_else(|| self.module.name.clone())
                    })
            }
        })
    }

    pub(super) fn dump_cycle_census(&self) {
        let mode = match std::env::var("XEZIM_CYCLE_CENSUS") {
            Ok(v) => v,
            Err(_) => return,
        };
        use super::bytecode::Insn;
        let n = self.comb_entries.len();
        type Rng = (usize, u32, u32); // (signal, lo, hi) inclusive; whole = (0, u32::MAX)
        let whole = |sig: usize| -> Rng { (sig, 0, u32::MAX) };
        let bref = |r: &BitRef| -> Rng { (r.sig_id as usize, r.bit, r.bit) };
        // per entry: (reads, writes) with bit ranges where the item knows them
        let mut reads: Vec<Vec<Rng>> = Vec::with_capacity(n);
        let mut writes: Vec<Vec<Rng>> = Vec::with_capacity(n);
        let mut ranged_entries = 0usize;
        for ent in &self.comb_entries {
            let mut r: Vec<Rng> = Vec::new();
            let mut w: Vec<Rng> = Vec::new();
            let mut ranged = false;
            match &ent.item {
                CombItem::FusedGate { op } => {
                    ranged = true;
                    match op {
                        FusedGate::Buf1 { dst, src, .. } => {
                            w.push(bref(dst));
                            r.push(bref(src));
                        }
                        FusedGate::Bin2 { dst, a, b, .. } => {
                            w.push(bref(dst));
                            r.push(bref(a));
                            r.push(bref(b));
                        }
                        FusedGate::Mux2 { dst, s, t, e, .. } => {
                            w.push(bref(dst));
                            r.push(bref(s));
                            r.push(bref(t));
                            r.push(bref(e));
                        }
                        FusedGate::UdpLut3 {
                            dst,
                            inputs,
                            input_count,
                            ..
                        } => {
                            w.push(bref(dst));
                            for i in 0..(*input_count as usize).min(3) {
                                r.push(bref(&inputs[i]));
                            }
                        }
                        FusedGate::UdpCombLut { dst, inputs, .. } => {
                            w.push(bref(dst));
                            for b in inputs.iter() {
                                r.push(bref(b));
                            }
                        }
                        #[allow(unreachable_patterns)]
                        _ => {
                            ranged = false;
                        }
                    }
                }
                CombItem::Udp { idx } => {
                    ranged = true;
                    let u = &self.udp_runtime[*idx];
                    w.push(bref(&u.out_ref));
                    for i in &u.in_refs {
                        r.push(bref(i));
                    }
                }
                CombItem::CompiledContAssign { compiled }
                | CombItem::CompiledAlwaysBlock { compiled, .. } => {
                    ranged = true;
                    // whole-signal loads/stores of a signal override its ranged forms
                    for insn in &compiled.instructions {
                        match insn {
                            Insn::LoadSignal(_, s) => r.push(whole(*s as usize)), Insn::LoadSignalSigned(_, s) => r.push(whole(*s as usize)), Insn::BranchIfSignalFalse(s, _, _) => r.push(whole(*s as usize)),
                            Insn::LoadSignalRange(b_load_signal_range2) => {let (_, s, l, rr) = (&b_load_signal_range2.dest, &b_load_signal_range2.signal_id, &b_load_signal_range2.left, &b_load_signal_range2.right);
                                r.push((*s as usize, (*l).min(*rr), (*l).max(*rr)))
                            }
                            Insn::LoadSignalBit(_, s, bit) => r.push((*s as usize, *bit, *bit)),
                            Insn::NbaAssignArrayRead(b_nba_assign_array_read3) => {let (dst, _, src, _) = (&b_nba_assign_array_read3.dst_sig, &b_nba_assign_array_read3.array, &b_nba_assign_array_read3.idx_sig, &b_nba_assign_array_read3.width);
                                w.push(whole(*dst as usize));
                                r.push(whole(*src as usize));
                            }
                            Insn::BlockingAssignDelayedReg(d) => w.push(whole(d.signal_id as usize)),
                            Insn::BlockingAssignDelayedSliceReg(d) => {
                                w.push(whole(d.signal_id as usize))
                            }
                            Insn::BlockingAssign(s, _, _) => w.push(whole(*s as usize)), Insn::BlockingAssignDelayed(b_blocking_assign_delayed) => { let (s, _, _) = (&b_blocking_assign_delayed.signal_id, &b_blocking_assign_delayed.value_reg, &b_blocking_assign_delayed.delay); w.push(whole(*s as usize)) }, Insn::NbaAssign(s, _, _) => w.push(whole(*s as usize)), Insn::NbaAssignConst(b_nba_assign_const3) => { let (s, _, _) = (&b_nba_assign_const3.signal_id, &b_nba_assign_const3.val, &b_nba_assign_const3.width); w.push(whole(*s as usize)) }, Insn::BlockingAssignString(s, _) => w.push(whole(*s as usize)), Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (s, _, _, _) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); w.push(whole(*s as usize)) }, Insn::NbaAssignBitDyn(s, _, _) => w.push(whole(*s as usize)), Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (s, _, _, _) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); w.push(whole(*s as usize)) }, Insn::BlockingAssignBitDyn(s, _, _) => w.push(whole(*s as usize)),
                            Insn::BlockingAssignRange(b_blocking_assign_range) => { let (s, hi, lo, _) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg); {
                                w.push((*s as usize, (*lo).min(*hi), (*lo).max(*hi)))
                            } }, Insn::NbaAssignRange(b_nba_assign_range3) => { let (s, hi, lo, _) = (&b_nba_assign_range3.signal_id, &b_nba_assign_range3.hi, &b_nba_assign_range3.lo, &b_nba_assign_range3.value_reg); {
                                w.push((*s as usize, (*lo).min(*hi), (*lo).max(*hi)))
                            } }
                            _ => {}
                        }
                    }
                    // any signal in the cold sets that the scan did not see at all: keep whole
                    for &sid in &ent.cold.read_signal_ids {
                        let sid = sid as usize;
                        if !r.iter().any(|x| x.0 == sid) {
                            r.push(whole(sid));
                        }
                    }
                    for &sid in &ent.cold.write_signal_ids {
                        let sid = sid as usize;
                        if !w.iter().any(|x| x.0 == sid) {
                            w.push(whole(sid));
                        }
                    }
                }
                _ => {}
            }
            if !ranged {
                r = ent.cold.read_signal_ids.iter().map(|&s| whole(s as usize)).collect();
                w = ent
                    .cold
                    .write_signal_ids
                    .iter()
                    .map(|&s| whole(s as usize))
                    .collect();
            } else {
                ranged_entries += 1;
            }
            reads.push(r);
            writes.push(w);
        }
        // readers index: signal -> entries reading it (from the settle CSR)
        let dependents = |sig: usize| -> &[u32] {
            if sig + 1 < self.comb_dep_offsets.len() {
                &self.comb_dep_entries
                    [self.comb_dep_offsets[sig] as usize..self.comb_dep_offsets[sig + 1] as usize]
            } else {
                &[]
            }
        };
        let overlaps = |a: &Rng, b: &Rng| -> bool { a.0 == b.0 && a.1 <= b.2 && b.1 <= a.2 };
        let succ = |e: usize| -> Vec<usize> {
            let mut out: Vec<usize> = Vec::new();
            for wr in &writes[e] {
                for &d in dependents(wr.0) {
                    let d = d as usize;
                    if reads[d].iter().any(|rd| overlaps(wr, rd)) {
                        out.push(d);
                    }
                }
            }
            out.sort_unstable();
            out.dedup();
            out
        };
        // iterative Tarjan
        let mut index = vec![u32::MAX; n];
        let mut low = vec![0u32; n];
        let mut on_stack = vec![false; n];
        let mut stack: Vec<usize> = Vec::new();
        let mut next_index = 0u32;
        let mut scc_sizes: Vec<usize> = Vec::new();
        let mut in_scc = vec![false; n];
        let mut self_loop = vec![false; n];
        for root in 0..n {
            if index[root] != u32::MAX {
                continue;
            }
            let mut work: Vec<(usize, Vec<usize>, usize)> = vec![(root, succ(root), 0)];
            index[root] = next_index;
            low[root] = next_index;
            next_index += 1;
            stack.push(root);
            on_stack[root] = true;
            while let Some((v, succs, pos)) = work.last_mut() {
                let v = *v;
                if *pos < succs.len() {
                    let w = succs[*pos];
                    *pos += 1;
                    if w == v {
                        self_loop[v] = true;
                        continue;
                    }
                    if index[w] == u32::MAX {
                        index[w] = next_index;
                        low[w] = next_index;
                        next_index += 1;
                        stack.push(w);
                        on_stack[w] = true;
                        let sw = succ(w);
                        work.push((w, sw, 0));
                    } else if on_stack[w] {
                        low[v] = low[v].min(index[w]);
                    }
                } else {
                    work.pop();
                    if let Some(&(u, _, _)) = work.last() {
                        low[u] = low[u].min(low[v]);
                    }
                    if low[v] == index[v] {
                        let mut members: Vec<usize> = Vec::new();
                        loop {
                            let w = stack.pop().unwrap();
                            on_stack[w] = false;
                            members.push(w);
                            if w == v {
                                break;
                            }
                        }
                        if members.len() > 1 {
                            scc_sizes.push(members.len());
                            if members.len() >= 32 && mode == "2" {
                                let mut wsigs: HashMap<usize, usize> = HashMap::default();
                                for &m in &members {
                                    for wr in &writes[m] {
                                        *wsigs.entry(wr.0).or_insert(0) += 1;
                                    }
                                }
                                let mut ws: Vec<(usize, usize)> = wsigs.into_iter().collect();
                                ws.sort_by(|a, b| b.1.cmp(&a.1));
                                let names: Vec<String> = ws
                                    .iter()
                                    .take(3)
                                    .map(|(id, c)| format!("{}x{}", c, self.name_for_id(*id)))
                                    .collect();
                                eprintln!(
                                    "[CYCLE]   SCC size {}: distinct written signals {}; top {:?}",
                                    members.len(),
                                    ws.len(),
                                    names
                                );
                                if members.len() == 64 {
                                    let m = members[0];
                                    let kind = match &self.comb_entries[m].item {
                                        CombItem::ContAssign { .. } => "ContAssign",
                                        CombItem::CompiledContAssign { .. } => "CompiledContAssign",
                                        CombItem::AlwaysBlock { .. } => "AlwaysBlock",
                                        CombItem::CompiledAlwaysBlock { .. } => {
                                            "CompiledAlwaysBlock"
                                        }
                                        CombItem::FusedGate { .. } => "FusedGate",
                                        CombItem::VectorGate { .. } => "VectorGate",
                                        CombItem::ScatterGate { .. } => "ScatterGate",
                                        CombItem::Udp { .. } => "Udp",
                                        _ => "other",
                                    };
                                    let insns: Vec<String> = match &self.comb_entries[m].item {
                                        CombItem::CompiledContAssign { compiled }
                                        | CombItem::CompiledAlwaysBlock { compiled, .. } => {
                                            compiled
                                                .instructions
                                                .iter()
                                                .take(40)
                                                .map(|i| format!("{:?}", i))
                                                .collect()
                                        }
                                        _ => Vec::new(),
                                    };
                                    let rn: Vec<String> = reads[m]
                                        .iter()
                                        .map(|r| {
                                            format!("{}[{}:{}]", self.name_for_id(r.0), r.2, r.1)
                                        })
                                        .collect();
                                    let wn: Vec<String> = writes[m]
                                        .iter()
                                        .map(|r| {
                                            format!("{}[{}:{}]", self.name_for_id(r.0), r.2, r.1)
                                        })
                                        .collect();
                                    eprintln!(
                                        "[CYCLE]     member kind={} reads={:?} writes={:?}",
                                        kind, rn, wn
                                    );
                                    for i in insns {
                                        eprintln!("[CYCLE]       {}", &i[..i.len().min(110)]);
                                    }
                                }
                            }
                            for m in members {
                                in_scc[m] = true;
                            }
                        }
                    }
                }
            }
        }
        let latches = self_loop.iter().filter(|&&b| b).count();
        let in_scc_n = in_scc.iter().filter(|&&b| b).count();
        let excl = (0..n).filter(|&e| self_loop[e] || in_scc[e]).count();
        scc_sizes.sort_unstable_by(|a, b| b.cmp(a));
        eprintln!(
            "[CYCLE] comb entries={} ranged-tracked={} ({:.1}%) non-trivial SCCs={} entries-in-SCC={} ({:.2}%) largest={:?}",
            n,
            ranged_entries,
            100.0 * ranged_entries as f64 / n.max(1) as f64,
            scc_sizes.len(),
            in_scc_n,
            100.0 * in_scc_n as f64 / n.max(1) as f64,
            &scc_sizes[..scc_sizes.len().min(8)]
        );
        eprintln!(
            "[CYCLE] self-looping entries={} ; single-pass exclusion set (SCC ∪ self-loop) = {} entries ({:.2}%)",
            latches,
            excl,
            100.0 * excl as f64 / n.max(1) as f64
        );
        let mut written = vec![false; self.signal_table.len()];
        for ent in &self.comb_entries {
            for &w in &ent.cold.write_signal_ids {
                let w = w as usize;
                if w < written.len() {
                    written[w] = true;
                }
            }
        }
        let derived = self
            .edge_blocks
            .iter()
            .filter(|eb| {
                eb.resolved_sensitivities
                    .first()
                    .is_some_and(|s| written.get(s.signal_id).copied().unwrap_or(false))
            })
            .count();
        eprintln!(
            "[CYCLE] edge blocks={} clocked by a comb-written (derived/gated) signal={} ({:.1}%)",
            self.edge_blocks.len(),
            derived,
            100.0 * derived as f64 / self.edge_blocks.len().max(1) as f64
        );
    }

    pub(super) fn dump_island_census(&self) {
        if std::env::var("XEZIM_ISLAND_CENSUS").is_err() {
            return;
        }
        use std::collections::HashMap;
        // 1. Group edge blocks by their first edge-sensitive signal (the
        // clock). Multi-sensitivity blocks (async reset) count under their
        // clock terminal.
        let mut domains: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, eb) in self.edge_blocks.iter().enumerate() {
            if let Some(s) = eb.resolved_sensitivities.first() {
                domains.entry(s.signal_id as u32).or_default().push(i);
            }
        }
        // Gated-clock conversion, census form: resolve every derived clock
        // back to its ROOT by walking single-writer comb entries (buffers,
        // ICG cells, clock muxes). The parent of a derived clock is the read
        // that is itself a clock (used as an edge sensitivity or another
        // step on the path); the rest of the reads are ENABLES — data, in
        // the island's terms. This is what the reference's optimizer does
        // implicitly: its merged process runs on the root clock. First
        // census on c906 showed why this phase is REQUIRED: 760 raw
        // domains, largest only 180 blocks — the ICG fabric fragments
        // everything until clocks are rooted.
        let is_clock: std::collections::HashSet<u32> = domains.keys().copied().collect();
        let mut writer_of: HashMap<u32, usize> = HashMap::new();
        for (e, ent) in self.comb_entries.iter().enumerate() {
            for &w in &ent.cold.write_signal_ids {
                writer_of.entry(w as u32).or_insert(e);
            }
        }
        let resolve_root = |mut c: u32| -> u32 {
            for _ in 0..64 {
                let Some(&e) = writer_of.get(&c) else {
                    return c;
                };
                let ent = &self.comb_entries[e];
                // Parent = a read that is itself a clock; otherwise the sole
                // read (pure buffer/inverter); otherwise stop (c is a root
                // that happens to be comb-driven).
                let mut parent = None;
                for &r in &ent.cold.read_signal_ids {
                    if is_clock.contains(&(r as u32)) && r as u32 != c {
                        parent = Some(r as u32);
                        break;
                    }
                }
                if parent.is_none() && ent.cold.read_signal_ids.len() == 1 {
                    parent = Some(ent.cold.read_signal_ids[0] as u32);
                }
                match parent {
                    Some(p) if p != c => c = p,
                    _ => return c,
                }
            }
            c
        };
        let mut rooted: HashMap<u32, usize> = HashMap::new();
        for (&clk, blocks) in &domains {
            *rooted.entry(resolve_root(clk)).or_default() += blocks.len();
        }
        let mut rdom: Vec<(u32, usize)> = rooted.into_iter().collect();
        rdom.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        eprintln!(
            "[ISLAND] rooted domains: {} (from {} raw); top:",
            rdom.len(),
            domains.len()
        );
        for &(sig, n) in rdom.iter().take(5) {
            eprintln!(
                "[ISLAND]   root {} ({}): {} edge blocks",
                sig,
                self.name_opt(sig as usize).unwrap_or("?"),
                n
            );
        }
        let mut dom: Vec<(u32, usize)> = domains.iter().map(|(k, v)| (*k, v.len())).collect();
        dom.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        eprintln!("[ISLAND] {} raw clock domain(s); top:", dom.len());
        for &(sig, n) in dom.iter().take(4) {
            eprintln!(
                "[ISLAND]   clock {} ({}): {} edge blocks",
                sig,
                self.name_opt(sig as usize).unwrap_or("?"),
                n
            );
        }
        // Cone analysis at ROOTED scope: members = every edge block whose
        // raw clock resolves to the dominant root. (The raw-domain cone was
        // 1.9% on c906; the rooted domain covers 94% of edge blocks.)
        let Some(&(top_root, _)) = rdom.first() else {
            return;
        };
        let members: Vec<usize> = domains
            .iter()
            .filter(|(clk, _)| resolve_root(**clk) == top_root)
            .flat_map(|(_, v)| v.iter().copied())
            .collect();
        let members = &members;
        // 2. Domain flop outputs: write targets of the domain's COMPILED
        // edge blocks (scan insns; uncompiled blocks counted separately).
        let num_signals = self.signal_table.len();
        let mut flop_out: Vec<bool> = vec![false; num_signals];
        let mut uncompiled = 0usize;
        for &i in members {
            let Some(Some(cb)) = self.compiled_edge_blocks.get(i) else {
                uncompiled += 1;
                continue;
            };
            use super::bytecode::Insn as I;
            for insn in cb.instructions.iter() {
                match insn {
                    I::BlockingAssign(s, ..) => {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    }, I::NbaAssign(s, ..) => {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    }, I::NbaAssignConst(b_nba_assign_const4) => { let (s, _, _) = (&b_nba_assign_const4.signal_id, &b_nba_assign_const4.val, &b_nba_assign_const4.width); {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    } }, I::BlockingAssignRange(b_blocking_assign_range1) => { let (s, _, _, _) = (&b_blocking_assign_range1.signal_id, &b_blocking_assign_range1.hi, &b_blocking_assign_range1.lo, &b_blocking_assign_range1.value_reg); {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    } }, I::NbaAssignRange(b_nba_assign_range4) => { let (s, _, _, _) = (&b_nba_assign_range4.signal_id, &b_nba_assign_range4.hi, &b_nba_assign_range4.lo, &b_nba_assign_range4.value_reg); {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    } }, I::BlockingAssignRangeDyn(b_blocking_assign_range_dyn1) => { let (s, _, _, _) = (&b_blocking_assign_range_dyn1.signal_id, &b_blocking_assign_range_dyn1.hi_reg, &b_blocking_assign_range_dyn1.lo_reg, &b_blocking_assign_range_dyn1.value_reg); {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    } }, I::NbaAssignRangeDyn(b_nba_assign_range_dyn1) => { let (s, _, _, _) = (&b_nba_assign_range_dyn1.signal_id, &b_nba_assign_range_dyn1.hi_reg, &b_nba_assign_range_dyn1.lo_reg, &b_nba_assign_range_dyn1.value_reg); {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    } }, I::BlockingAssignBitDyn(s, ..) => {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    }, I::NbaAssignBitDyn(s, ..) => {
                        if (*s as usize) < num_signals {
                            flop_out[*s as usize] = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        // 3. Comb cone: closure of comb entries triggered (transitively) by
        // domain flop outputs, via the dependency CSR.
        let mut in_cone: Vec<bool> = vec![false; self.comb_entries.len()];
        let mut frontier: Vec<usize> = Vec::new();
        let dep_off = &self.comb_dep_offsets;
        let dep_ent = &self.comb_dep_entries;
        let push_readers = |sig: usize, frontier: &mut Vec<usize>, in_cone: &mut Vec<bool>| {
            if sig + 1 < dep_off.len() {
                for &e in &dep_ent[dep_off[sig] as usize..dep_off[sig + 1] as usize] {
                    let e = e as usize;
                    if !in_cone[e] {
                        in_cone[e] = true;
                        frontier.push(e);
                    }
                }
            }
        };
        for sig in 0..num_signals {
            if flop_out[sig] {
                push_readers(sig, &mut frontier, &mut in_cone);
            }
        }
        let mut cone_writes: Vec<bool> = vec![false; num_signals];
        while let Some(e) = frontier.pop() {
            for &w in &self.comb_entries[e].cold.write_signal_ids {
                let w = w as usize;
                if w < num_signals && !cone_writes[w] {
                    cone_writes[w] = true;
                    push_readers(w, &mut frontier, &mut in_cone);
                }
            }
        }
        let cone_n = in_cone.iter().filter(|&&b| b).count();
        // 4. Boundary inputs: read by cone entries, not written by cone or
        // domain flops. Internal: written inside, and named vs unnamed
        // (named = observed under a dump).
        let mut reads_outside = 0usize;
        let mut internal_named = 0usize;
        let mut internal_unnamed = 0usize;
        let mut width_excluded = 0usize;
        let mut seen_read: Vec<bool> = vec![false; num_signals];
        for (e, &inc) in in_cone.iter().enumerate() {
            if !inc {
                continue;
            }
            let ent = &self.comb_entries[e];
            let mut wide = false;
            for &r in &ent.cold.read_signal_ids {
                let r = r as usize;
                if r < num_signals {
                    if self.signal_widths[r] > 64 {
                        wide = true;
                    }
                    if !seen_read[r] {
                        seen_read[r] = true;
                        if !cone_writes[r] && !flop_out[r] {
                            reads_outside += 1;
                        }
                    }
                }
            }
            for &w in &ent.cold.write_signal_ids {
                let w = w as usize;
                if w < num_signals && self.signal_widths[w] > 64 {
                    wide = true;
                }
            }
            if wide {
                width_excluded += 1;
            }
        }
        for sig in 0..num_signals {
            if cone_writes[sig] {
                if self.name_opt(sig).map(|n| !n.is_empty()).unwrap_or(false) {
                    internal_named += 1;
                } else {
                    internal_unnamed += 1;
                }
            }
        }
        eprintln!(
            "[ISLAND] top domain: {} edge blocks ({} uncompiled/unanalyzed), {} flop-out signals",
            members.len(),
            uncompiled,
            flop_out.iter().filter(|&&b| b).count()
        );
        eprintln!(
            "[ISLAND] comb cone: {} of {} entries ({:.1}%); {} width-excluded (>64-bit) ({:.1}%)",
            cone_n,
            self.comb_entries.len(),
            100.0 * cone_n as f64 / self.comb_entries.len().max(1) as f64,
            width_excluded,
            100.0 * width_excluded as f64 / cone_n.max(1) as f64
        );
        eprintln!(
            "[ISLAND] boundary inputs: {}; cone-internal signals: {} named (dump-observed) + {} unnamed",
            reads_outside, internal_named, internal_unnamed
        );
    }

    /// Phase-2 census (`XEZIM_CHAIN_CENSUS=1`): size the single-fanout
    /// chain opportunity. A chain link is a comb entry ALL of whose written
    /// signals are read by exactly one entry (the next link) — the whole
    /// chain co-activates by construction, so fusing it into one compiled
    /// body has zero recompute waste at ANY activity factor (the defect
    /// that killed region fusion, twice). Weighted by dynamic eval counts
    /// when `XEZIM_COMB_PATHS`/profiling counters are populated.
    /// Co-activation census report: per entry, the BEST predecessor edge's
    /// same-slot ratio (co-evals / entry evals), weighted by dynamic evals.
    /// The ">=0.9 coverage" number is the fraction of all evaluation work
    /// that convex clustering can absorb with <=10% waste — the go/no-go
    /// for fanout-inclusive supernode fusion.
    pub(super) fn dump_coact_census(&self) {
        if !self.coact_enabled || self.prof_entry_counts.is_empty() {
            return;
        }
        let n = self.comb_entries.len();
        let mut buckets = [0u64; 6]; // <0.5, 0.5-0.7, 0.7-0.9, 0.9-0.99, >=0.99, no-pred
        let mut bucket_evals = [0u64; 6];
        let tot: u64 = self.prof_entry_counts.iter().sum();
        for e in 0..n {
            let evals = self.prof_entry_counts.get(e).copied().unwrap_or(0);
            if evals == 0 {
                continue;
            }
            let lo = self.coact_pred_off[e] as usize;
            let hi = self.coact_pred_off[e + 1] as usize;
            let best = self.coact_edge_count[lo..hi]
                .iter()
                .max()
                .copied()
                .unwrap_or(0);
            let b = if hi == lo {
                5
            } else {
                let r = best as f64 / evals as f64;
                if r >= 0.99 {
                    4
                } else if r >= 0.9 {
                    3
                } else if r >= 0.7 {
                    2
                } else if r >= 0.5 {
                    1
                } else {
                    0
                }
            };
            buckets[b] += 1;
            bucket_evals[b] += evals;
        }
        eprintln!(
            "[COACT] best-pred same-slot ratio, entries: <0.5:{} 0.5-0.7:{} 0.7-0.9:{} 0.9-0.99:{} >=0.99:{} no-pred:{}",
            buckets[0], buckets[1], buckets[2], buckets[3], buckets[4], buckets[5]
        );
        let pct = |x: u64| 100.0 * x as f64 / tot.max(1) as f64;
        eprintln!(
            "[COACT] dynamic-eval share: <0.5:{:.1}% 0.5-0.7:{:.1}% 0.7-0.9:{:.1}% 0.9-0.99:{:.1}% >=0.99:{:.1}% no-pred:{:.1}%",
            pct(bucket_evals[0]),
            pct(bucket_evals[1]),
            pct(bucket_evals[2]),
            pct(bucket_evals[3]),
            pct(bucket_evals[4]),
            pct(bucket_evals[5])
        );
        eprintln!(
            "[COACT] clusterable (ratio>=0.9): {:.1}% of dynamic evals; with 0.7+: {:.1}%",
            pct(bucket_evals[3] + bucket_evals[4]),
            pct(bucket_evals[2] + bucket_evals[3] + bucket_evals[4])
        );
        // PGO handoff: dump per-edge ratios so a later run can drive region
        // fusion from measured co-activation instead of blind adjacency.
        if let Ok(path) = std::env::var("XEZIM_COACT_FILE") {
            use std::fmt::Write as _;
            let mut out = String::new();
            let _ = writeln!(out, "entries {n}");
            for e in 0..n {
                let evals = self.prof_entry_counts.get(e).copied().unwrap_or(0);
                if evals == 0 {
                    continue;
                }
                let lo = self.coact_pred_off[e] as usize;
                let hi = self.coact_pred_off[e + 1] as usize;
                for k in lo..hi {
                    let r = self.coact_edge_count[k] as f64 / evals as f64;
                    if r >= 0.5 {
                        let _ = writeln!(out, "{e} {} {:.3}", self.coact_pred_ent[k], r);
                    }
                }
            }
            match std::fs::write(&path, out) {
                Ok(()) => eprintln!("[COACT] edge file written: {path}"),
                Err(e) => eprintln!("[COACT] edge file write FAILED ({path}): {e}"),
            }
        }
    }

    pub(super) fn dump_chain_census(&self) {
        if std::env::var("XEZIM_CHAIN_CENSUS").is_err() {
            return;
        }
        let n = self.comb_entries.len();
        let num_signals = self.signal_table.len();
        // reader count per signal from the dep CSR; the unique reader when
        // count == 1.
        let dep_off = &self.comb_dep_offsets;
        let dep_ent = &self.comb_dep_entries;
        let reader_of = |sig: usize| -> Option<usize> {
            if sig + 1 >= dep_off.len() {
                return None;
            }
            let lo = dep_off[sig] as usize;
            let hi = dep_off[sig + 1] as usize;
            if hi - lo == 1 {
                Some(dep_ent[lo] as usize)
            } else {
                None
            }
        };
        // next[e] = the single successor entry when EVERY signal e writes is
        // read by exactly that one entry (and nothing else). pred-count to
        // find chain heads.
        let mut next: Vec<u32> = vec![u32::MAX; n];
        let mut npred: Vec<u32> = vec![0; n];
        for (e, ent) in self.comb_entries.iter().enumerate() {
            if ent.cold.write_signal_ids.is_empty() {
                continue;
            }
            let mut succ: Option<usize> = None;
            let mut ok = true;
            for &w in &ent.cold.write_signal_ids {
                let w = w as usize;
                if w >= num_signals {
                    ok = false;
                    break;
                }
                match (reader_of(w), succ) {
                    (Some(r), None) if r != e => succ = Some(r),
                    (Some(r), Some(p)) if r == p => {}
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                if let Some(r) = succ {
                    next[e] = r as u32;
                    npred[r] += 1;
                }
            }
        }
        // Walk chains from heads (a linked entry whose predecessor count via
        // `next` is 0 or ambiguous). Only single-pred nodes extend a chain.
        let mut in_chain: Vec<bool> = vec![false; n];
        let mut lens: Vec<usize> = Vec::new();
        let mut linked = 0usize;
        for e in 0..n {
            if next[e] != u32::MAX {
                linked += 1;
            }
        }
        for e in 0..n {
            if next[e] == u32::MAX || in_chain[e] {
                continue;
            }
            // head: nobody chains INTO e, or the predecessor is shared
            if npred[e] == 1 {
                continue; // interior; will be covered from its head
            }
            let mut len = 0usize;
            let mut cur = e;
            while cur < n && next[cur] != u32::MAX && !in_chain[cur] {
                in_chain[cur] = true;
                len += 1;
                let nx = next[cur] as usize;
                if npred[nx] != 1 {
                    break; // next node has other chain-predecessors
                }
                cur = nx;
            }
            if len >= 2 {
                lens.push(len);
            }
        }
        let covered: usize = lens.iter().sum();
        let mut hist = [0usize; 6]; // 2-3, 4-7, 8-15, 16-31, 32-63, 64+
        for &l in &lens {
            let b = match l {
                0..=3 => 0,
                4..=7 => 1,
                8..=15 => 2,
                16..=31 => 3,
                32..=63 => 4,
                _ => 5,
            };
            hist[b] += 1;
        }
        // Dynamic coverage when eval counters exist.
        let dyn_cov = if self.prof_entry_counts.len() == n {
            let tot: u64 = self.prof_entry_counts.iter().sum();
            let cov: u64 = (0..n)
                .filter(|&e| in_chain[e])
                .map(|e| self.prof_entry_counts[e])
                .sum();
            Some((cov, tot))
        } else {
            None
        };
        eprintln!(
            "[CHAIN] entries={} single-successor-linked={} in-chains(len>=2)={} ({:.1}%) chains={}",
            n,
            linked,
            covered,
            100.0 * covered as f64 / n.max(1) as f64,
            lens.len()
        );
        eprintln!(
            "[CHAIN] length histogram 2-3:{} 4-7:{} 8-15:{} 16-31:{} 32-63:{} 64+:{} max={}",
            hist[0],
            hist[1],
            hist[2],
            hist[3],
            hist[4],
            hist[5],
            lens.iter().max().copied().unwrap_or(0)
        );
        if let Some((cov, tot)) = dyn_cov {
            eprintln!(
                "[CHAIN] dynamic eval coverage: {} of {} ({:.1}%)",
                cov,
                tot,
                100.0 * cov as f64 / tot.max(1) as f64
            );
        }
    }

    pub(super) fn dump_template_census(&self) {
        if std::env::var("XEZIM_TEMPLATE_CENSUS").is_err() {
            return;
        }
        // (hash) -> (block count, total dyn execs, total insns exec'd, sample scope, insn len)
        struct T {
            blocks: u64,
            execs: u64,
            insn_execs: u64,
            len: usize,
            sample: String,
        }
        let mut map: HashMap<u64, T> = HashMap::default();
        let mut total_execs: u64 = 0;
        let mut total_insn_execs: u64 = 0;
        let mut add =
            |map: &mut HashMap<u64, T>, hash: u64, execs: u64, len: usize, sample: &str| {
                total_execs += execs;
                total_insn_execs += execs * len as u64;
                let e = map.entry(hash).or_insert_with(|| T {
                    blocks: 0,
                    execs: 0,
                    insn_execs: 0,
                    len,
                    sample: sample.to_string(),
                });
                e.blocks += 1;
                e.execs += execs;
                e.insn_execs += execs * len as u64;
            };
        for (eidx, entry) in self.comb_entries.iter().enumerate() {
            let cb = match &entry.item {
                CombItem::CompiledContAssign { compiled, .. }
                | CombItem::CompiledAlwaysBlock { compiled, .. } => compiled,
                _ => continue,
            };
            let execs: u64 = self
                .comb_path_counts
                .get(eidx)
                .map(|c| c.iter().sum())
                .unwrap_or(0);
            if execs == 0 {
                continue;
            }
            let scope = entry.cold.scope_hint.as_deref().unwrap_or("?");
            add(
                &mut map,
                self.canon_block_hash(cb),
                execs,
                cb.instructions.len(),
                scope,
            );
        }
        for (bi, cb_opt) in self.compiled_edge_blocks.iter().enumerate() {
            let Some(cb) = cb_opt else { continue };
            let execs = self.edge_block_exec_counts.get(bi).copied().unwrap_or(0);
            if execs == 0 {
                continue;
            }
            add(
                &mut map,
                self.canon_block_hash(cb),
                execs,
                cb.instructions.len(),
                "edge",
            );
        }
        let mut ts: Vec<(&u64, &T)> = map.iter().collect();
        ts.sort_by_key(|(_, t)| std::cmp::Reverse(t.insn_execs));
        let n_blocks: u64 = ts.iter().map(|(_, t)| t.blocks).sum();
        let repeated_execs: u64 = ts
            .iter()
            .filter(|(_, t)| t.blocks > 1)
            .map(|(_, t)| t.execs)
            .sum();
        let repeated_insn_execs: u64 = ts
            .iter()
            .filter(|(_, t)| t.blocks > 1)
            .map(|(_, t)| t.insn_execs)
            .sum();
        let top100_insn: u64 = ts.iter().take(100).map(|(_, t)| t.insn_execs).sum();
        let max_mult = ts.iter().map(|(_, t)| t.blocks).max().unwrap_or(0);
        eprintln!(
            "[TEMPLATE] blocks={} templates={} max_multiplicity={}",
            n_blocks,
            ts.len(),
            max_mult
        );
        eprintln!(
            "[TEMPLATE] dyn evals: total={} in-repeated-templates={} ({:.1}%)",
            total_execs,
            repeated_execs,
            100.0 * repeated_execs as f64 / total_execs.max(1) as f64
        );
        eprintln!(
            "[TEMPLATE] dyn insns: total={} in-repeated-templates={} ({:.1}%) top100-templates={:.1}%",
            total_insn_execs,
            repeated_insn_execs,
            100.0 * repeated_insn_execs as f64 / total_insn_execs.max(1) as f64,
            100.0 * top100_insn as f64 / total_insn_execs.max(1) as f64
        );
        eprintln!("[TEMPLATE] top templates by dyn insns (mult x evals, len, sample):");
        for (hash, t) in ts.iter().take(20) {
            eprintln!(
                "[TEMPLATE]   {:016x} mult={:<4} evals={:<10} len={:<5} insn_execs={:<12} {}",
                hash, t.blocks, t.execs, t.len, t.insn_execs, t.sample
            );
        }
    }

    /// Which bits of each signal comb entry `eidx` reads, as
    /// `(signal, sig_span_mask)` pairs — None keeps every dependency edge of
    /// the entry whole-signal. Only entries whose outputs are a pure
    /// function of the bits they read qualify: fused gates (their operand
    /// bits), and lowered continuous assignments and `always_comb` /
    /// `always_latch` blocks whose stream reads no signal it also writes
    /// (no state carried between evaluations) — a block additionally
    /// storing each signal at most once, so skipping an evaluation cannot
    /// drop an intermediate value. A plain `always` block never qualifies:
    /// its variables may have other writers (an `initial` block, a
    /// testbench task), and a skipped re-evaluation would leave such a
    /// write in place where the block used to overwrite it. A signal the
    /// entry depends on but the stream never reads keeps a whole-signal
    /// edge.
    pub(super) fn comb_entry_read_masks(&self, eidx: usize) -> Option<Vec<(u32, u64)>> {
        let entry = self.comb_entries.get(eidx)?;
        if entry.has_unresolved_reads {
            return None;
        }
        let widths = &self.signal_widths;
        let mut out: Vec<(u32, u64)> = Vec::new();
        let add_bit = |out: &mut Vec<(u32, u64)>, b: BitRef| {
            let w = widths.get(b.sig_id as usize).copied().unwrap_or(0);
            let m = super::bytecode::sig_span_mask(w, b.bit, 1);
            if let Some(e) = out.iter_mut().find(|e| e.0 == b.sig_id) {
                e.1 |= m;
            } else {
                out.push((b.sig_id, m));
            }
        };
        let add_gate = |out: &mut Vec<(u32, u64)>, g: &FusedGate| match g {
            FusedGate::Buf1 { src, .. } => add_bit(out, *src),
            FusedGate::Bin2 { a, b, .. } => {
                add_bit(out, *a);
                add_bit(out, *b);
            }
            FusedGate::Mux2 { s, t, e, .. } => {
                add_bit(out, *s);
                add_bit(out, *t);
                add_bit(out, *e);
            }
            FusedGate::UdpLut3 {
                inputs,
                input_count,
                ..
            } => {
                for b in inputs.iter().take(*input_count as usize) {
                    add_bit(out, *b);
                }
            }
            FusedGate::UdpCombLut { inputs, .. } => {
                for b in inputs.iter() {
                    add_bit(out, *b);
                }
            }
        };
        // A delayed (SDF) gate re-schedules its output on every evaluation;
        // keep such designs on whole-signal edges.
        let gates_ok = self.sdf_delays.is_empty();
        match &entry.item {
            CombItem::FusedGate { op } if gates_ok => add_gate(&mut out, op),
            CombItem::CtlGate { slot } if gates_ok => {
                add_gate(&mut out, &self.ctl_gates.get(*slot as usize)?.op)
            }
            CombItem::GateRegion { gates } if gates_ok => {
                for g in gates.iter() {
                    add_gate(&mut out, g);
                }
            }
            CombItem::CompiledAlwaysBlock {
                is_always_comb: false,
                ..
            } => return None,
            CombItem::CompiledContAssign { .. } | CombItem::CompiledAlwaysBlock { .. } => {
                let TsSlot::Yes(ts) = self.ts_comb.get(eidx)? else {
                    return None;
                };
                let (reads, mut writes) = super::bytecode::ts_read_masks(&ts.insns, widths)?;
                if reads.iter().any(|(s, _)| writes.contains(s)) {
                    return None;
                }
                if matches!(entry.item, CombItem::CompiledAlwaysBlock { .. }) {
                    writes.sort_unstable();
                    if writes.windows(2).any(|w| w[0] == w[1]) {
                        return None;
                    }
                }
                out = reads;
            }
            _ => return None,
        }
        // Every signal the entry reads must also wake it. An
        // `always @(s) y = s[0] ^ x;` reads `x` without being sensitive to
        // it: a change of `s[7:1]` must still re-run it so `y` picks up the
        // current `x`.
        let rids = &entry.cold.read_signal_ids;
        if out.iter().any(|(s, _)| !rids.contains(&(*s as u32))) {
            return None;
        }
        Some(out)
    }

    /// Narrow the dependency edges of entry `eidx` to the bits it reads.
    /// A signal's dependents are stored in ascending entry order.
    pub(super) fn bit_sens_patch(&mut self, eidx: usize) {
        let Some(list) = self.comb_entry_read_masks(eidx) else {
            return;
        };
        let e = eidx as u32;
        for (sig, m) in list {
            if m == u64::MAX {
                continue;
            }
            let s = sig as usize;
            if s + 1 >= self.comb_dep_offsets.len() {
                continue;
            }
            let lo = self.comb_dep_offsets[s] as usize;
            let hi = self.comb_dep_offsets[s + 1] as usize;
            let deps = &self.comb_dep_entries[lo..hi];
            let mut k = lo + deps.partition_point(|&d| d < e);
            while k < hi && self.comb_dep_entries[k] == e {
                self.comb_dep_edges[k].mask = m;
                k += 1;
            }
        }
    }

    /// Bring `comb_dep_edges` up to date with the dependency table and the
    /// entries lowered since the last settle. Runs outside the settle loop
    /// (which moves the tables into locals).
    pub(super) fn bit_sens_refresh(&mut self) {
        if self.comb_dep_edges.len() != self.comb_dep_entries.len() {
            // The edge positions and static masks the gates hold are about
            // to be rebuilt: turn them back into plain gates first.
            self.ctl_revert();
            self.comb_dep_edges = self
                .comb_dep_entries
                .iter()
                .map(|&e| DepEdge {
                    mask: u64::MAX,
                    entry: e,
                    gate_slot: 0,
                })
                .collect();
            self.bit_sens_pending.clear();
            self.delayed_bit_reads.clear();
            if self.bit_sens_on {
                for eidx in 0..self.comb_entries.len() {
                    // Scheduler writes dirty a whole vector. Retain a
                    // four-state sample for simple delayed bit drivers
                    // so an unrelated bit cannot retrigger their delay.
                    let entry = &self.comb_entries[eidx];
                    if let CombItem::ContAssign { lhs, rhs, delay, delay_exprs: None, .. } = &entry.item
                        && *delay > 0 && !self.preserve_sdf_wiring && self.sdf_delays.is_empty()
                        && !entry.has_unresolved_reads && entry.cold.cov.is_none()
                        && matches!(rhs.kind, ExprKind::Index { .. })
                        && let Some(src) = self.static_bit_ref(rhs, entry.cold.scope_hint.as_deref())
                        && entry.cold.read_signal_ids.as_slice() == [src.sig_id]
                        && self.static_bit_ref(lhs, entry.cold.scope_hint.as_deref()).is_some()
                    {
                        self.delayed_bit_reads.insert(eidx, (src, None));
                    }
                    self.bit_sens_patch(eidx);
                }
            }
            self.ctl_build();
            self.build_case_ctl();
            let mut ts_ctl_added = false;
            for eidx in 0..self.ts_hdr.len() {
                ts_ctl_added |= self.ts_ctl_try_register(eidx);
            }
            if ts_ctl_added {
                self.ts_ctl_dsts.sort_unstable();
            }
            self.build_mux_guards();
            if self.gate_lane_valid && self.gate_lane.len() == self.comb_entries.len() {
                self.refresh_gate_routes();
            }
        } else if !self.bit_sens_pending.is_empty() {
            let pending = std::mem::take(&mut self.bit_sens_pending);
            if self.bit_sens_on {
                for &eidx in pending.iter() {
                    self.bit_sens_patch(eidx as usize);
                }
            }
            let mut ts_ctl_added = false;
            for &eidx in pending.iter() {
                ts_ctl_added |= self.ts_ctl_try_register(eidx as usize);
            }
            if ts_ctl_added {
                self.ts_ctl_dsts.sort_unstable();
            }
            self.bit_sens_pending = pending;
            self.bit_sens_pending.clear();
        }
    }

    /// §10.3, §11.4.11: these continuous assignments have no effect except
    /// copying the selected four-state slice to a single-driver net.
    pub(super) fn build_mux_guards(&mut self) {
        use super::bytecode::Insn;
        self.mux_guards.clear();
        self.mux_guard_by_entry.clear();
        if !self.mux_guard_on || !self.sdf_delays.is_empty() {
            return;
        }
        let mut candidates = Vec::new();
        let mut writers = HashMap::default();
        for (eidx, entry) in self.comb_entries.iter().enumerate() {
            let CombItem::CompiledContAssign { compiled } = &entry.item else {
                continue;
            };
            let [
                Insn::LoadSignal(cond, selector) | Insn::LoadSignalSigned(cond, selector),
                Insn::LoadSignalRange(bx_yes),
                Insn::LoadSignalRange(bx_no),
                Insn::Select(bx_sel),
                Insn::BlockingAssignRange(bx_ba),
            ] = compiled.instructions.as_slice()
            else {
                continue;
            };
            let (result, test, when_true, when_false) =
                (&bx_sel.dest, &bx_sel.cond, &bx_sel.r#then, &bx_sel.r#else);
            let (yes, yes_id, yes_hi, yes_lo) =
                (&bx_yes.dest, &bx_yes.signal_id, &bx_yes.left, &bx_yes.right);
            let (no, no_id, no_hi, no_lo) =
                (&bx_no.dest, &bx_no.signal_id, &bx_no.left, &bx_no.right);
            let (dst, dst_hi, dst_lo, src) =
                (&bx_ba.signal_id, &bx_ba.hi, &bx_ba.lo, &bx_ba.value_reg);
            let (selector, yes_id, no_id, dst) = (
                *selector as usize,
                *yes_id as usize,
                *no_id as usize,
                *dst as usize,
            );
            let Some(span) = dst_hi.checked_sub(*dst_lo).filter(|&span| span < 64) else {
                continue;
            };
            let in_bounds = |id: usize, hi: u32| {
                self.signal_widths.get(id).is_some_and(|&w| hi < w)
                    && !self.signal_real.get(id).copied().unwrap_or(true)
            };
            if entry.has_unresolved_reads
                || cond != test
                || yes != when_true
                || no != when_false
                || result != src
                || cond == yes
                || cond == no
                || yes == no
                || self.signal_widths.get(selector) != Some(&1)
                || yes_hi.checked_sub(*yes_lo) != Some(span)
                || no_hi.checked_sub(*no_lo) != Some(span)
                || !in_bounds(yes_id, *yes_hi)
                || !in_bounds(no_id, *no_hi)
                || !in_bounds(dst, *dst_hi)
                || [selector, yes_id, no_id].contains(&dst)
                || yes_id == no_id
                || selector == yes_id
                || selector == no_id
                || entry.cold.write_signal_ids.as_slice() != [dst as u32]
                || !self
                    .name_opt(dst)
                    .is_some_and(|name| self.module.nets.contains(name))
            {
                continue;
            }
            writers.insert(dst, 0usize);
            candidates.push((
                eidx,
                MuxGuard {
                    selector,
                    arms: [(no_id, *no_lo as usize), (yes_id, *yes_lo as usize)],
                    dst,
                    dst_lo: *dst_lo as usize,
                    width: (span + 1) as usize,
                },
            ));
        }
        for entry in &self.comb_entries {
            for &dst in &entry.cold.write_signal_ids {
                if let Some(count) = writers.get_mut(&(dst as usize)) {
                    *count += 1;
                }
            }
        }
        for (entry, guard) in candidates {
            if writers[&guard.dst] != 1 {
                continue;
            }
            if self.mux_guard_by_entry.is_empty() {
                self.mux_guard_by_entry
                    .resize(self.comb_entries.len(), None);
            }
            self.mux_guard_by_entry[entry] =
                std::num::NonZeroU32::new(self.mux_guards.len() as u32 + 1);
            self.mux_guards.push(guard);
        }
        chatter!(
            "[CTL-MUX] eligible continuous assignments={}",
            self.mux_guards.len()
        );
    }

    /// Called at the original worklist position, so interleaved writes,
    /// forces and changes to either input need no cached selection state.
    pub(super) fn mux_body_unchanged(&self, slot: u32) -> bool {
        let g = &self.mux_guards[slot as usize];
        let select = &self.signal_table[g.selector];
        let code = select.get_bit_code(0) as usize;
        if code >= 2
            || select.width != 1
            || select.is_real
            || select.is_fill
            || self.forced_signals.contains_key(&g.dst)
        {
            return false;
        }
        let (source, lo) = g.arms[code];
        let source = &self.signal_table[source];
        let dst = &self.signal_table[g.dst];
        if source.is_real
            || source.is_fill
            || dst.is_real
            || dst.is_fill
            || (source.width as usize) < lo + g.width
            || dst.width != self.signal_widths[g.dst]
            || dst.is_signed != self.signal_signed[g.dst]
        {
            return false;
        }
        let rhs = source.slice_bits_swar(lo, g.width);
        if self.signal_two_state[g.dst] && rhs.1 != 0 {
            return false;
        }
        if g.width == dst.width as usize {
            // The VM compares the full Value on a whole-destination store.
            // Let it handle noncanonical inline bits outside the HDL width.
            dst.inline_bits() == Some(rhs)
        } else {
            rhs == dst.slice_bits_swar(g.dst_lo, g.width)
        }
    }

    /// Turn every `CombItem::CtlGate` back into its `FusedGate` and restore
    /// the static masks of the edges it held (when they are still in place).
    pub(super) fn ctl_revert(&mut self) {
        if self.ctl_gates.is_empty() && self.ts_ctl.is_empty() && self.case_ctl.is_empty() {
            return;
        }
        if !self.ctl_gates.is_empty() {
            for e in self.comb_entries.iter_mut() {
                if let CombItem::CtlGate { slot } = e.item {
                    e.item = CombItem::FusedGate {
                        op: self.ctl_gates[slot as usize].op.clone(),
                    };
                }
            }
            if self.comb_dep_edges.len() == self.comb_dep_entries.len() {
                for g in &self.ctl_gates {
                    let (lo, hi) = (g.pos as usize, (g.pos + g.npos) as usize);
                    if let Some(edges) = self.comb_dep_edges.get_mut(lo..hi) {
                        for e in edges {
                            e.mask = g.smask;
                        }
                    }
                }
            }
        }
        if !self.ts_ctl.is_empty() && self.comb_dep_edges.len() == self.comb_dep_entries.len() {
            for c in &self.ts_ctl {
                if c.mask_state != 0 {
                    let (lo0, hi0) = (c.pos0 as usize, (c.pos0 + c.npos0) as usize);
                    if let Some(edges) = self.comb_dep_edges.get_mut(lo0..hi0) {
                        for e in edges {
                            e.mask = c.smask0;
                        }
                    }
                    if c.npos1 != 0 {
                        let (lo1, hi1) = (c.pos1 as usize, (c.pos1 + c.npos1) as usize);
                        if let Some(edges) = self.comb_dep_edges.get_mut(lo1..hi1) {
                            for e in edges {
                                e.mask = c.smask1;
                            }
                        }
                    }
                }
            }
        }
        if !self.case_ctl.is_empty() && self.comb_dep_edges.len() == self.comb_dep_entries.len() {
            for c in &self.case_ctl {
                if c.cur_masked != 0 {
                    let mut m = c.cur_masked;
                    while m != 0 {
                        let i = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let (pos, npos, smask) = c.edges[i];
                        let (lo, hi) = (pos as usize, (pos + npos) as usize);
                        if let Some(edges) = self.comb_dep_edges.get_mut(lo..hi) {
                            for e in edges {
                                e.mask = smask;
                            }
                        }
                    }
                }
            }
        }
        self.ctl_gates.clear();
        self.ctl_sig.clear();
        self.ctl_dsts.clear();
        self.ctl_rearm_pending.clear();
        self.ts_ctl.clear();
        self.ts_ctl_by_entry.clear();
        self.ts_ctl_dsts.clear();
        self.ts_ctl_rearm_pending.clear();
        self.case_ctl.clear();
        self.case_ctl_by_entry.clear();
        self.case_ctl_dsts.clear();
        self.case_ctl_rearm_pending.clear();
        self.gate_lane_valid = false;
    }

    /// Pick the controlling-value gates (`CtlGate`) once the dependency
    /// edges carry their static masks: every two-input AND/OR fused gate
    /// (NAND/NOR included), or mux with distinct select and arms. An input
    /// fans out to at least `CTL_MIN_FANOUT` comb entries (a clock or other
    /// broadcast net: the input whose toggles are worth skipping).
    ///
    /// Not with SDF delays (a delayed gate re-schedules on every
    /// evaluation) or under the settle modes that evaluate entries outside
    /// the canonical loop (`ctl_on`).
    pub(super) fn ctl_build(&mut self) {
        const CTL_MIN_FANOUT: u32 = 16;
        debug_assert!(self.ctl_gates.is_empty());
        if !self.ctl_on || !self.sdf_delays.is_empty() {
            return;
        }
        let _n = self.comb_entries.len();
        let nsig = self.comb_dep_offsets.len().saturating_sub(1);
        let offs = &self.comb_dep_offsets;
        let fanout = |s: u32| -> u32 {
            let s = s as usize;
            if s < nsig { offs[s + 1] - offs[s] } else { 0 }
        };
        // A hot signal's dirty seed treats a zero mask as "masked", so none
        // of its edges may carry a static zero.
        let mut hot_ok: HashMap<u32, bool> = HashMap::default();
        let mut picked: Vec<(usize, CtlGate)> = Vec::new();
        for (eidx, entry) in self.comb_entries.iter().enumerate() {
            let CombItem::FusedGate { op } = &entry.item else {
                continue;
            };
            let (dst, hot, other, ctl) = match *op {
                FusedGate::Bin2 { dst, a, b, op, .. } => {
                    let ctl = match op {
                        GateBin::And => 0,
                        GateBin::Or => 1,
                        GateBin::Xor => continue,
                    };
                    if a.sig_id == b.sig_id || dst.sig_id == a.sig_id || dst.sig_id == b.sig_id {
                        continue;
                    }
                    if fanout(a.sig_id) >= fanout(b.sig_id) {
                        (dst, a, b, ctl)
                    } else {
                        (dst, b, a, ctl)
                    }
                }
                FusedGate::Mux2 { dst, s, t, e } => {
                    // Edges are keyed by signal. Suppressing an aliased arm
                    // could also suppress a select or active-arm update.
                    if s.sig_id == t.sig_id || s.sig_id == e.sig_id || t.sig_id == e.sig_id
                        || [s, t, e].iter().any(|r| r.sig_id == dst.sig_id)
                    {
                        continue;
                    }
                    if fanout(t.sig_id) >= fanout(e.sig_id) {
                        (dst, t, s, 0)
                    } else {
                        (dst, e, s, 1)
                    }
                }
                _ => continue,
            };
            if fanout(hot.sig_id) < CTL_MIN_FANOUT {
                continue;
            }
            // Only a declared net: nothing but its drivers, a force or a
            // deposit (all re-arming, see `ctl_note_external_write`) can
            // write it. A variable could also take a procedural write that
            // a masked gate would no longer overwrite.
            if !self
                .name_opt(dst.sig_id as usize)
                .is_some_and(|n| self.module.nets.contains(n))
            {
                continue;
            }
            // A clock-tree controlling input re-evaluates the gate only
            // through the eager tree pass, never through its own edge.
            if self
                .is_clock_tree_signal
                .get(other.sig_id as usize)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let e = eidx as u32;
            let edge_range = |sig: u32| -> (usize, usize) {
                let s = sig as usize;
                let (lo, hi) = (offs[s] as usize, offs[s + 1] as usize);
                let deps = &self.comb_dep_entries[lo..hi];
                let k = lo + deps.partition_point(|&d| d < e);
                let mut k2 = k;
                while k2 < hi && self.comb_dep_entries[k2] == e {
                    k2 += 1;
                }
                (k, k2)
            };
            let (k, k2) = edge_range(hot.sig_id);
            // The controlling input must wake the gate (its edge is never
            // masked): that evaluation is what restores the mask.
            let (ok_lo, ok_hi) = edge_range(other.sig_id);
            if k == k2 || ok_lo == ok_hi || fanout(other.sig_id) == 0 {
                continue;
            }
            let smask = self.comb_dep_edges[k].mask;
            if smask == 0 || self.comb_dep_edges[k..k2].iter().any(|d| d.mask != smask) {
                continue;
            }
            let ok = *hot_ok.entry(hot.sig_id).or_insert_with(|| {
                let s = hot.sig_id as usize;
                self.comb_dep_edges[offs[s] as usize..offs[s + 1] as usize]
                    .iter()
                    .all(|d| d.mask != 0)
            });
            if !ok {
                continue;
            }
            picked.push((
                eidx,
                CtlGate {
                    op: op.clone(),
                    other,
                    hot: hot.sig_id,
                    pos: k as u32,
                    npos: (k2 - k) as u32,
                    smask,
                    ctl,
                },
            ));
        }
        if picked.is_empty() {
            return;
        }
        self.ctl_sig = vec![false; nsig];
        for (eidx, g) in picked {
            let slot = self.ctl_gates.len() as u32;
            self.ctl_sig[g.hot as usize] = true;
            let dst = match g.op {
                FusedGate::Bin2 { dst, .. } | FusedGate::Mux2 { dst, .. } => dst.sig_id,
                _ => unreachable!(),
            };
            self.ctl_dsts.push((dst, slot));
            self.ctl_gates.push(g);
            self.comb_entries[eidx].item = CombItem::CtlGate { slot };
        }
        self.ctl_dsts.sort_unstable();
        self.gate_lane_valid = false;
        sim_dbg_eprintln!(
            "[CTL-MASK] {} gates skip their high-fanout input while controlled",
            self.ctl_gates.len()
        );
    }

    /// Evaluate `CtlGate` `slot` and set the mask of its high-fanout edges
    /// from the controlling input it just read. `edges` is the dependency
    /// edge table (the settle's local, or `comb_dep_edges`). Returns the
    /// destination when the commit changed it.
    /// `in_settle`: record the change for the settle loop's post-entry
    /// propagation (`ts_direct_dirty`) instead of marking it dirty.
    #[inline(never)]
    pub(super) fn ctl_gate_exec(
        &mut self,
        slot: u32,
        edges: &mut [DepEdge],
        in_settle: bool,
    ) -> Option<BitRef> {
        let g = self.ctl_gates[slot as usize].clone();
        let o = self.signal_table[g.other.sig_id as usize].get_bit_code(g.other.bit as usize);
        let controlled = o == g.ctl;
        let (dst, new_bit) = match g.op {
            FusedGate::Bin2 { dst, invert, .. } if controlled => {
                (dst, if invert { g.ctl ^ 1 } else { g.ctl })
            }
            _ => self.fused_gate_eval(&g.op),
        };
        let m = if controlled { 0 } else { g.smask };
        let (lo, hi) = (g.pos as usize, (g.pos + g.npos) as usize);
        if let Some(es) = edges.get_mut(lo..hi) {
            for e in es {
                e.mask = m;
            }
        }
        let sdf_any = !self.sdf_delays.is_empty();
        if self.fused_bit_commit(dst, new_bit, sdf_any) {
            if in_settle {
                let chg = self.bit_chg_mask(dst.sig_id, dst.bit);
                self.ts_direct_dirty(dst.sig_id as usize, chg);
            }
            Some(dst)
        } else {
            None
        }
    }

    /// `ctl_gate_exec` outside the settle loop (which holds the edges).
    pub(super) fn ctl_gate_exec_self(&mut self, slot: u32) -> Option<BitRef> {
        let mut edges = std::mem::take(&mut self.comb_dep_edges);
        let r = if edges.len() == self.comb_dep_entries.len() {
            self.ctl_gate_exec(slot, &mut edges, false)
        } else {
            // No edges to update (none yet, or the settle holds them). The
            // mask stays as the last settle evaluation left it: a change of
            // the controlling input since then has woken the gate through
            // its own (never masked) edge, and that evaluation fixes it.
            self.ctl_gate_exec(slot, &mut [], false)
        };
        self.comb_dep_edges = edges;
        r
    }

    /// An external write (deposit / VPI / force / release) to signal `id`:
    /// any `CtlGate` or `TsCtl` driving it must see its masked input(s) again,
    /// so the next toggle re-evaluates and overwrites the write exactly as an
    /// unmasked driver does.
    pub(super) fn ctl_note_external_write(&mut self, id: usize) {
        let id32 = id as u32;
        if !self.ctl_dsts.is_empty() {
            let start = self.ctl_dsts.partition_point(|&(d, _)| d < id32);
            let slots: Vec<u32> = self.ctl_dsts[start..]
                .iter()
                .take_while(|&&(d, _)| d == id32)
                .map(|&(_, s)| s)
                .collect();
            if self.comb_dep_edges.len() == self.comb_dep_entries.len() && !self.settling {
                for s in slots {
                    self.ctl_rearm(s);
                }
            } else {
                self.ctl_rearm_pending.extend(slots);
            }
        }
        if !self.ts_ctl_dsts.is_empty() {
            let start = self.ts_ctl_dsts.partition_point(|&(d, _)| d < id32);
            let slots: Vec<u32> = self.ts_ctl_dsts[start..]
                .iter()
                .take_while(|&&(d, _)| d == id32)
                .map(|&(_, s)| s)
                .collect();
            if self.comb_dep_edges.len() == self.comb_dep_entries.len() && !self.settling {
                for s in slots {
                    self.ts_ctl_rearm(s);
                }
            } else {
                self.ts_ctl_rearm_pending.extend(slots);
            }
        }
        if !self.case_ctl_dsts.is_empty() {
            let start = self.case_ctl_dsts.partition_point(|&(d, _)| d < id32);
            let slots: Vec<u32> = self.case_ctl_dsts[start..]
                .iter()
                .take_while(|&&(d, _)| d == id32)
                .map(|&(_, s)| s)
                .collect();
            if self.comb_dep_edges.len() == self.comb_dep_entries.len() && !self.settling {
                for s in slots {
                    self.case_ctl_rearm(s);
                }
            } else {
                self.case_ctl_rearm_pending.extend(slots);
            }
        }
    }

    /// `$deposit(target, ...)`: re-arm the gates driving the target's
    /// signal, or every gate when the target does not resolve statically.
    pub(super) fn ctl_note_deposit(&mut self, target: &Expression) {
        if self.ctl_dsts.is_empty() && self.ts_ctl_dsts.is_empty() && self.case_ctl_dsts.is_empty()
        {
            return;
        }
        let mut root = target;
        loop {
            match &root.kind {
                ExprKind::Index { expr, .. } => root = expr,
                ExprKind::RangeSelect(__z) => root = &__z.expr,
                _ => break,
            }
        }
        match self.get_lhs_signal_id(root) {
            Some(id) => self.ctl_note_external_write(id),
            None => {
                let all: Vec<u32> = self
                    .ctl_dsts
                    .iter()
                    .chain(self.ts_ctl_dsts.iter())
                    .chain(self.case_ctl_dsts.iter())
                    .map(|&(d, _)| d)
                    .collect();
                for d in all {
                    self.ctl_note_external_write(d as usize);
                }
            }
        }
    }

    pub(super) fn ctl_rearm(&mut self, slot: u32) {
        let g = &self.ctl_gates[slot as usize];
        let (lo, hi) = (g.pos as usize, (g.pos + g.npos) as usize);
        if let Some(es) = self.comb_dep_edges.get_mut(lo..hi) {
            for e in es {
                e.mask = g.smask;
            }
        }
    }

    pub(super) fn ts_ctl_rearm(&mut self, slot: u32) {
        let Some(c) = self.ts_ctl.get_mut(slot as usize) else {
            return;
        };
        if c.mask_state == 0 {
            return;
        }
        c.mask_state = 0;
        let (pos0, npos0, smask0) = (c.pos0, c.npos0, c.smask0);
        let (pos1, npos1, smask1) = (c.pos1, c.npos1, c.smask1);
        let (lo0, hi0) = (pos0 as usize, (pos0 + npos0) as usize);
        if let Some(es) = self.comb_dep_edges.get_mut(lo0..hi0) {
            for e in es {
                e.mask = smask0;
            }
        }
        if npos1 != 0 {
            let (lo1, hi1) = (pos1 as usize, (pos1 + npos1) as usize);
            if let Some(es) = self.comb_dep_edges.get_mut(lo1..hi1) {
                for e in es {
                    e.mask = smask1;
                }
            }
        }
    }

    /// Build per-arm masks for supported combinational branches.
    /// Check exclusive ownership only for candidate destinations.
    pub(super) fn build_case_ctl(&mut self) {
        use super::bytecode::{BinOpConstKind, Insn};
        const CASE_CTL_MIN_FANOUT: u32 = 4;
        debug_assert!(self.case_ctl.is_empty());
        if !self.ctl_on || !self.sdf_delays.is_empty() {
            return;
        }
        let n_entries = self.comb_entries.len();
        let nsig = self.comb_dep_offsets.len().saturating_sub(1);
        if n_entries == 0 || nsig == 0 {
            return;
        }

        // Phase 1: find structurally eligible `CompiledAlwaysBlock` candidates
        // and collect their destination signal IDs & arm read sets.
        struct Cand {
            eidx: usize,
            sel_sig0: u32,
            sel_lo0: u32,
            sel_w0: u16,
            sel_sig1: u32,
            sel_lo1: u32,
            /// Maps selector value `v` to arm index into `arm_reads`.
            val_to_arm: Vec<u16>,
            default_arm: u16,
            /// Per-arm read signal sets.
            arm_reads: Vec<HashSet<u32>>,
        }
        let mut cands: Vec<Cand> = Vec::new();
        let mut cand_dst_ids: HashSet<usize> = HashSet::default();

        let bit_load = |ins: &Insn, widths: &[u32], reals: &[bool]| -> Option<(u16, u32, u32)> {
            match *ins {
                Insn::LoadSignal(r, s) => {
                    let su = s as usize;
                    if su < nsig
                        && widths.get(su).copied().unwrap_or(0) == 1
                        && !reals.get(su).copied().unwrap_or(true)
                    {
                        Some((r, s, 0))
                    } else {
                        None
                    }
                }
                Insn::LoadSignalBit(r, s, bit) => {
                    let su = s as usize;
                    if su < nsig
                        && bit < widths.get(su).copied().unwrap_or(0)
                        && !reals.get(su).copied().unwrap_or(true)
                    {
                        Some((r, s, bit))
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };

        // Collect reads for a forward-only arm with internal branches or jumps
        // to the common end. Reject calls, dynamic array reads, and fallthrough.
        let analyze_arm = |insns: &[Insn], lo: usize, hi: usize| -> Option<HashSet<u32>> {
            let end = insns.len();
            if lo > hi || hi > end {
                return None;
            }
            if lo == hi {
                return Some(HashSet::default());
            }
            if hi < end && !matches!(insns[hi - 1], Insn::Jump(t) if t as usize == end) {
                return None;
            }
            let mut reads = HashSet::default();
            for (rel, ins) in insns[lo..hi].iter().enumerate() {
                let pc = lo + rel;
                let check_tgt = |t: u32| -> bool {
                    let tu = t as usize;
                    tu == end || (tu > pc && tu < hi)
                };
                match ins {
                    Insn::Jump(t) => {
                        if !check_tgt(*t) {
                            return None;
                        }
                    }
                    Insn::BranchIfFalse(_, t) => {
                        if !check_tgt(*t) {
                            return None;
                        }
                    }, Insn::BranchUnlessZero(_, t) => {
                        if !check_tgt(*t) {
                            return None;
                        }
                    }, Insn::CmpBranch(b_cmp_branch) => { let (_, _, _, _, t) = (&b_cmp_branch.kind, &b_cmp_branch.l, &b_cmp_branch.r, &b_cmp_branch.r#tmp, &b_cmp_branch.target); {
                        if !check_tgt(*t) {
                            return None;
                        }
                    } }, Insn::CmpBranchConst(b_cmp_branch_const) => { let (_, _, _, _, t) = (&b_cmp_branch_const.kind, &b_cmp_branch_const.src, &b_cmp_branch_const.val, &b_cmp_branch_const.tmp, &b_cmp_branch_const.target); {
                        if !check_tgt(*t) {
                            return None;
                        }
                    } }
                    Insn::BranchIfSignalFalse(s, t, _) => {
                        if !check_tgt(*t) {
                            return None;
                        }
                        reads.insert(*s);
                    }
                    Insn::CaseJump(..) | Insn::CaseMaskJump(..) | Insn::LoadArrayElem(..) => {
                        return None;
                    }
                    Insn::LoadSignal(_, s) => {
                        reads.insert(*s);
                    }, Insn::LoadSignalSigned(_, s) => {
                        reads.insert(*s);
                    }, Insn::LoadSignalBit(_, s, _) => {
                        reads.insert(*s);
                    }, Insn::LoadSignalRange(b_load_signal_range3) => { let (_, s, _, _) = (&b_load_signal_range3.dest, &b_load_signal_range3.signal_id, &b_load_signal_range3.left, &b_load_signal_range3.right); {
                        reads.insert(*s);
                    } }, Insn::LoadSignalRangeDyn(b_load_signal_range_dyn) => { let (_, s, _, _) = (&b_load_signal_range_dyn.dest, &b_load_signal_range_dyn.signal_id, &b_load_signal_range_dyn.lo_reg, &b_load_signal_range_dyn.width); {
                        reads.insert(*s);
                    } }
                    _ => {}
                }
            }
            Some(reads)
        };

        for (eidx, entry) in self.comb_entries.iter().enumerate() {
            let CombItem::CompiledAlwaysBlock { compiled, .. } = &entry.item else {
                continue;
            };
            if entry.has_unresolved_reads
                || compiled.has_fallback
                || entry.cold.write_signal_ids.is_empty()
                || self
                    .is_clock_tree_entry
                    .get(eidx)
                    .copied()
                    .unwrap_or(false)
            {
                continue;
            }
            let insns = &compiled.instructions;
            if insns.len() < 3
                || insns.iter().any(|ins| {
                    matches!(
                        ins,
                        Insn::BlockingAssignArray(..)
                            | Insn::BlockingAssignArrayRange(..)
                            | Insn::BlockingAssignString(..)
                            | Insn::NbaAssign(..)
                            | Insn::NbaAssignConst(..)
                            | Insn::NbaAssignRange(..)
                            | Insn::NbaAssignRangeDyn(..)
                            | Insn::NbaAssignBitDyn(..)
                            | Insn::NbaAssignArray(..)
                            | Insn::NbaAssignArrayRange(..)
                            | Insn::NbaAssignArrayRead(..)
                            | Insn::StmtFallback(..)
                            | Insn::StoreDynElem(..)
                            | Insn::EvalExprFallback(..)
                            | Insn::TimeRead(..)
                            | Insn::RealMath(..)
                            | Insn::NbaAssignDelayedReg(..)
                            | Insn::FormatWrite(..)
                            | Insn::CallMethod(..)
                            | Insn::CallScopedMethod(..)
                            | Insn::CallFreeFunction(..)
                            | Insn::CallStaticScoped(..)
                            | Insn::CallCollMethod(..)
                    )
                })
            {
                continue;
            }
            // Reject self-loop (reads its own written signal).
            if entry
                .cold
                .write_signal_ids
                .iter()
                .any(|d| entry.cold.read_signal_ids.contains(d))
            {
                continue;
            }

            let end = insns.len();
            // Parse selector & arm partition.
            let parsed = match insns.first() {
                Some(Insn::BranchIfSignalFalse(sig, else_pc, bit)) => {
                    let s = *sig as usize;
                    let epc = *else_pc as usize;
                    if s >= nsig
                        || self.signal_real.get(s).copied().unwrap_or(true)
                        || epc <= 1
                        || epc > end
                    {
                        None
                    } else {
                        let lo_w = if *bit == u32::MAX {
                            (self.signal_widths.get(s).copied().unwrap_or(0) == 1)
                                .then_some((0u32, 1u16))
                        } else if *bit < 64
                            && (*bit) < self.signal_widths.get(s).copied().unwrap_or(0)
                        {
                            Some((*bit, 1u16))
                        } else {
                            None
                        };
                        lo_w.and_then(|(lo, w)| {
                            let then_r = analyze_arm(insns, 1, epc)?;
                            let else_r = analyze_arm(insns, epc, end)?;
                            Some((
                                *sig,
                                lo,
                                w,
                                u32::MAX,
                                0u32,
                                vec![1u16, 0u16],
                                1u16,
                                vec![then_r, else_r],
                            ))
                        })
                    }
                }
                _ => {
                    let sel = match insns.as_slice() {
                        [i0, i1, Insn::Concat(rc, parts), ..]
                            if let (Some((r1, s1, b1)), Some((r0, s0, b0))) = (
                                bit_load(i0, &self.signal_widths, &self.signal_real),
                                bit_load(i1, &self.signal_widths, &self.signal_real),
                            ) && parts.as_slice() == [r1, r0]
                                && (s1 != s0 || b1 != b0) =>
                        {
                            Some((*rc, s1, b1, 1u16, s0, b0, 3usize))
                        }
                        [Insn::LoadSignal(r0, sig), Insn::RangeSelectConst(bx_rsc), ..]
                            if r0 == &bx_rsc.base =>
                        {
                            let (r1, hi, lo) = (&bx_rsc.dest, &bx_rsc.left, &bx_rsc.right);
                            let s = *sig as usize;
                            if s < nsig
                                && hi >= lo
                                && (*hi - *lo) < 64
                                && (*hi) < self.signal_widths.get(s).copied().unwrap_or(0)
                                && !self.signal_real.get(s).copied().unwrap_or(true)
                            {
                                Some((
                                    *r1,
                                    *sig,
                                    *lo,
                                    (*hi - *lo + 1) as u16,
                                    u32::MAX,
                                    0u32,
                                    2usize,
                                ))
                            } else {
                                None
                            }
                        }
                        [
                            Insn::LoadConst(ri, k),
                            Insn::LoadArrayElem(bx_le),
                            rest @ ..,
                        ] if ri == &bx_le.index_reg => {
                            let (re, arr, _rib) = (&bx_le.dest, &bx_le.array, &bx_le.index_reg);
                            let elem_sig = match arr.as_ref() {
                                super::bytecode::ArrayOperand::Dense {
                                    first_id,
                                    lo: alo,
                                    hi: ahi,
                                    ..
                                } => k
                                    .to_i64()
                                    .filter(|&iv| iv >= *alo && iv <= *ahi)
                                    .map(|iv| (*first_id + (iv - *alo) as usize) as u32),
                                _ => None,
                            };
                            elem_sig.and_then(|sig| {
                                let s = sig as usize;
                                let sw = self.signal_widths.get(s).copied().unwrap_or(0);
                                if s >= nsig
                                    || self.signal_real.get(s).copied().unwrap_or(true)
                                {
                                    return None;
                                }
                                if let [Insn::RangeSelectConst(bx_rsc2), ..] = rest
                                    && bx_rsc2.base == *re
                                    && bx_rsc2.left >= bx_rsc2.right
                                    && (bx_rsc2.left - bx_rsc2.right) < 64
                                    && bx_rsc2.left < sw
                                {
                                    let (r1, hi, lo) =
                                        (&bx_rsc2.dest, &bx_rsc2.left, &bx_rsc2.right);
                                    Some((
                                        *r1,
                                        sig,
                                        *lo,
                                        (*hi - *lo + 1) as u16,
                                        u32::MAX,
                                        0u32,
                                        3usize,
                                    ))
                                } else if sw > 0
                                    && sw <= 64
                                    && !self.signal_signed.get(s).copied().unwrap_or(true)
                                {
                                    Some((*re, sig, 0, sw as u16, u32::MAX, 0, 2usize))
                                } else {
                                    None
                                }
                            })
                        }
                        [Insn::LoadSignal(r, sig), ..] => {
                            let s = *sig as usize;
                            let w = self.signal_widths.get(s).copied().unwrap_or(0);
                            if s < nsig
                                && w > 0
                                && w <= 64
                                && !self.signal_real.get(s).copied().unwrap_or(true)
                                && !self.signal_signed.get(s).copied().unwrap_or(true)
                            {
                                Some((*r, *sig, 0, w as u16, u32::MAX, 0, 1usize))
                            } else {
                                None
                            }
                        }
                        [Insn::LoadSignalRange(bx_lsr2), ..] => {
                            let (r, sig, hi, lo) =
                                (&bx_lsr2.dest, &bx_lsr2.signal_id, &bx_lsr2.left, &bx_lsr2.right);
                            let s = *sig as usize;
                            if s < nsig
                                && hi >= lo
                                && (*hi - *lo) < 64
                                && (*hi) < self.signal_widths.get(s).copied().unwrap_or(0)
                                && !self.signal_real.get(s).copied().unwrap_or(true)
                            {
                                Some((
                                    *r,
                                    *sig,
                                    *lo,
                                    (*hi - *lo + 1) as u16,
                                    u32::MAX,
                                    0u32,
                                    1usize,
                                ))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    sel.and_then(|(r_sel, sig0, lo0, w0, sig1, lo1, sel_end)| {
                        if sel_end >= end {
                            return None;
                        }
                        match &insns[sel_end] {
                            Insn::CaseJump(r_s, cj) if *r_s == r_sel && cj.table.len() <= 64 => {
                                let mut starts: Vec<usize> =
                                    cj.table.iter().map(|&t| t as usize).collect();
                                starts.push(cj.default as usize);
                                starts.sort_unstable();
                                starts.dedup();
                                if starts.len() < 2
                                    || starts[0] <= sel_end
                                    || *starts.last().unwrap() > end
                                {
                                    return None;
                                }
                                let mut arm_reads = Vec::with_capacity(starts.len());
                                for i in 0..starts.len() {
                                    let lo = starts[i];
                                    let hi = if i + 1 < starts.len() {
                                        starts[i + 1]
                                    } else {
                                        end
                                    };
                                    arm_reads.push(analyze_arm(insns, lo, hi)?);
                                }
                                let idx_of = |t: u32| -> u16 {
                                    starts.binary_search(&(t as usize)).unwrap() as u16
                                };
                                let val_to_arm: Vec<u16> =
                                    cj.table.iter().map(|&t| idx_of(t)).collect();
                                let default_arm = idx_of(cj.default);
                                Some((
                                    sig0,
                                    lo0,
                                    w0,
                                    sig1,
                                    lo1,
                                    val_to_arm,
                                    default_arm,
                                    arm_reads,
                                ))
                            }
                            Insn::CmpBranchConst(b_cmp_branch_const1)
                                if b_cmp_branch_const1.src == r_sel =>
                            {let (_, _r_s, _, _, _) = (&b_cmp_branch_const1.kind, &b_cmp_branch_const1.src, &b_cmp_branch_const1.val, &b_cmp_branch_const1.tmp, &b_cmp_branch_const1.target);
                                let mut pc = sel_end;
                                let mut arm_pats: Vec<(u64, HashSet<u32>)> = Vec::new();
                                let mut max_v = 0u64;
                                while pc < end {
                                    let Insn::CmpBranchConst(bx_cbc) = &insns[pc] else {
                                        break;
                                    };
                                    if bx_cbc.kind != BinOpConstKind::CaseEq {
                                        break;
                                    }
                                    let (rs, pat, next_pc) =
                                        (&bx_cbc.src, &bx_cbc.val, &bx_cbc.target);
                                    if *rs != r_sel
                                        || pat.has_xz()
                                        || pat.is_real
                                        || pat.is_fill
                                        || pat.width > 64
                                    {
                                        return None;
                                    }
                                    let v = pat.to_u64()?;
                                    if v >= 64 {
                                        return None;
                                    }
                                    let npc = *next_pc as usize;
                                    if npc <= pc + 1 || npc > end {
                                        return None;
                                    }
                                    let reads = analyze_arm(insns, pc + 1, npc)?;
                                    max_v = max_v.max(v);
                                    arm_pats.push((v, reads));
                                    pc = npc;
                                }
                                if arm_pats.is_empty() {
                                    return None;
                                }
                                let def_reads = analyze_arm(insns, pc, end)?;
                                let default_arm = arm_pats.len() as u16;
                                let mut val_to_arm = vec![default_arm; max_v as usize + 1];
                                let mut arm_reads = Vec::with_capacity(arm_pats.len() + 1);
                                for (ai, (v, r)) in arm_pats.into_iter().enumerate() {
                                    // First-match-wins (§12.5).
                                    if val_to_arm[v as usize] == default_arm {
                                        val_to_arm[v as usize] = ai as u16;
                                    }
                                    arm_reads.push(r);
                                }
                                arm_reads.push(def_reads);
                                Some((
                                    sig0,
                                    lo0,
                                    w0,
                                    sig1,
                                    lo1,
                                    val_to_arm,
                                    default_arm,
                                    arm_reads,
                                ))
                            }
                            _ => None,
                        }
                    })
                }
            };
            let Some((
                sel_sig0,
                sel_lo0,
                sel_w0,
                sel_sig1,
                sel_lo1,
                val_to_arm,
                default_arm,
                arm_reads,
            )) = parsed
            else {
                continue;
            };
            for &d in &entry.cold.write_signal_ids {
                cand_dst_ids.insert(d as usize);
            }
            cands.push(Cand {
                eidx,
                sel_sig0,
                sel_lo0,
                sel_w0,
                sel_sig1,
                sel_lo1,
                val_to_arm,
                default_arm,
                arm_reads,
            });
        }
        if cands.is_empty() {
            return;
        }

        // Filter AST writes by candidate leaf name before resolving them.
        let mut cand_leaves: HashSet<String> = HashSet::default();
        for &d in &cand_dst_ids {
            if let Some(name) = self.name_opt(d) {
                let leaf = name.rsplit('.').next().unwrap_or(name);
                cand_leaves.insert(leaf.to_string());
            }
        }
        let mut comb_writers: HashMap<usize, u32> = HashMap::default();
        let mut disqualified_ids: HashSet<usize> = HashSet::default();
        let mut disqualified_leaves: HashSet<String> = HashSet::default();
        let check_write_name = |name: &str,
                                scope: &str,
                                sig_map: &NameMap,
                                cand_ids: &HashSet<usize>,
                                cand_lvs: &HashSet<String>,
                                bad_ids: &mut HashSet<usize>,
                                bad_lvs: &mut HashSet<String>| {
            let leaf = name.rsplit('.').next().unwrap_or(name);
            if !cand_lvs.contains(leaf) {
                return;
            }
            bad_lvs.insert(leaf.to_string());
            if let Some(&id) = sig_map.get(name)
                && cand_ids.contains(&id)
            {
                bad_ids.insert(id);
            }
            if !scope.is_empty() && !name.contains('.') {
                let scoped = format!("{}.{}", scope, name);
                if let Some(&id) = sig_map.get(scoped.as_str())
                    && cand_ids.contains(&id)
                {
                    bad_ids.insert(id);
                }
            }
        };

        for entry in &self.comb_entries {
            if entry.cold.write_signal_ids.is_empty() {
                match &entry.item {
                    CombItem::AlwaysBlock { stmt, .. } => {
                        let (_, writes) = super::elaborate::stmt_write_targets(stmt);
                        let sc = entry.cold.scope_hint.as_deref().unwrap_or("");
                        for w in &writes {
                            check_write_name(
                                w,
                                sc,
                                &self.signal_name_to_id,
                                &cand_dst_ids,
                                &cand_leaves,
                                &mut disqualified_ids,
                                &mut disqualified_leaves,
                            );
                        }
                    }
                    CombItem::ContAssign { lhs, .. } => {
                        let mut writes = HashSet::default();
                        Self::collect_lhs_writes(lhs, &self.module, &mut writes);
                        let sc = entry.cold.scope_hint.as_deref().unwrap_or("");
                        for w in &writes {
                            check_write_name(
                                w,
                                sc,
                                &self.signal_name_to_id,
                                &cand_dst_ids,
                                &cand_leaves,
                                &mut disqualified_ids,
                                &mut disqualified_leaves,
                            );
                        }
                    }
                    _ => {}
                }
            }
            for &w in &entry.cold.write_signal_ids {
                let w = w as usize;
                if cand_dst_ids.contains(&w) {
                    *comb_writers.entry(w).or_insert(0) += 1;
                }
            }
        }
        // Check edge blocks: use compiled bytecode directly (including dense
        // array spans without falling back to expensive AST array expansion).
        let mut dense_array_spans: Vec<(usize, usize)> = Vec::new();
        for (bi, blk) in self.edge_blocks.iter().enumerate() {
            let compiled = self.compiled_edge_blocks.get(bi).and_then(|o| o.as_ref());
            let mut need_ast = compiled.is_none();
            if let Some(cb) = compiled {
                if cb.has_fallback {
                    need_ast = true;
                }
                for ins in &cb.instructions {
                    match ins {
                        Insn::BlockingAssign(s, _, _) => {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        }, Insn::BlockingAssignRange(b_blocking_assign_range2) => { let (s, _, _, _) = (&b_blocking_assign_range2.signal_id, &b_blocking_assign_range2.hi, &b_blocking_assign_range2.lo, &b_blocking_assign_range2.value_reg); {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        } }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn2) => { let (s, _, _, _) = (&b_blocking_assign_range_dyn2.signal_id, &b_blocking_assign_range_dyn2.hi_reg, &b_blocking_assign_range_dyn2.lo_reg, &b_blocking_assign_range_dyn2.value_reg); {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        } }, Insn::BlockingAssignBitDyn(s, _, _) => {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        }, Insn::BlockingAssignString(s, _) => {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        }, Insn::NbaAssign(s, _, _) => {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        }, Insn::NbaAssignConst(b_nba_assign_const5) => { let (s, _, _) = (&b_nba_assign_const5.signal_id, &b_nba_assign_const5.val, &b_nba_assign_const5.width); {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        } }, Insn::NbaAssignRange(b_nba_assign_range5) => { let (s, _, _, _) = (&b_nba_assign_range5.signal_id, &b_nba_assign_range5.hi, &b_nba_assign_range5.lo, &b_nba_assign_range5.value_reg); {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        } }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn2) => { let (s, _, _, _) = (&b_nba_assign_range_dyn2.signal_id, &b_nba_assign_range_dyn2.hi_reg, &b_nba_assign_range_dyn2.lo_reg, &b_nba_assign_range_dyn2.value_reg); {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        } }, Insn::NbaAssignBitDyn(s, _, _) => {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        }, Insn::NbaAssignArrayRead(b_nba_assign_array_read4) => { let (s, _, _, _) = (&b_nba_assign_array_read4.dst_sig, &b_nba_assign_array_read4.array, &b_nba_assign_array_read4.idx_sig, &b_nba_assign_array_read4.width); {
                            let su = *s as usize;
                            if cand_dst_ids.contains(&su) {
                                disqualified_ids.insert(su);
                            }
                        } }
                        Insn::BlockingAssignArray(b_blocking_assign_array) => { let (arr, _, _, _) = (&b_blocking_assign_array.array, &b_blocking_assign_array.index_reg, &b_blocking_assign_array.value_reg, &b_blocking_assign_array.width); match arr.as_ref() {
                            super::bytecode::ArrayOperand::Dense {
                                first_id, lo, hi, ..
                            } if hi >= lo => {
                                dense_array_spans
                                    .push((*first_id, *first_id + (*hi - *lo) as usize + 1));
                            }
                            _ => {
                                need_ast = true;
                            }
                        } }, Insn::BlockingAssignArrayRange(b_blocking_assign_array_range) => { let (arr, _, _, _, _) = (&b_blocking_assign_array_range.array, &b_blocking_assign_array_range.index_reg, &b_blocking_assign_array_range.hi_reg, &b_blocking_assign_array_range.lo_reg, &b_blocking_assign_array_range.value_reg); match arr.as_ref() {
                            super::bytecode::ArrayOperand::Dense {
                                first_id, lo, hi, ..
                            } if hi >= lo => {
                                dense_array_spans
                                    .push((*first_id, *first_id + (*hi - *lo) as usize + 1));
                            }
                            _ => {
                                need_ast = true;
                            }
                        } }, Insn::NbaAssignArray(b_nba_assign_array) => { let (arr, _, _, _) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width); match arr.as_ref() {
                            super::bytecode::ArrayOperand::Dense {
                                first_id, lo, hi, ..
                            } if hi >= lo => {
                                dense_array_spans
                                    .push((*first_id, *first_id + (*hi - *lo) as usize + 1));
                            }
                            _ => {
                                need_ast = true;
                            }
                        } }, Insn::NbaAssignArrayRange(b_nba_assign_array_range) => { let (arr, _, _, _, _) = (&b_nba_assign_array_range.array, &b_nba_assign_array_range.index_reg, &b_nba_assign_array_range.hi_reg, &b_nba_assign_array_range.lo_reg, &b_nba_assign_array_range.value_reg); match arr.as_ref() {
                            super::bytecode::ArrayOperand::Dense {
                                first_id, lo, hi, ..
                            } if hi >= lo => {
                                dense_array_spans
                                    .push((*first_id, *first_id + (*hi - *lo) as usize + 1));
                            }
                            _ => {
                                need_ast = true;
                            }
                        } },
                        Insn::StmtFallback(..)
                        | Insn::StoreDynElem(..)
                        | Insn::CallMethod(..)
                        | Insn::CallScopedMethod(..)
                        | Insn::CallFreeFunction(..)
                        | Insn::CallStaticScoped(..)
                        | Insn::CallCollMethod(..) => {
                            need_ast = true;
                        }
                        _ => {}
                    }
                }
            }
            if need_ast {
                let (_, writes) = super::elaborate::stmt_write_targets(&blk.stmt);
                for w in &writes {
                    check_write_name(
                        w,
                        &blk.scope,
                        &self.signal_name_to_id,
                        &cand_dst_ids,
                        &cand_leaves,
                        &mut disqualified_ids,
                        &mut disqualified_leaves,
                    );
                }
            }
        }
        if !dense_array_spans.is_empty() {
            dense_array_spans.sort_unstable();
            dense_array_spans.dedup();
            for &d in &cand_dst_ids {
                let idx = dense_array_spans.partition_point(|&(lo, _)| lo <= d);
                if idx > 0 && d < dense_array_spans[idx - 1].1 {
                    disqualified_ids.insert(d);
                }
            }
        }
        for ib in self
            .module
            .initial_blocks
            .iter()
            .chain(self.module.final_blocks.iter())
            .chain(self.module.static_init_blocks.iter())
        {
            let (_, writes) = super::elaborate::stmt_write_targets(&ib.stmt);
            for w in &writes {
                check_write_name(
                    w,
                    &ib.scope,
                    &self.signal_name_to_id,
                    &cand_dst_ids,
                    &cand_leaves,
                    &mut disqualified_ids,
                    &mut disqualified_leaves,
                );
            }
        }
        for ab in &self.module.always_blocks {
            let (_, writes) = super::elaborate::stmt_write_targets(&ab.stmt);
            for w in &writes {
                check_write_name(
                    w,
                    &ab.scope,
                    &self.signal_name_to_id,
                    &cand_dst_ids,
                    &cand_leaves,
                    &mut disqualified_ids,
                    &mut disqualified_leaves,
                );
            }
        }
        for p in &self.module.pending_initial {
            let (_, writes) = super::elaborate::stmt_write_targets(&p.source);
            for w in &writes {
                check_write_name(
                    w,
                    "",
                    &self.signal_name_to_id,
                    &cand_dst_ids,
                    &cand_leaves,
                    &mut disqualified_ids,
                    &mut disqualified_leaves,
                );
            }
        }
        for p in &self.module.pending_always {
            let (_, writes) = super::elaborate::stmt_write_targets(&p.source);
            for w in &writes {
                check_write_name(
                    w,
                    "",
                    &self.signal_name_to_id,
                    &cand_dst_ids,
                    &cand_leaves,
                    &mut disqualified_ids,
                    &mut disqualified_leaves,
                );
            }
        }
        let mut seen_routine_items: HashSet<usize> = HashSet::default();
        for t in self.module.tasks.values() {
            let ptr = std::sync::Arc::as_ptr(t.items.as_arc()) as usize;
            if !seen_routine_items.insert(ptr) {
                continue;
            }
            for st in &t.items {
                let (_, writes) = super::elaborate::stmt_write_targets(st);
                for w in &writes {
                    check_write_name(
                        w,
                        "",
                        &self.signal_name_to_id,
                        &cand_dst_ids,
                        &cand_leaves,
                        &mut disqualified_ids,
                        &mut disqualified_leaves,
                    );
                }
            }
        }
        for f in self.module.functions.values() {
            let ptr = std::sync::Arc::as_ptr(f.items.as_arc()) as usize;
            if !seen_routine_items.insert(ptr) {
                continue;
            }
            for st in &f.items {
                let (_, writes) = super::elaborate::stmt_write_targets(st);
                for w in &writes {
                    check_write_name(
                        w,
                        "",
                        &self.signal_name_to_id,
                        &cand_dst_ids,
                        &cand_leaves,
                        &mut disqualified_ids,
                        &mut disqualified_leaves,
                    );
                }
            }
        }

        // Phase 3: build `CaseCtl` slots for verified candidates.
        let offs = &self.comb_dep_offsets;
        let fanout = |s: u32| -> u32 {
            let s = s as usize;
            if s < nsig { offs[s + 1] - offs[s] } else { 0 }
        };
        let mut hot_ok: HashMap<u32, bool> = HashMap::default();
        let mut picked: Vec<(usize, Vec<u32>, CaseCtl)> = Vec::new();

        for cand in cands {
            let eidx = cand.eidx;
            let entry = &self.comb_entries[eidx];
            let mut dsts_ok = true;
            for &dst in &entry.cold.write_signal_ids {
                let dst = dst as usize;
                if comb_writers.get(&dst).copied().unwrap_or(0) != 1
                    || disqualified_ids.contains(&dst)
                {
                    dsts_ok = false;
                    break;
                }
                if let Some(name) = self.name_opt(dst) {
                    let leaf = name.rsplit('.').next().unwrap_or(name);
                    if disqualified_leaves.contains(leaf) {
                        dsts_ok = false;
                        break;
                    }
                }
            }
            if !dsts_ok {
                continue;
            }
            let sel_sigs: &[u32] = if cand.sel_sig1 == u32::MAX {
                &[cand.sel_sig0]
            } else {
                &[cand.sel_sig0, cand.sel_sig1]
            };
            if sel_sigs.iter().any(|&s| {
                self.is_clock_tree_signal
                    .get(s as usize)
                    .copied()
                    .unwrap_or(false)
            }) {
                continue;
            }
            let e = eidx as u32;
            let edge_range = |sig: u32| -> (usize, usize) {
                let s = sig as usize;
                if s >= nsig {
                    return (0, 0);
                }
                let (lo, hi) = (offs[s] as usize, offs[s + 1] as usize);
                let deps = &self.comb_dep_entries[lo..hi];
                let k = lo + deps.partition_point(|&d| d < e);
                let mut k2 = k;
                while k2 < hi && self.comb_dep_entries[k2] == e {
                    k2 += 1;
                }
                (k, k2)
            };
            let mut sels_ok = true;
            for &s in sel_sigs {
                let (lo, hi) = edge_range(s);
                if lo == hi || self.comb_dep_edges[lo..hi].iter().any(|d| d.mask == 0) {
                    sels_ok = false;
                    break;
                }
            }
            if !sels_ok {
                continue;
            }

            // Collect non-selector reads that are absent from at least one arm.
            let mut maskable: Vec<(u32, u32, u32, u32, u64)> = Vec::new(); // (fo, sig, pos, npos, smask)
            for &r in &entry.cold.read_signal_ids {
                let r32 = r as u32;
                if sel_sigs.contains(&r32) {
                    continue;
                }
                if cand.arm_reads.iter().all(|ar| ar.contains(&r32)) {
                    continue;
                }
                let ok = *hot_ok.entry(r32).or_insert_with(|| {
                    let s = r32 as usize;
                    s < nsig
                        && self.comb_dep_edges[offs[s] as usize..offs[s + 1] as usize]
                            .iter()
                            .all(|d| d.mask != 0)
                });
                if !ok {
                    continue;
                }
                let (k0, k1) = edge_range(r32);
                if k0 == k1 {
                    continue;
                }
                let sm = self.comb_dep_edges[k0].mask;
                if sm == 0 || self.comb_dep_edges[k0..k1].iter().any(|d| d.mask != sm) {
                    continue;
                }
                maskable.push((fanout(r32), r32, k0 as u32, (k1 - k0) as u32, sm));
            }
            if maskable.is_empty() {
                continue;
            }
            // Keep highest-fanout edges if > 64 (sound: remaining edges stay active).
            maskable.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            if maskable[0].0 < CASE_CTL_MIN_FANOUT {
                continue;
            }
            maskable.truncate(64);

            // Compute per-arm maskable-edge bitsets.
            let mut per_arm_mask: Vec<u64> = Vec::with_capacity(cand.arm_reads.len());
            for ar in &cand.arm_reads {
                let mut m = 0u64;
                for (bit_i, &(_, sig, _, _, _)) in maskable.iter().enumerate() {
                    if !ar.contains(&sig) {
                        m |= 1u64 << bit_i;
                    }
                }
                per_arm_mask.push(m);
            }
            if per_arm_mask.iter().all(|&m| m == 0) {
                continue;
            }
            let arm_masks: Box<[u64]> = cand
                .val_to_arm
                .iter()
                .map(|&ai| per_arm_mask[ai as usize])
                .collect();
            let default_mask = per_arm_mask[cand.default_arm as usize];

            if self.ctl_sig.len() < nsig {
                self.ctl_sig.resize(nsig, false);
            }
            let mut edges: Vec<(u32, u32, u64)> = Vec::with_capacity(maskable.len());
            for (_, sig, pos, npos, sm) in maskable {
                self.ctl_sig[sig as usize] = true;
                edges.push((pos, npos, sm));
            }
            let dsts_u32: Vec<u32> = entry
                .cold
                .write_signal_ids
                .iter()
                .map(|&d| d as u32)
                .collect();
            picked.push((
                eidx,
                dsts_u32,
                CaseCtl {
                    sel_sig0: cand.sel_sig0,
                    sel_lo0: cand.sel_lo0,
                    sel_w0: cand.sel_w0,
                    sel_sig1: cand.sel_sig1,
                    sel_lo1: cand.sel_lo1,
                    arm_masks,
                    default_mask,
                    edges: edges.into_boxed_slice(),
                    cur_masked: 0,
                },
            ));
        }

        if picked.is_empty() {
            return;
        }
        self.case_ctl_by_entry.resize(n_entries, u32::MAX);
        for (eidx, dsts, c) in picked {
            let slot = self.case_ctl.len() as u32;
            self.case_ctl_by_entry[eidx] = slot;
            for d in dsts {
                self.case_ctl_dsts.push((d, slot));
            }
            self.case_ctl.push(c);
        }
        self.case_ctl_dsts.sort_unstable();
        sim_dbg_eprintln!(
            "[CASE-CTL] {} combinational always blocks dynamically mask inactive-arm inputs",
            self.case_ctl.len()
        );
    }

    pub(super) fn case_ctl_rearm(&mut self, slot: u32) {
        let Some(c) = self.case_ctl.get_mut(slot as usize) else {
            return;
        };
        let mut m = c.cur_masked;
        if m == 0 {
            return;
        }
        c.cur_masked = 0;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let (pos, npos, smask) = c.edges[i];
            let (lo, hi) = (pos as usize, (pos + npos) as usize);
            if let Some(es) = self.comb_dep_edges.get_mut(lo..hi) {
                for e in es {
                    e.mask = smask;
                }
            }
        }
    }

    #[inline(always)]
    pub(super) fn case_ctl_update(&mut self, eidx: usize, dep_edges: &mut [DepEdge]) {
        let Some(&slot) = self.case_ctl_by_entry.get(eidx) else {
            return;
        };
        if slot == u32::MAX {
            return;
        }
        let want_mask = if self.proc_depth != 0
            || self.in_pre_process_settle
            || self.warn_x
            || !self.forced_signals.is_empty()
        {
            0u64
        } else {
            let c = unsafe { self.case_ctl.get_unchecked(slot as usize) };
            let read = |sig: u32, lo: u32, width: u16| {
                let tbl = unsafe { self.signal_table.get_unchecked(sig as usize) };
                if lo == 0 && u32::from(width) == tbl.width {
                    tbl.raw_bits()
                } else if tbl.width <= 64 {
                    Self::raw_bits_slice(tbl, lo as u16, width)
                } else {
                    // §11.5.1: a narrow part-select can start beyond bit 65535.
                    tbl.slice_bits_swar(lo as usize, usize::from(width))
                }
            };
            let (v, x) = if c.sel_sig1 == u32::MAX {
                read(c.sel_sig0, c.sel_lo0, c.sel_w0)
            } else {
                let (v1, x1) = read(c.sel_sig0, c.sel_lo0, 1);
                let (v0, x0) = read(c.sel_sig1, c.sel_lo1, 1);
                (((v1 & 1) << 1) | (v0 & 1), (x1 | x0) & 1)
            };
            if x != 0 {
                0u64
            } else {
                let vu = v as usize;
                if vu < c.arm_masks.len() {
                    unsafe { *c.arm_masks.get_unchecked(vu) }
                } else {
                    c.default_mask
                }
            }
        };
        let c = unsafe { self.case_ctl.get_unchecked_mut(slot as usize) };
        let mut diff = want_mask ^ c.cur_masked;
        if diff == 0 {
            return;
        }
        c.cur_masked = want_mask;
        while diff != 0 {
            let i = diff.trailing_zeros() as usize;
            diff &= diff - 1;
            let (pos, npos, smask) = unsafe { *c.edges.get_unchecked(i) };
            let m = if (want_mask >> i) & 1 != 0 { 0 } else { smask };
            let (lo, hi) = (pos as usize, (pos + npos) as usize);
            if let Some(es) = dep_edges.get_mut(lo..hi) {
                for e in es {
                    e.mask = m;
                }
            }
        }
    }

    /// Register dynamic controlling-value edge masking (`TsCtl`) for a
    /// specialized two-state arena entry (`TS_AND_EQ`, `TS_AND_BIT`,
    /// `TS_AND2`, `TS_OR2`, `TS_MUX_STREAM`, `TS_WMUX_STREAM`, `TS_REPL_MASK`)
    /// once its static edge masks are in `comb_dep_edges`.
    /// Returns true if a slot was registered (caller sorts `ts_ctl_dsts`).
    pub(super) fn ts_ctl_try_register(&mut self, eidx: usize) -> bool {
        use super::bytecode::TsInsn::*;
        const TS_CTL_MIN_FANOUT: u32 = 16;
        const TS_MUX_MIN_FANOUT: u32 = 4;
        if !self.ctl_on
            || !self.sdf_delays.is_empty()
            || self.comb_dep_edges.len() != self.comb_dep_entries.len()
        {
            return false;
        }
        if self.ts_ctl_by_entry.get(eidx).copied().unwrap_or(u32::MAX) != u32::MAX {
            return false;
        }
        let Some(h) = self.ts_hdr.get(eidx).copied() else {
            return false;
        };
        let kind = h.kind();
        if !matches!(
            kind,
            Self::TS_AND_EQ
                | Self::TS_AND_BIT
                | Self::TS_AND2
                | Self::TS_OR2
                | Self::TS_MUX_STREAM
                | Self::TS_WMUX_STREAM
                | Self::TS_REPL_MASK
                | Self::TS_WREPL_MASK
        ) {
            return false;
        }
        let Some(entry) = self.comb_entries.get(eidx) else {
            return false;
        };
        if entry.has_unresolved_reads
            || !matches!(entry.item, CombItem::CompiledContAssign { .. })
            || self
                .is_clock_tree_entry
                .get(eidx)
                .copied()
                .unwrap_or(false)
        {
            return false;
        }
        let nsig = self.comb_dep_offsets.len().saturating_sub(1);
        let offs = &self.comb_dep_offsets;
        let fanout = |s: u32| -> u32 {
            let s = s as usize;
            if s < nsig { offs[s + 1] - offs[s] } else { 0 }
        };
        let insns = &self.ts_arena[h.off as usize..h.off as usize + h.len()];
        let (dst, en, data0, data1_opt, ctl_is_sig2, min_fo): (
            u32,
            u32,
            u32,
            Option<u32>,
            bool,
            u32,
        ) = match kind {
            Self::TS_AND_EQ => match insns {
                [
                    LoadSigSigRange {
                        sig: en, sig2: s1, ..
                    },
                    SigRangeEq { sig: s2, .. },
                    LogAndStore { sig: dst, .. },
                ]
                | [
                    LoadSig { sig: en, .. },
                    SigRangeW { sig: s1, .. },
                    SigRangeEq { sig: s2, .. },
                    LogAndStore { sig: dst, .. },
                ]
                | [
                    LoadSigSigRange {
                        sig: en, sig2: s1, ..
                    },
                    SigRangeW { sig: s2, .. },
                    Eq { .. },
                    LogAndStore { sig: dst, .. },
                ]
                | [
                    LoadSig { sig: en, .. },
                    SigRangeW { sig: s1, .. },
                    SigRangeW { sig: s2, .. },
                    Eq { .. },
                    LogAndStore { sig: dst, .. },
                ] => {
                    let d1 = if s1 == s2 { None } else { Some(*s2) };
                    (*dst, *en, *s1, d1, false, TS_CTL_MIN_FANOUT)
                }
                _ => return false,
            },
            Self::TS_AND_BIT => match insns {
                [
                    LoadSigSigRange {
                        sig: en, sig2: s1, ..
                    },
                    Bit { .. },
                    LogAndStore { sig: dst, .. },
                ]
                | [
                    LoadSig { sig: en, .. },
                    SigRangeW { sig: s1, .. },
                    Bit { .. },
                    LogAndStore { sig: dst, .. },
                ]
                | [
                    LoadSig { sig: en, .. },
                    SigBit { sig: s1, .. } | SigBitW { sig: s1, .. },
                    LogAndStore { sig: dst, .. },
                ] => (*dst, *en, *s1, None, false, TS_CTL_MIN_FANOUT),
                _ => return false,
            },
            Self::TS_AND2 | Self::TS_OR2 => match insns {
                [
                    LoadSig2 { sig1, sig2, .. },
                    LogAndStore { sig: dst, .. } | LogOrStore { sig: dst, .. },
                ] => {
                    if fanout(*sig1) >= fanout(*sig2) {
                        (*dst, *sig2, *sig1, None, true, TS_CTL_MIN_FANOUT)
                    } else {
                        (*dst, *sig1, *sig2, None, false, TS_CTL_MIN_FANOUT)
                    }
                }
                _ => return false,
            },
            Self::TS_MUX_STREAM => match insns {
                [
                    LoadSigSigRange {
                        sig: sel,
                        sig2: yes,
                        ..
                    },
                    LoadSig { sig: no, .. }
                    | SigRange { sig: no, .. }
                    | SigRangeW { sig: no, .. },
                    Sel { .. },
                    Store { sig: dst, .. }
                    | RangeStore { sig: dst, .. }
                    | RangeStoreW { sig: dst, .. },
                ]
                | [
                    LoadSig { sig: sel, .. },
                    LoadSig { sig: yes, .. }
                    | SigRange { sig: yes, .. }
                    | SigRangeW { sig: yes, .. },
                    LoadSig { sig: no, .. }
                    | SigRange { sig: no, .. }
                    | SigRangeW { sig: no, .. },
                    Sel { .. },
                    Store { sig: dst, .. }
                    | RangeStore { sig: dst, .. }
                    | RangeStoreW { sig: dst, .. },
                ] => {
                    if yes == no {
                        return false;
                    }
                    (*dst, *sel, *yes, Some(*no), false, TS_MUX_MIN_FANOUT)
                }
                _ => return false,
            },
            Self::TS_WMUX_STREAM => match insns {
                [
                    LoadSig { sig: sel, .. },
                    WLoadSig { sig: yes, .. } | WSigRange { sig: yes, .. },
                    WLoadSig { sig: no, .. } | WSigRange { sig: no, .. },
                    WSel { .. },
                    WStore { sig: dst, .. } | WRangeStore { sig: dst, .. },
                ] => {
                    if yes == no {
                        return false;
                    }
                    (*dst, *sel, *yes, Some(*no), false, TS_MUX_MIN_FANOUT)
                }
                _ => return false,
            },
            Self::TS_REPL_MASK => match insns {
                [
                    LoadSigRepl { sig: en, .. },
                    SigRangeAnd { sig: src, .. },
                    Store { sig: dst, .. }
                    | RangeStore { sig: dst, .. }
                    | RangeStoreW { sig: dst, .. },
                ]
                | [
                    LoadSigRepl { sig: en, .. },
                    LoadSig { sig: src, .. }
                    | SigRange { sig: src, .. }
                    | SigRangeW { sig: src, .. },
                    And { .. },
                    Store { sig: dst, .. }
                    | RangeStore { sig: dst, .. }
                    | RangeStoreW { sig: dst, .. },
                ] => (*dst, *en, *src, None, false, TS_MUX_MIN_FANOUT),
                _ => return false,
            },
            Self::TS_WREPL_MASK => match insns {
                [
                    LoadSig { sig: en, .. },
                    WRepl { .. },
                    WLoadSig { sig: src, .. } | WSigRange { sig: src, .. },
                    WAnd { .. },
                    WStore { sig: dst, .. } | WRangeStore { sig: dst, .. },
                ]
                | [
                    WLoadSig { sig: src, .. } | WSigRange { sig: src, .. },
                    LoadSig { sig: en, .. },
                    WRepl { .. },
                    WAnd { .. },
                    WStore { sig: dst, .. } | WRangeStore { sig: dst, .. },
                ] => (*dst, *en, *src, None, false, TS_MUX_MIN_FANOUT),
                _ => return false,
            },
            _ => return false,
        };
        let max_fo = fanout(data0).max(data1_opt.map_or(0, fanout));
        if max_fo < min_fo {
            return false;
        }
        // Distinctness & declared-net check (mirrors `ctl_build`).
        if dst == en
            || dst == data0
            || data1_opt == Some(dst)
            || en == data0
            || data1_opt == Some(en)
        {
            return false;
        }
        if !self
            .name_opt(dst as usize)
            .is_some_and(|n| self.module.nets.contains(n))
        {
            return false;
        }
        if self
            .is_clock_tree_signal
            .get(en as usize)
            .copied()
            .unwrap_or(false)
        {
            return false;
        }
        let e = eidx as u32;
        let edge_range = |sig: u32| -> (usize, usize) {
            let s = sig as usize;
            if s >= nsig {
                return (0, 0);
            }
            let (lo, hi) = (offs[s] as usize, offs[s + 1] as usize);
            let deps = &self.comb_dep_entries[lo..hi];
            let k = lo + deps.partition_point(|&d| d < e);
            let mut k2 = k;
            while k2 < hi && self.comb_dep_entries[k2] == e {
                k2 += 1;
            }
            (k, k2)
        };
        // Controlling input must have an active edge to `eidx` (never masked).
        let (en_lo, en_hi) = edge_range(en);
        if en_lo == en_hi
            || self.comb_dep_edges[en_lo..en_hi]
                .iter()
                .any(|d| d.mask == 0)
        {
            return false;
        }
        let (k0, k0_end) = edge_range(data0);
        if k0 == k0_end {
            return false;
        }
        let smask0 = self.comb_dep_edges[k0].mask;
        if smask0 == 0
            || self.comb_dep_edges[k0..k0_end]
                .iter()
                .any(|d| d.mask != smask0)
        {
            return false;
        }
        let (pos1, npos1, smask1) = if let Some(data1) = data1_opt {
            let (k1, k1_end) = edge_range(data1);
            if k1 == k1_end {
                return false;
            }
            let sm1 = self.comb_dep_edges[k1].mask;
            if sm1 == 0
                || self.comb_dep_edges[k1..k1_end]
                    .iter()
                    .any(|d| d.mask != sm1)
            {
                return false;
            }
            (k1 as u32, (k1_end - k1) as u32, sm1)
        } else {
            (0, 0, 0)
        };
        if self.ctl_sig.len() < nsig {
            self.ctl_sig.resize(nsig, false);
        }
        self.ctl_sig[data0 as usize] = true;
        if let Some(data1) = data1_opt {
            self.ctl_sig[data1 as usize] = true;
        }
        let slot = self.ts_ctl.len() as u32;
        self.ts_ctl.push(TsCtl {
            pos0: k0 as u32,
            npos0: (k0_end - k0) as u32,
            smask0,
            pos1,
            npos1,
            smask1,
            mask_state: 0,
            ctl_is_sig2,
        });
        if self.ts_ctl_by_entry.len() <= eidx {
            self.ts_ctl_by_entry.resize(self.comb_entries.len(), u32::MAX);
        }
        self.ts_ctl_by_entry[eidx] = slot;
        self.ts_ctl_dsts.push((dst, slot));
        true
    }

    /// Resolve the dispatch plan for a comb entry: two-state island if the
    /// block lowers, else the compiled native fn, else the interpreter.
    /// Mirrors the decision order of the unplanned dispatch exactly.
    pub(super) fn resolve_comb_plan(
        &mut self,
        eidx: usize,
        compiled: &super::bytecode::CompiledBlock,
    ) -> CombPlan {
        // Reuse try_two_state's lazy lowering slot (also keeps XEZIM_TWO_STATE
        // and the XEZIM_TS_DBG bail reporting behavior identical).
        use std::sync::OnceLock;
        static ON: OnceLock<bool> = OnceLock::new();
        let ts_on =
            *ON.get_or_init(|| !matches!(std::env::var("XEZIM_TWO_STATE").as_deref(), Ok("0")));
        if ts_on {
            if eidx >= self.ts_comb.len() {
                self.ts_comb.resize(eidx + 1, TsSlot::Untried);
            }
            if matches!(self.ts_comb[eidx], TsSlot::Untried) {
                let lowered = super::bytecode::lower_two_state(
                    compiled,
                    &self.signal_widths,
                    &self.signal_signed,
                    &self.signal_real,
                    &self.array_first_id,
                );
                self.ts_comb[eidx] = match lowered {
                    Some(ts) => {
                        if self.ts_hdr.len() <= eidx {
                            self.ts_hdr.resize(eidx + 1, TsHdr::default());
                        }
                        if ts.insns.len() <= TS_HDR_LEN_MAX
                            && ts.num_regs <= u16::MAX as u32
                            && self.ts_arena.len() < (u32::MAX as usize - ts.insns.len())
                        {
                            let off = self.ts_arena.len() as u32;
                            self.ts_arena.extend(ts.insns.iter().cloned());
                            let base_kind = Self::ts_kind_of(&ts);
                            let kind = if !cfg!(feature = "opcode-census") {
                                if base_kind == 1 {
                                    if Self::is_slice_transfer(&ts.insns) {
                                        Self::TS_SLICE_TRANSFER
                                    } else if Self::is_and_eq_stream(&ts.insns) {
                                        Self::TS_AND_EQ
                                    } else if Self::is_and_bit_stream(&ts.insns) {
                                        Self::TS_AND_BIT
                                    } else if Self::is_and2_stream(&ts.insns) {
                                        Self::TS_AND2
                                    } else if Self::is_or2_stream(&ts.insns) {
                                        Self::TS_OR2
                                    } else if Self::is_eq_store_stream(&ts.insns) {
                                        Self::TS_EQ_STORE
                                    } else if Self::is_repl_mask_stream(&ts.insns) {
                                        Self::TS_REPL_MASK
                                    } else if Self::is_and_redor_stream(&ts.insns) {
                                        Self::TS_AND_REDOR
                                    } else if self.ts_mux_stream_on && Self::is_mux_stream(&ts.insns)
                                    {
                                        Self::TS_MUX_STREAM
                                    } else {
                                        base_kind
                                    }
                                } else if base_kind == 3 || base_kind == 4 {
                                    if Self::is_wrepl_mask_stream(&ts.insns) {
                                        Self::TS_WREPL_MASK
                                    } else if self.ts_mux_stream_on && Self::is_wmux_stream(&ts.insns)
                                    {
                                        Self::TS_WMUX_STREAM
                                    } else {
                                        base_kind
                                    }
                                } else {
                                    base_kind
                                }
                            } else {
                                base_kind
                            };
                            self.ts_hdr[eidx] = TsHdr {
                                off,
                                len_kind: (ts.insns.len() as u16)
                                    | ((kind as u16) << TS_HDR_KIND_SHIFT),
                                num_regs: ts.num_regs as u16,
                            };
                            if self.ts_hdr_tsx.len() <= eidx {
                                self.ts_hdr_tsx.resize(eidx + 1, 0);
                            }
                            self.ts_hdr_tsx[eidx] = ts.tsx as u8;
                        } else {
                            self.ts_has_overflow = true;
                        }
                        self.bit_sens_pending.push(eidx as u32);
                        TsSlot::Yes(std::sync::Arc::new(ts))
                    }
                    None => {
                        if std::env::var("XEZIM_TS_DBG").is_ok() {
                            let (bi, bop) = super::bytecode::ts_last_bail();
                            eprintln!(
                                "[TS-NO] comb eidx={} bail at #{} opcode={} insns={}",
                                eidx,
                                bi,
                                bop,
                                compiled.instructions.len()
                            );
                        }
                        TsSlot::No
                    }
                };
            }
            if let TsSlot::Yes(ts) = &self.ts_comb[eidx] {
                return CombPlan::Ts(ts.clone());
            }
        }
        #[cfg(feature = "jit")]
        if matches!(self.comb_jit_fns.get(eidx), Some(Some(_))) {
            return CombPlan::Jit;
        }
        #[cfg(feature = "jit")]
        if matches!(self.comb_tpl_fns.get(eidx), Some(Some(_))) {
            return CombPlan::Tpl;
        }
        CombPlan::Interp
    }

    /// XEZIM_COMB_PATHS=1 end-of-sim report for EDGE blocks that ran on the
    /// interpreter: ranked by VM instructions, with the two-state bail.
    /// XEZIM_COMB_PATHS=1: comb entries ranked by evaluations, with the
    /// share repeated inside one time step (several delta cycles).
    pub(super) fn dump_comb_evals(&mut self) {
        if !self.trace_comb_paths || self.comb_eval_counts.is_empty() {
            return;
        }
        let tot: u64 = self.comb_eval_counts.iter().map(|c| c[0]).sum();
        let same: u64 = self.comb_eval_counts.iter().map(|c| c[1]).sum();
        let mut ranked: Vec<(usize, [u64; 2])> = self
            .comb_eval_counts
            .iter()
            .enumerate()
            .map(|(i, c)| (i, *c))
            .filter(|(_, c)| c[0] > 0)
            .collect();
        ranked.sort_by_key(|(_, c)| std::cmp::Reverse(c[0]));
        eprintln!(
            "[EVALS] entries={} evals={} same_time_repeats={} ({:.1}%)",
            ranked.len(),
            tot,
            same,
            100.0 * same as f64 / tot.max(1) as f64
        );
        // Cumulative share by rank buckets.
        let mut acc = 0u64;
        for (rank, (_, c)) in ranked.iter().enumerate() {
            acc += c[0];
            if [10usize, 100, 300, 1000, 3000, 10000].contains(&(rank + 1)) {
                eprintln!(
                    "[EVALS] top {:>5} entries: {:.1}% of evals",
                    rank + 1,
                    100.0 * acc as f64 / tot.max(1) as f64
                );
            }
        }
        let mut kind_hist: std::collections::HashMap<&'static str, u64> =
            std::collections::HashMap::new();
        for (eidx, c) in ranked.iter() {
            let kind = match self.comb_entries.get(*eidx).map(|e| &e.item) {
                Some(CombItem::Noop) => "Noop",
                Some(CombItem::ContAssign { .. }) => "ContAssign",
                Some(CombItem::DirectCopy { .. }) => "DirectCopy",
                Some(CombItem::FastDirectCopy { .. }) => "FastDirectCopy",
                Some(CombItem::FastDirectFanout { .. }) => "FastDirectFanout",
                Some(CombItem::FusedBufFanout { .. }) => "FusedBufFanout",
                Some(CombItem::FusedAndFanout { .. }) => "FusedAndFanout",
                Some(CombItem::CompiledContAssign { .. }) => "CompiledContAssign",
                Some(CombItem::AlwaysBlock { .. }) => "AlwaysBlock",
                Some(CombItem::CompiledAlwaysBlock { .. }) => "CompiledAlwaysBlock",
                Some(CombItem::FusedGate { .. }) => "FusedGate",
                Some(CombItem::VectorGate { .. }) => "VectorGate",
                Some(_) => "other",
                None => "?",
            };
            *kind_hist.entry(kind).or_insert(0) += c[0];
        }
        let mut kh: Vec<_> = kind_hist.into_iter().collect();
        kh.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (k, n) in kh {
            eprintln!(
                "[EVALS] kind {:<20} {:>12} ({:.1}%)",
                k,
                n,
                100.0 * n as f64 / tot.max(1) as f64
            );
        }
        // Fused single-bit gates: where does their output go? Weighted by
        // evals. A gate whose only comb consumer is one two-state entry can
        // be absorbed into it.
        {
            let mut h: std::collections::HashMap<&'static str, u64> =
                std::collections::HashMap::new();
            let mut dst_bits_multi = 0u64;
            for (eidx, c) in ranked.iter() {
                let Some(CombItem::FusedGate { op }) =
                    self.comb_entries.get(*eidx).map(|e| &e.item)
                else {
                    continue;
                };
                let dst = match op {
                    FusedGate::Buf1 { dst, .. }
                    | FusedGate::Bin2 { dst, .. }
                    | FusedGate::Mux2 { dst, .. }
                    | FusedGate::UdpLut3 { dst, .. }
                    | FusedGate::UdpCombLut { dst, .. } => *dst,
                };
                let id = dst.sig_id as usize;
                if self.signal_widths.get(id).copied().unwrap_or(1) > 1 {
                    dst_bits_multi += c[0];
                }
                let (lo, hi) = if id + 1 < self.comb_dep_offsets.len() {
                    (
                        self.comb_dep_offsets[id] as usize,
                        self.comb_dep_offsets[id + 1] as usize,
                    )
                } else {
                    (0, 0)
                };
                let cons: Vec<usize> = self.comb_dep_entries[lo..hi]
                    .iter()
                    .map(|&e| e as usize)
                    .collect();
                let key: &'static str = match cons.len() {
                    0 => "fanout0 (edge/process readers only)",
                    1 => {
                        let ce = cons[0];
                        let ts = self.ts_hdr.get(ce).map_or(0, |h| h.kind()) != 0;
                        match self.comb_entries.get(ce).map(|e| &e.item) {
                            Some(CombItem::FusedGate { .. }) => "fanout1 -> gate",
                            Some(CombItem::CompiledContAssign { .. }) => {
                                if ts {
                                    "fanout1 -> TS contassign"
                                } else {
                                    "fanout1 -> interp contassign"
                                }
                            }
                            Some(CombItem::CompiledAlwaysBlock { .. }) => {
                                if ts {
                                    "fanout1 -> TS always"
                                } else {
                                    "fanout1 -> interp always"
                                }
                            }
                            _ => "fanout1 -> other",
                        }
                    }
                    2 => "fanout2",
                    3..=4 => "fanout3-4",
                    _ => "fanout5+",
                };
                *h.entry(key).or_insert(0) += c[0];
            }
            let mut hv: Vec<_> = h.into_iter().collect();
            hv.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            for (k, n) in hv {
                eprintln!(
                    "[EVALS] gate {:<40} {:>12} ({:.1}% of all evals)",
                    k,
                    n,
                    100.0 * n as f64 / tot.max(1) as f64
                );
            }
            eprintln!(
                "[EVALS] gate dst in multi-bit signal: {} evals",
                dst_bits_multi
            );
        }
        // Entries that evaluate at (nearly) every clock edge.
        let max = ranked.first().map(|(_, c)| c[0]).unwrap_or(0);
        for frac in [1.0f64, 0.66, 0.5, 0.33] {
            let thr = (max as f64 * frac) as u64;
            let n = ranked.iter().filter(|(_, c)| c[0] >= thr).count();
            let sum: u64 = ranked
                .iter()
                .filter(|(_, c)| c[0] >= thr)
                .map(|(_, c)| c[0])
                .sum();
            eprintln!(
                "[EVALS] entries with evals >= {:.2} x max: {} entries, {:.1}% of evals",
                frac,
                n,
                100.0 * sum as f64 / tot.max(1) as f64
            );
        }
        let top_n: usize = std::env::var("XEZIM_EVALS_TOP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(40);
        for (rank, (eidx, c)) in ranked.iter().take(top_n).enumerate() {
            let (scope, ninsn, nreads) = match self.comb_entries.get(*eidx) {
                Some(e) => (
                    e.cold.scope_hint.as_deref().unwrap_or("?"),
                    match &e.item {
                        CombItem::CompiledContAssign { compiled, .. }
                        | CombItem::CompiledAlwaysBlock { compiled, .. } => {
                            compiled.instructions.len()
                        }
                        _ => 0,
                    },
                    e.cold.read_signal_ids.len(),
                ),
                None => ("?", 0, 0),
            };
            let ts = self.comb_path_counts.get(*eidx).map(|c| c[0]).unwrap_or(0);
            eprintln!(
                "[EVALS] #{rank} eidx={eidx} evals={} same_time={} ts={} insns={} reads={} scope={}",
                c[0], c[1], ts, ninsn, nreads, scope
            );
        }
    }

    pub(super) fn dump_edge_paths(&mut self) {
        if !self.trace_comb_paths || self.edge_path_counts.is_empty() {
            return;
        }
        let mut ranked: Vec<(usize, [u64; 2])> = self
            .edge_path_counts
            .iter()
            .enumerate()
            .filter(|(_, c)| c[1] > 0)
            .map(|(i, c)| (i, *c))
            .collect();
        ranked.sort_by_key(|(_, c)| std::cmp::Reverse(c[1]));
        let tot: u64 = ranked.iter().map(|(_, c)| c[1]).sum();
        eprintln!(
            "[EDGEPATH] interp edge blocks={} vm_insns={}",
            ranked.len(),
            tot
        );
        for (rank, (bi, c)) in ranked.iter().take(40).enumerate() {
            let Some(Some(cb)) = self.compiled_edge_blocks.get(*bi) else {
                continue;
            };
            let lowered = super::bytecode::lower_two_state(
                cb,
                &self.signal_widths,
                &self.signal_signed,
                &self.signal_real,
                &self.array_first_id,
            );
            let (bail, bail_i) = if lowered.is_some() {
                ("(lowers; guard/abort)", usize::MAX)
            } else {
                let (i, op) = super::bytecode::ts_last_bail();
                (op, i)
            };
            let scope = self
                .edge_block_scope
                .get(*bi)
                .and_then(|s| s.as_deref())
                .unwrap_or("?");
            eprintln!(
                "[EDGEPATH] #{rank} block={bi} fires={} vm_insns={} insns={} bail={}@{} why={} scope={}",
                c[0],
                c[1],
                cb.instructions.len(),
                bail,
                bail_i,
                super::bytecode::ts_last_gate(),
                scope
            );
            if rank < 12 {
                let ops: Vec<&'static str> = cb
                    .instructions
                    .iter()
                    .map(super::bytecode::insn_opcode_name)
                    .collect();
                eprintln!("[EDGEPATH]     {}", ops.join(" "));
            }
        }
    }

    /// End-of-sim assertion + functional coverage report.
    ///
    /// Always emits a one-line `[COV]` summary when at least one assertion
    /// site fired or one covergroup instance was sampled. When the env var
    /// `XEZIM_COV_DB` is set (or the default `xezim_cov.json` path is
    /// writable AND there is data to record), writes a native JSON coverage
    /// database, or UCIS 1.0 XML for a `.xml` / `.ucis` path, with per-site
    /// assertion counts and per-coverpoint / per-cross hit sets + sample totals.
    /// Write the assertion/code-coverage database to the default coverage DB
    /// path (`XEZIM_COV_DB`, then `set_coverage_db_path`, then
    /// `xezim_cov.json`). End-of-sim entry point.
    pub(super) fn emit_coverage_summary(&self) {
        let db_path = super::code_cov::coverage_db_path();
        self.write_coverage_database(&db_path, None);
    }

    /// Serialize the current assertion/code-coverage report and write it to
    /// the explicit `db_path` (JSON, or UCIS XML when the extension is
    /// `.xml`/`.ucis`). Reused by `$coverage_save(<type>, <name>)`; the
    /// serialization below is shared, not duplicated.
    pub(super) fn write_coverage_database(&self, db_path: &std::path::Path, ty: Option<i64>) -> bool {
        let n_assert_sites = self.assertion_stats.len();
        let mut tot_pass = 0u64;
        let mut tot_fail = 0u64;
        let mut k_assert_sites = 0usize;
        let mut k_assume_sites = 0usize;
        let mut k_cover_sites = 0usize;
        for s in self.assertion_stats.values() {
            tot_pass += s.pass_count;
            tot_fail += s.fail_count;
            match s.kind {
                0 => k_assert_sites += 1,
                1 => k_assume_sites += 1,
                _ => k_cover_sites += 1,
            }
        }
        let n_cg_instances = self
            .cg_heap
            .iter()
            .filter(|x| x.is_some())
            .count()
            .saturating_sub(0);
        let mut n_cp_bins_hit = 0usize;
        let mut n_cross_tuples_hit = 0usize;
        let mut tot_samples = 0u64;
        for inst in self.cg_heap.iter().flatten() {
            tot_samples += inst.sample_count;
            for set in inst.point_hits.values() {
                n_cp_bins_hit += set.len();
            }
            for set in inst.cross_hits.values() {
                n_cross_tuples_hit += set.len();
            }
        }

        if n_assert_sites == 0 && n_cg_instances == 0 && self.code_cov.is_none() {
            return false;
        }
        chatter!(
            "[COV] assertions: {} sites (assert={}, assume={}, cover={}) — \
             {} passes, {} fails",
            n_assert_sites,
            k_assert_sites,
            k_assume_sites,
            k_cover_sites,
            tot_pass,
            tot_fail
        );
        chatter!(
            "[COV] coverage: {} covergroup instances, {} samples, \
             {} unique coverpoint values, {} unique cross tuples",
            n_cg_instances,
            tot_samples,
            n_cp_bins_hit,
            n_cross_tuples_hit
        );

        // Coverage DB: skip if no data; the default path is used only when
        // there IS data (so unrelated runs don't drop files).
        let mut json = String::new();
        json.push_str("{\n");
        json.push_str(&format!("  \"sim_time\": {},\n", self.time));
        // §20.10: whether the run reached this point without a terminating
        // severity. `$fatal` (and `$stop`, which also ends a batch run) fail
        // the process, and nothing else in this database records that, so an
        // export that reports a pass/fail verdict — the UCIS `testStatus`
        // above all — can only be right if the database says it. A database
        // written before this field existed has no key, and readers keep
        // their previous heuristic; `$error` is not included because the
        // process still exits 0 unless `--error-exit` asks otherwise.
        json.push_str(&format!(
            "  \"test_status\": {},\n",
            !(self.saw_fatal || self.saw_stop)
        ));
        json.push_str(&format!("  \"assertion_sites\": {},\n", n_assert_sites));
        json.push_str(&format!("  \"assertion_pass_total\": {},\n", tot_pass));
        json.push_str(&format!("  \"assertion_fail_total\": {},\n", tot_fail));
        json.push_str("  \"assertions\": [\n");
        let mut sites: Vec<_> = self.assertion_stats.iter().collect();
        sites.sort_by_key(|(k, _)| **k);
        for (i, (key, st)) in sites.iter().enumerate() {
            // §16.5 / §16.14: a labelled site carries its label; an
            // unlabelled one has no `name` key.
            let name = self
                .assertion_labels
                .get(*key)
                .map(|l| format!("\"name\": \"{}\", ", json_escape(l)))
                .unwrap_or_default();
            let kind = match st.kind {
                0 => "assert",
                1 => "assume",
                _ => "cover",
            };
            let (off, place) = match st.loc {
                Some((src, off)) => (
                    off,
                    self.span_file_and_line(crate::ast::Span::from_usize(off, off + 1), src)
                        .map(|(f, l)| {
                            format!("\"file\": \"{}\", \"line\": {}, ", json_escape(&f), l)
                        })
                        .unwrap_or_default(),
                ),
                None => (0, String::new()),
            };
            json.push_str(&format!(
                "    {{{}{}\"span_start\": {}, \"kind\": \"{}\", \"pass\": {}, \"fail\": {}}}{}\n",
                name,
                place,
                off,
                kind,
                st.pass_count,
                st.fail_count,
                if i + 1 < sites.len() { "," } else { "" }
            ));
        }
        json.push_str("  ],\n");
        json.push_str("  \"covergroups\": [\n");
        let mut cg_items: Vec<&CovergroupInstance> = self.cg_heap.iter().flatten().collect();
        // Keep input order; the cg_heap index IS the instance handle.
        let _ = &mut cg_items;
        for (i, inst) in cg_items.iter().enumerate() {
            json.push_str(&format!(
                "    {{\"name\": \"{}\", \"samples\": {}, \"coverpoints\": {{",
                json_escape(&inst.cg_name),
                inst.sample_count
            ));
            let mut cp_iter = inst.point_hits.iter().peekable();
            while let Some((name, set)) = cp_iter.next() {
                json.push_str(&format!(
                    "\"{}\": {}{}",
                    json_escape(name),
                    set.len(),
                    if cp_iter.peek().is_some() { ", " } else { "" }
                ));
            }
            json.push_str("}, \"crosses\": {");
            let mut cr_iter = inst.cross_hits.iter().peekable();
            while let Some((name, set)) = cr_iter.next() {
                json.push_str(&format!(
                    "\"{}\": {}{}",
                    json_escape(name),
                    set.len(),
                    if cr_iter.peek().is_some() { ", " } else { "" }
                ));
            }
            // LRM §19.5 per-explicit-bin hit counts. Empty for coverpoints
            // that didn't declare bins.
            json.push_str("}, \"bins\": {");
            let mut b_iter = inst
                .bin_hits
                .iter()
                .chain(inst.cross_bin_hits.iter())
                .peekable();
            while let Some((name, count)) = b_iter.next() {
                json.push_str(&format!(
                    "\"{}\": {}{}",
                    json_escape(name),
                    count,
                    if b_iter.peek().is_some() { ", " } else { "" }
                ));
            }
            json.push_str("}}");
            if i + 1 < cg_items.len() {
                json.push(',');
            }
            json.push('\n');
        }
        json.push_str("  ]");
        if let Some(code) = self.code_coverage_json() {
            json.push_str(",\n");
            json.push_str(&code);
        }
        json.push_str("\n}\n");
        let xml = db_path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "xml" | "ucis"));
        let data = if xml {
            match crate::ucis::coverage_json_to_xml(&json, "xezim") {
                Ok(xml) => xml,
                Err(e) => {
                    eprintln!(
                        "[COV] warning: could not serialize UCIS XML {}: {}",
                        db_path.display(),
                        e
                    );
                    return false;
                }
            }
        } else {
            let Ok(payload) = self.native_coverage(ty) else { return false };
            json.truncate(json.len() - 3);
            json.push_str(",\n  \"xezim_counts\": ");
            json.push_str(&payload);
            json.push_str("\n}\n");
            json
        };
        match std::fs::write(db_path, data) {
            Ok(()) => {
                chatter!("[COV] wrote coverage DB to {}", db_path.display());
                true
            }
            Err(e) => {
                eprintln!("[COV] warning: could not write {}: {}", db_path.display(), e);
                false
            }
        }
    }

    pub(super) fn print_edge_block_stats(&self) {
        let mut opcode_counts: std::collections::HashMap<&'static str, u64> =
            std::collections::HashMap::new();
        let mut pair_counts: std::collections::HashMap<(&'static str, &'static str), u64> =
            std::collections::HashMap::new();
        let mut blocks: Vec<(u64, u64, usize, usize, u32, String)> = Vec::new();

        for (idx, count) in self.edge_block_exec_counts.iter().copied().enumerate() {
            if count == 0 {
                continue;
            }
            let Some(Some(cb)) = self.compiled_edge_blocks.get(idx) else {
                continue;
            };
            let mut max_width = 0u32;
            for insn in &cb.instructions {
                *opcode_counts
                    .entry(Self::edge_opcode_name(insn))
                    .or_insert(0) += count;
                if let Some(id) = Self::edge_insn_signal_id(insn) {
                    max_width = max_width.max(self.signal_widths.get(id).copied().unwrap_or(0));
                }
            }
            // Adjacent-pair census for fusion targeting: what consumes each
            // LoadConst, and what feeds each BranchIfFalse.
            for w in cb.instructions.windows(2) {
                use super::bytecode::Insn;
                if matches!(w[0], Insn::LoadConst(..)) {
                    *pair_counts
                        .entry(("LoadConst>", Self::edge_opcode_name(&w[1])))
                        .or_insert(0) += count;
                }
                if matches!(w[1], Insn::BranchIfFalse(..)) {
                    *pair_counts
                        .entry((">BranchIfFalse", Self::edge_opcode_name(&w[0])))
                        .or_insert(0) += count;
                }
            }
            let scope = self
                .edge_blocks
                .get(idx)
                .and_then(|b| b.resolved_sensitivities.first())
                .and_then(|sid| self.name_opt(sid.signal_id))
                .map(|s| s.to_string())
                .unwrap_or_else(|| "<no-sens>".to_string());
            blocks.push((
                count.saturating_mul(cb.instructions.len() as u64),
                count,
                idx,
                cb.instructions.len(),
                max_width,
                scope,
            ));
        }

        let mut op_vec: Vec<_> = opcode_counts.into_iter().collect();
        op_vec.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        eprintln!(
            "[EDGE_STATS] top opcodes by static estimate (block insns × fires; branches not followed):"
        );
        for (name, count) in op_vec.into_iter().take(24) {
            eprintln!("[EDGE_STATS]   {:>24}: {}", name, count);
        }

        let mut pair_vec: Vec<_> = pair_counts.into_iter().collect();
        pair_vec.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        eprintln!("[EDGE_STATS] top fusion-candidate pairs by dynamic count:");
        for ((tag, other), count) in pair_vec.into_iter().take(20) {
            eprintln!("[EDGE_STATS]   {:>16} {:<24}: {}", tag, other, count);
        }

        blocks.sort_by_key(|(dyn_insns, _, _, _, _, _)| std::cmp::Reverse(*dyn_insns));
        eprintln!("[EDGE_STATS] top blocks by dynamic bytecode count:");
        for (dyn_insns, count, idx, len, max_width, scope) in blocks.into_iter().take(20) {
            eprintln!(
                "[EDGE_STATS]   block={} execs={} len={} dyn_insns={} max_sig_width={} sens={}",
                idx, count, len, dyn_insns, max_width, scope
            );
        }
    }

    pub(super) fn edge_opcode_name(insn: &super::bytecode::Insn) -> &'static str {
        use super::bytecode::Insn;
        match insn {
            Insn::LoadSignalRangeDyn(..) => "LoadRngDyn",
            Insn::WaitDelayReg(..) => "WaitDly",
            Insn::WaitEdge(..) => "WaitEdge",
            Insn::CovHit(..) => "CovHit",
            Insn::AssertImm(..) => "AssertImm",
            Insn::QualViolation(..) => "QualViolation",
            Insn::QualCheck(..) => "QualCheck",
            Insn::CaseLut(..) => "CaseLut",
            Insn::CaseJump(..) => "CaseJump",
            Insn::CaseMaskJump(..) => "CaseMaskJump",
            Insn::CmpBranch(..) => "CmpBranch",
            Insn::CmpBranchConst(..) => "CmpBranchConst",
            Insn::MoveResize(..) => "MoveResize",
            Insn::Format(..) => "Format",
            Insn::StrOp(..) => "StrOp",
            Insn::BlockingAssignString(..) => "BlockingAssignString",
            Insn::LoadClassMember(..) => "LoadClassMember",
            Insn::StoreClassMember(..) => "StoreClassMember",
            Insn::CallMethod(..) => "CallMethod",
            Insn::CallScopedMethod(..) => "CallScopedMethod",
            Insn::LoadClassStatic(..) => "LoadClassStatic",
            Insn::StoreClassStatic(..) => "StoreClassStatic",
            Insn::LoadStaticLocal(..) => "LoadStaticLocal",
            Insn::StoreStaticLocal(..) => "StoreStaticLocal",
            Insn::MethodStaticUnset(..) => "MethodStaticUnset",
            Insn::LoadMethodStatic(..) => "LoadMethodStatic",
            Insn::StoreMethodStatic(..) => "StoreMethodStatic",
            Insn::ConstructObject(..) => "ConstructObject",
            Insn::ShallowCopy(..) => "ShallowCopy",
            Insn::CallStaticScoped(..) => "CallStaticScoped",
            Insn::CallFreeFunction(..) => "CallFreeFunction",
            Insn::CallCollMethod(..) => "CallCollMethod",
            Insn::LoadCollElem(..) => "LoadCollElem",
            Insn::NbaMember(..) => "NbaMember",
            Insn::StoreCollElem(..) => "StoreCollElem",
            Insn::Cast(..) => "Cast",
            Insn::ForeachKeys(..) => "ForeachKeys",
            Insn::ForeachNext(..) => "ForeachNext",
            Insn::RetCollection(..) => "RetCollection",
            Insn::CopyLocalQueue(..) => "CopyLocalQueue",
            Insn::AssignPendingColl(..) => "AssignPendingColl",
            Insn::LoadConst(..) => "LoadConst",
            Insn::LoadSignal(..) => "LoadSignal",
            Insn::LoadSignalSigned(..) => "LoadSignalSigned",
            Insn::LoadProcessLocal(..) => "LoadProcessLocal",
            Insn::AppendStruct(..) => "AppendStruct",
            Insn::NewSequence(..) => "NewSequence",
            Insn::ClassParameter(..) => "ClassParameter",
            Insn::FlushChannels(..) => "FlushChannels",
            Insn::Urandom(..) => "Urandom",
            Insn::DynamicBits(..) => "DynamicBits",
            Insn::InsideEq(..) => "InsideEq",
            Insn::BitQuery(..) => "BitQuery",
            Insn::LoadVifSignal(..) => "LoadVifSignal",
            Insn::LoadProcessStatus(..) => "LoadProcessStatus",
            Insn::Resize(..) => "Resize",
            Insn::Add(..) => "Add",
            Insn::Sub(..) => "Sub",
            Insn::Mul(..) => "Mul",
            Insn::Div(..) => "Div",
            Insn::Mod(..) => "Mod",
            Insn::BitAnd(..) => "BitAnd",
            Insn::BitOr(..) => "BitOr",
            Insn::BitXor(..) => "BitXor",
            Insn::BitXnor(..) => "BitXnor",
            Insn::LogAnd(..) => "LogAnd",
            Insn::LogOr(..) => "LogOr",
            Insn::Eq(..) => "Eq",
            Insn::Neq(..) => "Neq",
            Insn::CaseEq(..) => "CaseEq",
            Insn::CasezEq(..) => "CasezEq",
            Insn::CasexEq(..) => "CasexEq",
            Insn::Lt(..) => "Lt",
            Insn::Leq(..) => "Leq",
            Insn::Gt(..) => "Gt",
            Insn::Geq(..) => "Geq",
            Insn::Shl(..) => "Shl",
            Insn::Shr(..) => "Shr",
            Insn::AShr(..) => "AShr",
            Insn::BitNot(..) => "BitNot",
            Insn::LogNot(..) => "LogNot",
            Insn::Negate(..) => "Negate",
            Insn::ReduceAnd(..) => "ReduceAnd",
            Insn::ReduceOr(..) => "ReduceOr",
            Insn::ReduceXor(..) => "ReduceXor",
            Insn::BitSelect(..) => "BitSelect",
            Insn::BitSelectConst(..) => "BitSelectConst",
            Insn::RangeSelect(..) => "RangeSelect",
            Insn::RangeSelectW(..) => "RangeSelectW",
            Insn::RangeSelectConst(..) => "RangeSelectConst",
            Insn::Concat(..) => "Concat",
            Insn::Replicate(..) => "Replicate",
            Insn::BranchIfFalse(..) => "BranchIfFalse",
            Insn::Select(..) => "Select",
            Insn::Jump(..) => "Jump",
            Insn::NbaAssign(..) => "NbaAssign",
            Insn::NbaAssignConst(..) => "NbaAssignConst",
            Insn::BranchUnlessZero(..) => "BranchUnlessZero",
            Insn::BranchIfSignalFalse(..) => "BranchIfSignalFalse",
            Insn::NbaAssignRange(..) => "NbaAssignRange",
            Insn::NbaAssignRangeDyn(..) => "NbaAssignRangeDyn",
            Insn::NbaAssignBitDyn(..) => "NbaAssignBitDyn",
            Insn::BlockingAssign(..) => "BlockingAssign",
            Insn::BlockingAssignDelayed(..) => "BlockingAssignDelayed",
            Insn::BlockingAssignDelayedReg(..) => "BlockingAssignDelayedReg",
            Insn::BlockingAssignDelayedSliceReg(..) => "BlockingAssignDelayedSliceReg",
            Insn::BlockingAssignRange(..) => "BlockingAssignRange",
            Insn::BlockingAssignRangeDyn(..) => "BlockingAssignRangeDyn",
            Insn::BlockingAssignBitDyn(..) => "BlockingAssignBitDyn",
            Insn::LoadArrayElem(..) => "LoadArrayElem",
            Insn::NbaAssignArray(..) => "NbaAssignArray",
            Insn::BlockingAssignArray(..) => "BlockingAssignArray",
            Insn::NbaAssignArrayRange(..) => "NbaAssignArrayRange",
            Insn::BlockingAssignArrayRange(..) => "BlockingAssignArrayRange",
            Insn::Move(..) => "Move",
            Insn::StmtFallback(..) => "StmtFallback",
            Insn::InitLocalColl(..) => "InitLocalColl",
            Insn::EvalExprFallback(..) => "EvalExprFallback",
            Insn::LoadDynElem(..) => "LoadDynElem",
            Insn::QueuePop(..) => "QueuePop",
            Insn::ScopedTime(..) => "ScopedTime",
            Insn::ConcatMemberQueues(..) => "ConcatMemberQueues",
            Insn::TriggerMember(..) => "TriggerMember",
            Insn::TimeRead(..) => "TimeRead",
            Insn::RealMath(..) => "RealMath",
            Insn::NbaAssignDelayedReg(..) => "NbaAssignDelayedReg",
            Insn::FormatWrite(..) => "FormatWrite",
            Insn::StoreDynElem(..) => "StoreDynElem",
            Insn::FrameArray(..) => "FrameArray",
            Insn::ClearSigned(..) => "ClearSigned",
            Insn::Pow(..) => "Pow",
            Insn::SetSigned(..) => "SetSigned",
            Insn::DropXz(..) => "DropXz",
            Insn::RealToInt(..) => "RealToInt",
            Insn::Nop => "Nop",
            Insn::LoadSignalRange(..) => "LoadSignalRange",
            Insn::LoadSignalBit(..) => "LoadSignalBit",
            Insn::NbaAssignArrayRead(..) => "NbaAssignArrayRead",
            // Split by kind: the pair census is only useful if the three
            // fused ALU ops stay distinguishable.
            Insn::BinOpConstAdd2(..) => "AddC2",
            Insn::BinOpConst(b_bin_op_const) => { let (_, _, _, k) = (&b_bin_op_const.dest, &b_bin_op_const.src, &b_bin_op_const.val, &b_bin_op_const.kind); match k {
                super::bytecode::BinOpConstKind::Add => "BinOpConstAdd",
                super::bytecode::BinOpConstKind::Eq => "BinOpConstEq",
                super::bytecode::BinOpConstKind::CaseEq => "BinOpConstCaseEq",
                super::bytecode::BinOpConstKind::Xor => "BinOpConstXor",
                super::bytecode::BinOpConstKind::And => "BinOpConstAnd",
                super::bytecode::BinOpConstKind::Or => "BinOpConstOr",
                super::bytecode::BinOpConstKind::Mul => "BinOpConstMul",
                super::bytecode::BinOpConstKind::Sub => "BinOpConstSub",
            }},
        }
    }

    pub(super) fn edge_insn_signal_id(insn: &super::bytecode::Insn) -> Option<usize> {
        use super::bytecode::Insn;
        match insn {
            Insn::LoadSignal(_, id) => Some(*id as usize), Insn::LoadSignalSigned(_, id) => Some(*id as usize), Insn::LoadSignalRange(b_load_signal_range4) => { let (_, id, _, _) = (&b_load_signal_range4.dest, &b_load_signal_range4.signal_id, &b_load_signal_range4.left, &b_load_signal_range4.right); Some(*id as usize) }, Insn::LoadSignalBit(_, id, _) => Some(*id as usize), Insn::NbaAssign(id, _, _) => Some(*id as usize), Insn::NbaAssignConst(b_nba_assign_const6) => { let (id, _, _) = (&b_nba_assign_const6.signal_id, &b_nba_assign_const6.val, &b_nba_assign_const6.width); Some(*id as usize) }, Insn::BranchIfSignalFalse(id, _, _) => Some(*id as usize), Insn::NbaAssignRange(b_nba_assign_range6) => { let (id, _, _, _) = (&b_nba_assign_range6.signal_id, &b_nba_assign_range6.hi, &b_nba_assign_range6.lo, &b_nba_assign_range6.value_reg); Some(*id as usize) }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn3) => { let (id, _, _, _) = (&b_nba_assign_range_dyn3.signal_id, &b_nba_assign_range_dyn3.hi_reg, &b_nba_assign_range_dyn3.lo_reg, &b_nba_assign_range_dyn3.value_reg); Some(*id as usize) }, Insn::NbaAssignBitDyn(id, _, _) => Some(*id as usize), Insn::BlockingAssign(id, _, _) => Some(*id as usize), Insn::BlockingAssignRange(b_blocking_assign_range3) => { let (id, _, _, _) = (&b_blocking_assign_range3.signal_id, &b_blocking_assign_range3.hi, &b_blocking_assign_range3.lo, &b_blocking_assign_range3.value_reg); Some(*id as usize) }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn3) => { let (id, _, _, _) = (&b_blocking_assign_range_dyn3.signal_id, &b_blocking_assign_range_dyn3.hi_reg, &b_blocking_assign_range_dyn3.lo_reg, &b_blocking_assign_range_dyn3.value_reg); Some(*id as usize) }, Insn::BlockingAssignBitDyn(id, _, _) => Some(*id as usize), Insn::NbaAssignArrayRead(b_nba_assign_array_read5) => { let (id, _, _, _) = (&b_nba_assign_array_read5.dst_sig, &b_nba_assign_array_read5.array, &b_nba_assign_array_read5.idx_sig, &b_nba_assign_array_read5.width); Some(*id as usize) },
            _ => None,
        }
    }

    #[inline(always)]
    pub(super) fn compose_inline_range_bits(
        base_v: u64,
        base_x: u64,
        src_v: u64,
        src_x: u64,
        low: u32,
        high: u32,
    ) -> (u64, u64) {
        // A DEGENERATE range (`high < low`) reaches here when a declared width
        // was clamped below the range a select uses — e.g. a `[N*W-1:0]` wire
        // wider than SANE_MAX_PACKED_WIDTH is collapsed to 1 bit, then
        // `flat[i*W +: W]` still asks for high bits. `high - low` then
        // underflows: a debug build panics, and a release build wraps to a
        // huge width and silently corrupts neighbouring bits. Treat it as a
        // no-op write instead — callers elide when the value is unchanged.
        if high < low {
            return (base_v, base_x);
        }
        let width = high - low + 1;
        let src_mask = if width >= 64 {
            u64::MAX
        } else {
            (1u64 << width) - 1
        };
        let dst_mask = src_mask << low;
        let new_v = (base_v & !dst_mask) | ((src_v & src_mask) << low);
        let new_x = (base_x & !dst_mask) | ((src_x & src_mask) << low);
        (new_v, new_x)
    }

    pub(super) fn print_activity_report(&self) {
        eprintln!();
        eprintln!("╔══════════════════════════════════════════════════════════════╗");
        eprintln!("║                    ACTIVITY MONITOR                         ║");
        eprintln!("╚══════════════════════════════════════════════════════════════╝");

        // Helper: check if a signal name is a clock signal
        let is_clock = |name: &str| -> bool {
            let lower = name.to_ascii_lowercase();
            let leaf = lower.rsplit('.').next().unwrap_or(&lower);
            leaf == "clk" || leaf == "clock" || leaf.ends_with(".clk") || leaf.ends_with(".clock")
        };

        // Helper: extract block prefix from a signal name.
        // "uut._dff_0_.CLK" → "uut"  (strip gate-level instance)
        // "uut._n879_" → "uut"
        // "uut.sub.sig" → "uut.sub"
        // "clk" → "(top)"
        // Gate-level instances typically have names like _dff_N_, _mux2_N_, _inv_N_, etc.
        let is_gate_instance = |seg: &str| -> bool {
            (seg.starts_with('_') && seg.ends_with('_') && seg.len() > 2)
                || seg.starts_with("sky130_")
        };
        let block_prefix = |name: &str| -> String {
            let parts: Vec<&str> = name.split('.').collect();
            if parts.len() <= 1 {
                return "(top)".to_string();
            }
            // parts: ["uut", "_dff_0_", "CLK"] → block = "uut"
            // parts: ["uut", "_n879_"] → block = "uut"
            // parts: ["uut", "sub", "_mux2_1_", "X"] → block = "uut.sub"
            let mut end = parts.len() - 1; // skip leaf (signal name / port)
            // If the second-to-last segment looks like a gate instance, skip it too
            if end >= 1 && is_gate_instance(parts[end - 1]) {
                end -= 1;
            }
            if end == 0 {
                return parts[0].to_string();
            }
            parts[..end].join(".")
        };

        // Aggregate comb entry triggers by block
        if !self.activity_counts.is_empty() {
            // Always-active entries (>= 0.99 evaluations per clock cycle): what are they?
            {
                let cycles = (self.loop_iters.max(2) / 2) as f64;
                let mut kinds: HashMap<&'static str, (usize, u64)> = HashMap::default();
                let mut names: Vec<(u64, String)> = Vec::new();
                let mut tree_hits = 0usize;
                for (eidx, &c) in self.activity_counts.iter().enumerate() {
                    if (c as f64) / cycles < 0.99 {
                        continue;
                    }
                    let ent = &self.comb_entries[eidx];
                    let k = match &ent.item {
                        CombItem::FusedGate { .. } => "FusedGate",
                        CombItem::CompiledContAssign { .. } => "CompiledContAssign",
                        CombItem::CompiledAlwaysBlock { .. } => "CompiledAlwaysBlock",
                        CombItem::ContAssign { .. } => "ContAssign",
                        CombItem::AlwaysBlock { .. } => "AlwaysBlock",
                        CombItem::DirectCopy { .. }
                        | CombItem::FastDirectCopy { .. }
                        | CombItem::BulkArrayCopy { .. } => "DirectCopy",
                        CombItem::FastDirectFanout { .. }
                        | CombItem::FusedBufFanout { .. }
                        | CombItem::FusedAndFanout { .. } => "Fanout",
                        CombItem::VectorGate { .. } => "VectorGate",
                        CombItem::ScatterGate { .. } => "ScatterGate",
                        CombItem::GateRegion { .. } => "GateRegion",
                        CombItem::Udp { .. } | CombItem::UdpBatch { .. } => "Udp",
                        _ => "other",
                    };
                    let e = kinds.entry(k).or_insert((0, 0));
                    e.0 += 1;
                    e.1 += c;
                    if self.is_clock_tree_entry.get(eidx).copied().unwrap_or(false) {
                        tree_hits += 1;
                    }
                    if let Some(&w) = ent.cold.write_signal_ids.first() {
                        let reads: Vec<String> = ent
                            .cold
                            .read_signal_ids
                            .iter()
                            .take(3)
                            .map(|&r| {
                                self.name_for_id(r as usize)
                                    .rsplit('.')
                                    .next()
                                    .unwrap_or("")
                                    .to_string()
                            })
                            .collect();
                        names.push((c, format!("{} <- {:?}", self.name_for_id(w as usize), reads)));
                    }
                }
                names.sort_by(|a, b| b.0.cmp(&a.0));
                eprintln!(
                    "[ACTIVE] entries with activity >= 0.99: kinds {:?}; in clock tree: {}",
                    kinds, tree_hits
                );
                for (c, n) in names.iter().take(12) {
                    eprintln!("[ACTIVE]   {:>10} {}", c, &n[..n.len().min(160)]);
                }
            }
            let mut block_triggers: HashMap<String, u64> = HashMap::default();
            let mut block_entry_count: HashMap<String, usize> = HashMap::default();
            for (eidx, &count) in self.activity_counts.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let entry = &self.comb_entries[eidx];
                // Get destination signal name to determine block
                let dst_name = match &entry.item {
                    CombItem::Noop => "",
                    CombItem::Udp { idx } => {
                        let id = self.udp_runtime[*idx].out_ref.sig_id as usize;
                        self.name_for_id(id)
                    }
                    CombItem::UdpBatch { indices, .. } => {
                        let Some(&idx) = indices.first() else {
                            continue;
                        };
                        let id = self.udp_runtime[idx].out_ref.sig_id as usize;
                        self.name_for_id(id)
                    }
                    CombItem::TimingCheck { .. } => "",
                    CombItem::DirectCopy { dst_id, .. }
                    | CombItem::FastDirectCopy { dst_id, .. } => self.name_for_id(*dst_id),
                    CombItem::BulkArrayCopy { runs } => {
                        let Some(run) = runs.first() else {
                            continue;
                        };
                        self.name_for_id(run.dst_first)
                    }
                    CombItem::FastDirectFanout { dst_ids, .. } => {
                        let Some(&dst_id) = dst_ids.first() else {
                            continue;
                        };
                        self.name_for_id(dst_id)
                    }
                    CombItem::GateRegion { gates } => {
                        let id = match gates.first() {
                            Some(
                                FusedGate::Buf1 { dst, .. }
                                | FusedGate::Bin2 { dst, .. }
                                | FusedGate::Mux2 { dst, .. }
                                | FusedGate::UdpLut3 { dst, .. }
                                | FusedGate::UdpCombLut { dst, .. },
                            ) => dst.sig_id as usize,
                            None => 0,
                        };
                        self.name_for_id(id)
                    }
                    CombItem::FusedGate { op } => {
                        let id = match op {
                            FusedGate::Buf1 { dst, .. }
                            | FusedGate::Bin2 { dst, .. }
                            | FusedGate::Mux2 { dst, .. }
                            | FusedGate::UdpLut3 { dst, .. }
                            | FusedGate::UdpCombLut { dst, .. } => dst.sig_id as usize,
                        };
                        self.name_for_id(id)
                    }
                    CombItem::VectorGate { op } => {
                        let id = match op {
                            VectorGate::Buf { dst, .. }
                            | VectorGate::Bin { dst, .. }
                            | VectorGate::Mux { dst, .. } => dst.sig_id as usize,
                        };
                        self.name_for_id(id)
                    }
                    CombItem::ScatterGate { op } => {
                        let dsts = match op {
                            ScatterGate::Buf { dsts, .. } | ScatterGate::Bin { dsts, .. } => dsts,
                        };
                        let Some(dst) = dsts.first() else { continue };
                        self.name_for_id(*dst as usize)
                    }
                    CombItem::FusedBufFanout { dsts, .. } => {
                        let Some(dst) = dsts.first() else {
                            continue;
                        };
                        self.name_for_id(dst.sig_id as usize)
                    }
                    CombItem::FusedAndFanout { branches, .. } => {
                        let Some(branch) = branches.first() else {
                            continue;
                        };
                        self.name_for_id(branch.dst.sig_id as usize)
                    }
                    CombItem::ContAssign { .. }
                    | CombItem::CompiledContAssign { .. }
                    | CombItem::CtlGate { .. }
                    | CombItem::NetDelay { .. } => {
                        if let Some(&id) = entry.cold.write_signal_ids.first() {
                            self.name_for_id(id as usize)
                        } else {
                            continue;
                        }
                    }
                    CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. } => {
                        if let Some(&id) = entry.cold.write_signal_ids.first() {
                            self.name_for_id(id as usize)
                        } else {
                            continue;
                        }
                    }
                };
                // Skip clock signals
                if is_clock(dst_name) {
                    continue;
                }
                let block = block_prefix(dst_name);
                *block_triggers.entry(block.clone()).or_insert(0) += count;
                *block_entry_count.entry(block).or_insert(0) += 1;
            }

            let mut sorted: Vec<_> = block_triggers.into_iter().collect();
            sorted.sort_by(|a, b| b.1.cmp(&a.1));
            sorted.truncate(10);

            eprintln!();
            eprintln!("  Top 10 most active blocks (comb triggers, excl. clocks):");
            eprintln!("  {:>10}  {:>6}  block", "triggers", "entries");
            eprintln!("  {:>10}  {:>6}  -----", "----------", "------");
            for (block, count) in &sorted {
                let entries = block_entry_count.get(block.as_str()).copied().unwrap_or(0);
                eprintln!("  {:>10}  {:>6}  {}", count, entries, block);
            }
        }

        // Aggregate signal toggles by block, exclude clocks
        {
            let mut block_toggles: HashMap<String, u64> = HashMap::default();
            let mut block_sig_count: HashMap<String, usize> = HashMap::default();
            let mut block_top_signal: HashMap<String, (String, u64)> = HashMap::default();
            for (id, &count) in self.signal_toggle_counts.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let name = self.name_for_id(id);
                if is_clock(name) {
                    continue;
                }
                let block = block_prefix(name);
                *block_toggles.entry(block.clone()).or_insert(0) += count;
                *block_sig_count.entry(block.clone()).or_insert(0) += 1;
                let top = block_top_signal
                    .entry(block)
                    .or_insert((name.to_string(), 0));
                if count > top.1 {
                    *top = (name.to_string(), count);
                }
            }

            // Working-set summary: how many DISTINCT signals ever toggle
            // (the true hot set that must live in cache) and how spread out
            // their ids are (spatial-locality proxy). Compare vs L2 (1 MiB) /
            // L3 (16.5 MiB) to judge cache fit.
            {
                let mut hot = 0usize;
                let mut min_id = usize::MAX;
                let mut max_id = 0usize;
                for (id, &count) in self.signal_toggle_counts.iter().enumerate() {
                    if count == 0 {
                        continue;
                    }
                    hot += 1;
                    min_id = min_id.min(id);
                    max_id = max_id.max(id);
                }
                let vsz = std::mem::size_of::<Value>();
                let hot_bytes = hot * vsz;
                let span = if hot > 0 { max_id - min_id + 1 } else { 0 };
                let mib = |b: usize| b as f64 / (1024.0 * 1024.0);
                eprintln!();
                eprintln!(
                    "  [WORKING-SET] hot(toggling) signals = {} of {} ({:.1}%)",
                    hot,
                    self.signal_toggle_counts.len(),
                    100.0 * hot as f64 / self.signal_toggle_counts.len().max(1) as f64
                );
                eprintln!(
                    "  [WORKING-SET] hot Value bytes = {:.2} MiB  (=> {:.1}x L2 / {:.2}x L3)",
                    mib(hot_bytes),
                    hot_bytes as f64 / (1024.0 * 1024.0),
                    hot_bytes as f64 / (16.5 * 1024.0 * 1024.0)
                );
                eprintln!(
                    "  [WORKING-SET] id span = {} (ids {}..{}); density = {:.1}% of the span is hot",
                    span,
                    min_id,
                    max_id,
                    100.0 * hot as f64 / span.max(1) as f64
                );
            }

            let mut sorted: Vec<_> = block_toggles.into_iter().collect();
            sorted.sort_by(|a, b| b.1.cmp(&a.1));
            sorted.truncate(10);

            eprintln!();
            eprintln!("  Top 10 most toggling blocks (signal changes, excl. clocks):");
            eprintln!(
                "  {:>10}  {:>5}  {:40}  hottest signal",
                "toggles", "sigs", "block"
            );
            eprintln!(
                "  {:>10}  {:>5}  {:40}  --------------",
                "----------", "-----", "-----"
            );
            for (block, count) in &sorted {
                let sigs = block_sig_count.get(block.as_str()).copied().unwrap_or(0);
                let (hot_name, hot_count) = block_top_signal
                    .get(block.as_str())
                    .map(|(n, c)| (n.as_str(), *c))
                    .unwrap_or(("?", 0));
                let hot_short = hot_name
                    .strip_prefix(block.as_str())
                    .and_then(|s| s.strip_prefix('.'))
                    .unwrap_or(hot_name);
                eprintln!(
                    "  {:>10}  {:>5}  {:40}  {} ({})",
                    count, sigs, block, hot_short, hot_count
                );
            }
        }
        eprintln!();
    }
}
