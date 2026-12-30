//! Simulator comb compilation.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// Signal IDs now travel as `u32` (8 B -> 4 B per element) through the comb
/// cold half; the rest of the network (`CombDepEdge::sig_id`, the process
/// scheduler, bytecode signal operands) already caps IDs at `u32`. A single
/// run never allocates anywhere near 4.29e9 distinct signals — the `signal_table`
/// (`Vec<Value>`) would exhaust memory orders of magnitude sooner — so this
/// cast is lossless. The `debug_assert!` catches a hypothetical future overflow
/// in debug builds rather than silently truncating.
pub(super) fn signal_id_u32(id: usize) -> u32 {
    debug_assert!(id <= u32::MAX as usize, "signal id {id} exceeds u32");
    id as u32
}

impl Simulator {
    /// One algorithm, statically specialized at the diagnostic boundary before
    /// writer-map construction. No COUNT=false hook or key callback touches TLS.
    fn order_comb_entries<const COUNT: bool>(
        &mut self,
        mut entries: Vec<CombEntry>,
        num_signals: usize,
    ) -> Vec<CombEntry> {
        let n = entries.len();
        // writers_by_sig was previously `Vec<Vec<usize>>` sized to
        // num_signals — a HashMap is cheaper here because at most
        // a few percent of signal_ids are ever written by a comb
        // entry (most are pure inputs / clock / RAM cells).
        // 36 M × 24 B Vec<usize> headers = 864 MB transient on c910;
        // HashMap drops to a few hundred MB at most.
        use super::comb_dependencies::metrics::{Key, Profile, Usage, WriterMap, add};
        let _construction_profile = Profile::<COUNT>::start(n);
        let mut writers_by_sig: WriterMap<COUNT> = HashMap::default();
        for (idx, entry) in entries.iter().enumerate() {
            for &sig_id in &entry.cold.write_signal_ids {
                let sig_id = sig_id as usize;
                if sig_id < num_signals {
                    writers_by_sig.entry(Key(sig_id)).or_default().push(idx);
                }
            }
        }
        // §20.14 (#1839): retain per-net combinational writer counts for
        // `$countdrivers` before `writers_by_sig` is dropped.
        self.comb_writer_counts = writers_by_sig
            .iter()
            .map(|(sid, ws)| (sid.0, ws.len() as u32))
            .collect();
        Profile::<COUNT>::writers_built();
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::census(Usage::map(&self.comb_writer_counts));
            let inputs = entries.iter().fold(Usage::default(), |u, e| {
                u.plus(Usage::vector(&e.cold.read_signal_ids))
                    .plus(Usage::vector(&e.cold.write_signal_ids))
                    .plus(Usage::vector(&e.cold.read_sig_ranges))
            });
            Profile::<COUNT>::inputs(inputs);
            Profile::<COUNT>::storage(0, Usage::default());
        }
        // Build forward graph: for each entry B, predecessors = writers of its read signals.
        // Store successors as a compact CSR adjacency list. The previous
        // `Vec<Vec<usize>>` paid a Vec header for every comb entry and
        // produced many small allocations on large flattened designs.
        // Historical compatibility limit only. Legal disjoint bit drivers
        // can share one SID. The precise path never applies this cap;
        // legacy omission/conservative cycles have no finite-budget guarantee.
        // The cap exists because a parameter-underflow generate loop aliases
        // every `bus[i]` to one signal id, and a named design's
        // `10000 x 20000 = 200 M` whole-SID edges (1.6 GB) OOMed the compile.
        // Bound direct dependency edges for nets whose many writers
        // also read the net. Independent readers can still retain all
        // their predecessors through a join node below.
        use super::comb_dependencies::{
            BuildOutcome, MAX_WRITERS_PER_NET, Reason, TOPO_JOIN_MIN_EDGES, build_static_graph,
        };
        // The legacy join switch and the writer probe are needed both by the
        // legacy construction below and by the cycle cutter's outside-read
        // census, so both live at function scope.
        // The legacy join threshold is shared with the precise path's
        // dense-admission boundary, so the two can never drift.
        let topo_join_on = !matches!(std::env::var("XEZIM_TOPO_JOIN").as_deref(), Ok("0"));
        // `writers` is ascending (pushed in entry order).
        fn is_writer(writers: &[usize], b: usize) -> bool {
            let (mut lo, mut hi) = (0usize, writers.len());
            while lo < hi {
                let mid = (lo + hi) / 2;
                if writers[mid] < b {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            lo < writers.len() && writers[lo] == b
        }
        let outcome = if !self.sdf_delays.is_empty() {
            BuildOutcome::PreserveLegacy(Reason::Scheduled)
        } else {
            build_static_graph(
                &entries,
                &self.signal_widths,
                &writers_by_sig,
                topo_join_on,
                |expr, scope| self.static_bit_ref(expr, scope),
            )
        };
        let precise_graph = matches!(&outcome, BuildOutcome::Built(_));
        let single_writer_graph =
            matches!(&outcome, BuildOutcome::PreserveLegacy(Reason::SingleWriter));
        let (mut indeg, succ_offsets, succ_entries) = match outcome {
            BuildOutcome::Built(graph) => (graph.indegrees, graph.offsets, graph.successors),
            BuildOutcome::PreserveLegacy(reason) => {
                if COUNT {
                    eprintln!(
                        "[COMPILE-PHASE]   static dependencies: preserve legacy ({reason:?})"
                    );
                }
                // A net with W writers and R readers contributes W × R
                // writer -> reader edges. A vector written bit by bit and read
                // whole by many entries makes that product explode (a DRAM mat's
                // 128 per-row `rs[r]` drivers × 4,480 readers: 27 M edges at 64k
                // cells, most of the compile's peak memory). Such a net gets ONE
                // join node instead: writers -> join -> readers, W + R edges that
                // carry exactly the same ordering constraints transitively. Join
                // nodes are ordered like entries but never emitted. A reader that
                // is itself one of the net's writers keeps its direct edges (a
                // join edge back to it would close a false cycle). Nets below the
                // product threshold keep the plain edges, so ordinary graphs, and
                // their tie-breaks in cyclic regions, are unchanged.
                // Keyed by a type of its own: sharing the monomorphized maps the
                // run-time paths use (`HashMap<usize, u32>` is the NBA index)
                // moved their inlining and cost the simulation ~1% on c906.
                #[derive(Clone, Copy, PartialEq, Eq, Hash)]
                struct NetKey(usize);
                // A multi-writer net's (writers, readers), then its join node:
                // u32::MAX until the first reader creates it.
                let mut join_of: HashMap<Key<NetKey, false, COUNT>, u32> = HashMap::default();
                if topo_join_on {
                    let mut counts: HashMap<Key<NetKey, false, COUNT>, (usize, usize)> =
                        HashMap::default();
                    for entry in entries.iter() {
                        for &sid in &entry.cold.write_signal_ids {
                            let sid = sid as usize;
                            if sid < num_signals {
                                counts.entry(Key(NetKey(sid))).or_insert((0, 0)).0 += 1;
                            }
                        }
                    }
                    for entry in entries.iter() {
                        for &sid in &entry.cold.read_signal_ids {
                            if let Some(c) = counts.get_mut(&Key(NetKey(sid as usize))) {
                                c.1 += 1;
                            }
                        }
                    }
                    if Profile::<COUNT>::enabled() {
                        Profile::<COUNT>::storage(
                            2,
                            Usage::map(&counts).plus(Usage::map(&join_of)),
                        );
                    }
                    for (key, (w, r)) in counts {
                        if w >= 2
                            && r != 0
                            && (w > MAX_WRITERS_PER_NET
                                || w.saturating_mul(r) >= TOPO_JOIN_MIN_EDGES)
                        {
                            join_of.insert(key, u32::MAX);
                        }
                    }
                }
                if Profile::<COUNT>::enabled() {
                    Profile::<COUNT>::storage(2, Usage::map(&join_of));
                }
                let has_sig_ranges = entries.iter().any(|e| !e.cold.read_sig_ranges.is_empty());
                let sorted_writers: Vec<(usize, u32)> = if has_sig_ranges {
                    let mut sw: Vec<(usize, u32)> = writers_by_sig
                        .iter()
                        .flat_map(|(sid, ws)| {
                            ws.iter().map(move |&w| {
                                Profile::<COUNT>::count(|c| {
                                    add(&mut c.populated_sid_range_work, 1)
                                });
                                (sid.0, w as u32)
                            })
                        })
                        .collect();
                    sw.sort_unstable_by(|a, b| {
                        Profile::<COUNT>::count(|c| add(&mut c.populated_sid_range_work, 1));
                        a.cmp(b)
                    });
                    sw
                } else {
                    Vec::new()
                };
                let mut indeg = vec![0usize; n];
                // Use a temporary visited matrix row-by-row to avoid double-counting edges.
                let mut seen_pred: Vec<u32> = vec![u32::MAX; n];
                let mut edges: Vec<(u32, u32)> = Vec::new();
                if Profile::<COUNT>::enabled() {
                    Profile::<COUNT>::storage(
                        2,
                        Usage::map(&join_of).plus(Usage::vector(&sorted_writers)),
                    );
                    Profile::<COUNT>::storage(3, Usage::vector(&seen_pred));
                    Profile::<COUNT>::storage(5, Usage::vector(&indeg));
                }
                let mut capped_warned = false;
                for b in 0..n {
                    for &sid in &entries[b].cold.read_signal_ids {
                        let sid = sid as usize;
                        if sid >= num_signals {
                            continue;
                        }
                        if let Some(writers) = writers_by_sig.get(&Key(sid)) {
                            if single_writer_graph {
                                Profile::<COUNT>::count(|c| {
                                    add(&mut c.single_writer_sid_references, 1)
                                });
                            }
                            if let Some(slot) = join_of.get_mut(&Key(NetKey(sid))) {
                                if !is_writer(writers, b) {
                                    if *slot == u32::MAX {
                                        let j = indeg.len();
                                        *slot = j as u32;
                                        indeg.push(0);
                                        seen_pred.push(u32::MAX);
                                        let mut prev = usize::MAX;
                                        for &a in writers {
                                            if a != prev {
                                                edges.push((a as u32, j as u32));
                                                indeg[j] += 1;
                                                prev = a;
                                            }
                                        }
                                    }
                                    let j = *slot as usize;
                                    if seen_pred[j] != b as u32 {
                                        seen_pred[j] = b as u32;
                                        edges.push((j as u32, b as u32));
                                        indeg[b] += 1;
                                    }
                                    continue;
                                }
                            }
                            if writers.len() > MAX_WRITERS_PER_NET {
                                if !capped_warned {
                                    capped_warned = true;
                                    std::eprintln!(
                                        "[xezim][warning] net sid={} has {} combinational \
                                        writers (> {}); skipping direct dependency edges",
                                        sid,
                                        writers.len(),
                                        MAX_WRITERS_PER_NET
                                    );
                                }
                                continue;
                            }
                            for &a in writers {
                                Profile::<COUNT>::count(|c| {
                                    add(&mut c.direct_matches, 1);
                                    add(&mut c.raw_matches, 1);
                                    add(&mut c.self_exclusion_tests, 1);
                                });
                                if a == b {
                                    Profile::<COUNT>::count(|c| {
                                        add(&mut c.self_exclusions, 1);
                                        if single_writer_graph {
                                            add(&mut c.single_writer_self_exclusions, 1);
                                        }
                                    });
                                    continue;
                                }
                                Profile::<COUNT>::count(|c| add(&mut c.dedup_work, 1));
                                if seen_pred[a] == b as u32 {
                                    continue;
                                }
                                Profile::<COUNT>::count(|c| {
                                    add(&mut c.distinct_predecessors, 1);
                                    if single_writer_graph {
                                        add(&mut c.single_writer_conservative_relations, 1);
                                    }
                                });
                                seen_pred[a] = b as u32;
                                edges.push((a as u32, b as u32));
                                indeg[b] += 1;
                            }
                        }
                    }
                    for &(lo, hi) in &entries[b].cold.read_sig_ranges {
                        Profile::<COUNT>::count(|c| add(&mut c.distinct_query_requests, 1));
                        let start = sorted_writers.partition_point(|&(sid, _)| {
                            Profile::<COUNT>::count(|c| add(&mut c.populated_sid_range_work, 1));
                            sid < lo
                        });
                        for &(sid, a_u32) in &sorted_writers[start..] {
                            Profile::<COUNT>::count(|c| add(&mut c.populated_sid_range_work, 1));
                            if sid >= hi {
                                break;
                            }
                            let a = a_u32 as usize;
                            Profile::<COUNT>::count(|c| {
                                add(&mut c.sid_range_matches, 1);
                                add(&mut c.raw_matches, 1);
                                add(&mut c.self_exclusion_tests, 1);
                                if a != b {
                                    add(&mut c.dedup_work, 1);
                                }
                            });
                            if a == b {
                                Profile::<COUNT>::count(|c| add(&mut c.self_exclusions, 1));
                            }
                            if a != b && seen_pred[a] != b as u32 {
                                Profile::<COUNT>::count(|c| add(&mut c.distinct_predecessors, 1));
                                seen_pred[a] = b as u32;
                                edges.push((a_u32, b as u32));
                                indeg[b] += 1;
                            }
                        }
                    }
                }
                if Profile::<COUNT>::enabled() {
                    Profile::<COUNT>::storage(
                        2,
                        Usage::map(&join_of).plus(Usage::vector(&sorted_writers)),
                    );
                    Profile::<COUNT>::storage(3, Usage::vector(&seen_pred));
                    Profile::<COUNT>::storage(4, Usage::vector(&edges));
                    Profile::<COUNT>::storage(5, Usage::vector(&indeg));
                }
                drop(join_of);
                drop(seen_pred);
                Profile::<COUNT>::storage(2, Usage::vector(&sorted_writers));
                Profile::<COUNT>::storage(3, Usage::default());
                let n_nodes = indeg.len();
                if COUNT {
                    eprintln!(
                        "[COMPILE-PHASE]   topo-order graph: {} entries, {} join nodes, {} edges ({:.1} MB)",
                        n,
                        n_nodes - n,
                        edges.len(),
                        edges.capacity() as f64 * 8.0 / 1048576.0
                    );
                }
                crate::rss_trace("bce: topo edges built");
                let mut succ_offsets = vec![0u32; n_nodes + 1];
                for &(a, _) in &edges {
                    succ_offsets[a as usize + 1] += 1;
                }
                for i in 1..succ_offsets.len() {
                    succ_offsets[i] += succ_offsets[i - 1];
                }
                let mut succ_entries = vec![0u32; edges.len()];
                let mut succ_cursor = succ_offsets[..n_nodes].to_vec();
                if Profile::<COUNT>::enabled() {
                    Profile::<COUNT>::storage(
                        5,
                        Usage::vector(&indeg)
                            .plus(Usage::vector(&succ_offsets))
                            .plus(Usage::vector(&succ_entries))
                            .plus(Usage::vector(&succ_cursor)),
                    );
                    Profile::<COUNT>::count(|c| {
                        c.graph_nodes = n_nodes as u64;
                        c.graph_edges = edges.len() as u64;
                        c.join_nodes = (n_nodes - n) as u64;
                        // Stored edges equal logical relations only for a
                        // direct CSR: a join carries W + R edges for a W x R
                        // relation, and a net above MAX_WRITERS_PER_NET drops
                        // its direct edges. Report the logical count where it
                        // is exact and leave it zero where the legacy route
                        // cannot state it, rather than emitting a stored-edge
                        // count under a logical-relation name.
                        if single_writer_graph || ((n_nodes - n) == 0 && !capped_warned) {
                            c.logical_nonself_relations = edges.len() as u64;
                        }
                    });
                }
                for (a, b) in edges {
                    let pos = succ_cursor[a as usize] as usize;
                    succ_entries[pos] = b;
                    succ_cursor[a as usize] += 1;
                }
                (indeg, succ_offsets, succ_entries)
            }
        };
        let n_nodes = indeg.len();
        // Kahn's topological sort with a degree-bucketed selector. Always
        // emits a ready (indegree 0) node while one is left; when none is,
        // the remaining graph is cyclic and `CombCycleCutter` picks the
        // node that breaks it.
        //
        // The previous version scanned all n entries for the min on every
        // stall (O(n) per cycle break → O(n²) on designs with many small
        // combinational loops). Buckets give the same min-indegree choice
        // in O(V+E): `buckets[d]` holds candidates believed to have indegree
        // `d`; entries are lazily invalidated (a node placed, or whose
        // indegree has since dropped, is skipped on pop). `min_d` tracks the
        // lowest bucket that may hold a live node and only moves down when a
        // decrement creates a lower-degree node.
        let mut new_order: Vec<usize> = Vec::with_capacity(n);
        let mut placed = vec![false; n_nodes];
        let max_d = indeg.iter().copied().max().unwrap_or(0);
        let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); max_d + 1];
        for i in 0..n_nodes {
            buckets[indeg[i]].push(i as u32);
        }
        let mut min_d = 0usize;
        let mut n_placed = 0usize;
        // §4.7 leaves the order of a cycle open. A stall used to place
        // the lowest-indegree, highest-index node, often an instance
        // that reads the cycle's driver (children are elaborated before
        // their parent), or an entry downstream of the cycle, which then
        // ran once on the driver's previous value. The cutter, built at
        // the first stall, picks the driver of a cycle every outside
        // writer of which is placed (`CombCycleCutter`).
        let mut cutter: Option<CombCycleCutter> = None;
        while n_placed < n_nodes {
            // Advance to the lowest bucket holding a live (unplaced,
            // current-indegree-matches) node, discarding stale entries.
            let mut a = usize::MAX;
            while min_d <= max_d {
                while let Some(&top) = buckets[min_d].last() {
                    let t = top as usize;
                    if placed[t] || indeg[t] != min_d {
                        buckets[min_d].pop();
                    } else {
                        a = t;
                        break;
                    }
                }
                if a != usize::MAX {
                    break;
                }
                min_d += 1;
            }
            if a == usize::MAX {
                break;
            }
            let bucket_top = a;
            if min_d > 0 {
                // A stall: no ready node is left.
                let cut = cutter.get_or_insert_with(|| {
                    // Reads no combinational entry writes: the inputs
                    // through which a change enters a cycle.
                    let outside_reads: Vec<u32> = entries
                        .iter()
                        .enumerate()
                        .map(|(reader, e)| {
                            let read = &e.cold.read_signal_ids;
                            read.iter()
                                .filter(|&&sid| {
                                    let sid = sid as usize;
                                    sid < num_signals
                                        && writers_by_sig.get(&Key(sid)).is_none_or(|w| {
                                            !precise_graph
                                                && w.len() > MAX_WRITERS_PER_NET
                                                && (!topo_join_on || is_writer(w, reader))
                                        })
                                })
                                .count() as u32
                        })
                        .collect();
                    CombCycleCutter::new(n, &succ_offsets, &succ_entries, &placed, &outside_reads)
                });
                if let Some(t) = cut.pick(&placed) {
                    a = t;
                }
            }
            if a == bucket_top {
                buckets[min_d].pop();
            }
            placed[a] = true;
            n_placed += 1;
            if a < n {
                new_order.push(a);
            }
            let lo = succ_offsets[a] as usize;
            let hi = succ_offsets[a + 1] as usize;
            if let Some(cut) = cutter.as_mut() {
                cut.placed(a, &succ_entries[lo..hi]);
            }
            for &b_u32 in &succ_entries[lo..hi] {
                let b = b_u32 as usize;
                if placed[b] {
                    continue;
                }
                if indeg[b] > 0 {
                    indeg[b] -= 1;
                    let nb = indeg[b];
                    buckets[nb].push(b as u32);
                    if nb < min_d {
                        min_d = nb;
                    }
                }
            }
        }
        if COUNT {
            let h = new_order.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &i| {
                (h ^ i as u64).wrapping_mul(0x0100_0000_01b3)
            });
            eprintln!("[COMPILE-PHASE]   topo-order hash: {h:016x}");
        }
        // Apply permutation only if we got a real full permutation.
        let valid_permutation = if new_order.len() == n {
            let mut seen = vec![false; n];
            let mut ok = true;
            for &i in &new_order {
                if i >= n || seen[i] {
                    ok = false;
                    break;
                }
                seen[i] = true;
            }
            ok
        } else {
            false
        };
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::count(|c| {
                c.permutation_valid = u64::from(valid_permutation);
                c.emitted_entries = new_order.len() as u64;
            });
            Profile::<COUNT>::finish(if precise_graph {
                "precise"
            } else if single_writer_graph {
                "single-writer"
            } else {
                "legacy-incomplete"
            });
        }
        if valid_permutation {
            let mut permuted: Vec<CombEntry> = Vec::with_capacity(n);
            // Take entries out via swap_remove would mangle indices; rebuild by index.
            // Use an Option<CombEntry> trick.
            let mut slots: Vec<Option<CombEntry>> = entries.into_iter().map(Some).collect();
            for &i in &new_order {
                permuted.push(slots[i].take().unwrap());
            }
            entries = permuted;
        } else if !new_order.is_empty() && n > 0 {
            eprintln!(
                "[xezim][comb] skipping invalid reorder permutation: len={} entries={}",
                new_order.len(),
                n
            );
        }
        entries
    }

    /// §20.3: the scope whose module authored a continuous assignment's
    /// right-hand side and delays: its origin, else the owner of its first
    /// target. For synthesized input connections the expression belongs to
    /// the port's parent; a synthesized resolver runs in its net's own scope.
    fn cont_assign_time_scope(
        &self,
        origin: Option<Arc<str>>,
        first_wid: Option<usize>,
        rhs_parent_scoped: bool,
    ) -> Option<Arc<str>> {
        origin.or_else(|| {
            let name = self.name_opt(first_wid?)?;
            let (owner, _) = name.rsplit_once('.')?;
            let input_port = rhs_parent_scoped
                && matches!(
                    self.vpi_port_directions.get(name),
                    Some(PortDirection::Input | PortDirection::Inout)
                );
            let scope = if input_port {
                self.instance_by_path(owner)
                    .map_or(owner, |inst| inst.parent.as_str())
            } else {
                owner
            };
            Some(Arc::from(scope))
        })
    }

    /// §5.7.1, §11.5.1: the value of a literal select index, or of a sum
    /// or difference of them (a generate loop's `i + 1`), as
    /// `drive_select_bits` evaluates it: self-determined, so `2'sb11` is -1
    /// and `2'd6` is 2. None for anything else, and for a value with x or z
    /// bits or that does not fit an `i64`, which stay on the interpreter.
    /// Operands of different widths or signs stay there too: every operand
    /// of the sum takes the widest one's width before it is added (§11.6.1),
    /// so `(2'd3 + 2'd1) + 3'd0` is 4, not the inner sum's 0.
    fn const_select_index(&self, e: &Expression) -> Option<i64> {
        let v = self.const_select_value(e)?;
        if v.has_xz() || v.width > 64 {
            return None;
        }
        let i = v.to_i64()?;
        (v.is_signed || i >= 0).then_some(i)
    }

    fn const_select_value(&self, e: &Expression) -> Option<Value> {
        match &e.kind {
            ExprKind::Paren(inner) => self.const_select_value(inner),
            ExprKind::Number(n) if matches!(**n, NumberLiteral::Integer { .. }) => {
                Some(self.eval_number(n))
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.const_select_value(left)?;
                let r = self.const_select_value(right)?;
                if l.width != r.width || l.is_signed != r.is_signed {
                    return None;
                }
                match op {
                    BinaryOp::Add => Some(l.add(&r)),
                    BinaryOp::Sub => Some(l.sub(&r)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// §7.4.1, §11.5.1: the physical bits `(lo, width)` of signal `id` that
    /// the constant bit- or part-select `lhs` drives, when `id` is a plain
    /// vector: the bits the interpreter's `drive_select_bits` finds for it.
    /// None for any other select (an element of a packed array, a select of
    /// a select, a non-literal index).
    fn const_vector_select(&self, lhs: &Expression, id: usize) -> Option<(u16, u16)> {
        let lit = |e: &Expression| self.const_select_index(e);
        let (base, a, b) = match &lhs.kind {
            ExprKind::Index { expr, index } => {
                let i = lit(index)?;
                (expr, i, i)
            }
            ExprKind::RangeSelect(sel) => {
                let (expr, l, r) = (&sel.expr, lit(&sel.left)?, lit(&sel.right)?);
                match sel.kind {
                    crate::ast::expr::RangeKind::Constant => (expr, l, r),
                    crate::ast::expr::RangeKind::IndexedUp if r > 0 => (expr, l, l + r - 1),
                    crate::ast::expr::RangeKind::IndexedDown if r > 0 => (expr, l, l - r + 1),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let width = self.signal_widths[id];
        let dim = super::event_bits::vector_decl_dim(&self.module, self.name_for_id(id), width)?;
        let pa = super::event_bits::label_to_phys(dim, a);
        let pb = super::event_bits::label_to_phys(dim, b);
        let (lo, hi) = (pa.min(pb), pa.max(pb));
        if lo < 0 || hi >= i64::from(width) {
            return None;
        }
        Some((u16::try_from(lo).ok()?, u16::try_from(hi - lo + 1).ok()?))
    }

    /// §3.14.3: a delay evaluated in `scope` rounds to its module's
    /// precision, `10^n` ticks; this is that `n`, as `eval_delay_ticks`
    /// finds it for an interpreted continuous assignment, whose entry runs
    /// its delays with the time scope installed (`None` is the top).
    fn delay_precision_diff_in(&mut self, scope: Option<&str>) -> i32 {
        let saved = self
            .timescale_scope_override
            .replace(scope.unwrap_or_default().to_owned());
        let (_, prec_exp) = self.current_timescale_exp();
        self.timescale_scope_override = saved;
        prec_exp - self.tick_exp()
    }

    pub(super) fn exprs_structurally_eq(a: &Expression, b: &Expression) -> bool {
        if std::mem::discriminant(&a.kind) != std::mem::discriminant(&b.kind) {
            return false;
        }
        match (&a.kind, &b.kind) {
            (ExprKind::Number(na), ExprKind::Number(nb)) => match (&**na, &**nb) {
                (
                    NumberLiteral::Integer {
                        size: sa,
                        signed: sga,
                        base: ba,
                        value: va,
                        ..
                    },
                    NumberLiteral::Integer {
                        size: sb,
                        signed: sgb,
                        base: bb,
                        value: vb,
                        ..
                    },
                ) => sa == sb && sga == sgb && ba == bb && va == vb,
                (NumberLiteral::Real(ra), NumberLiteral::Real(rb))
                | (NumberLiteral::Time(ra), NumberLiteral::Time(rb)) => {
                    ra.to_bits() == rb.to_bits()
                }
                (NumberLiteral::UnbasedUnsized(ca), NumberLiteral::UnbasedUnsized(cb)) => ca == cb,
                _ => false,
            },
            (ExprKind::StringLiteral(sa), ExprKind::StringLiteral(sb)) => sa == sb,
            (ExprKind::Ident(ha), ExprKind::Ident(hb)) => {
                ha.root.is_some() == hb.root.is_some()
                    && ha.path.len() == hb.path.len()
                    && ha.path.iter().zip(&hb.path).all(|(pa, pb)| {
                        pa.name.name == pb.name.name
                            && pa.selects.len() == pb.selects.len()
                            && pa
                                .selects
                                .iter()
                                .zip(&pb.selects)
                                .all(|(x, y)| Self::exprs_structurally_eq(x, y))
                    })
            }
            (
                ExprKind::Unary {
                    op: oa,
                    operand: xa,
                },
                ExprKind::Unary {
                    op: ob,
                    operand: xb,
                },
            ) => oa == ob && Self::exprs_structurally_eq(xa, xb),
            (
                ExprKind::Binary {
                    op: oa,
                    left: la,
                    right: ra,
                },
                ExprKind::Binary {
                    op: ob,
                    left: lb,
                    right: rb,
                },
            ) => oa == ob && Self::exprs_structurally_eq(la, lb) && Self::exprs_structurally_eq(ra, rb),
            (
                ExprKind::Conditional {
                    condition: ca,
                    then_expr: ta,
                    else_expr: ea,
                },
                ExprKind::Conditional {
                    condition: cb,
                    then_expr: tb,
                    else_expr: eb,
                },
            ) => {
                Self::exprs_structurally_eq(ca, cb)
                    && Self::exprs_structurally_eq(ta, tb)
                    && Self::exprs_structurally_eq(ea, eb)
            }
            (ExprKind::Paren(xa), ExprKind::Paren(xb)) => Self::exprs_structurally_eq(xa, xb),
            (
                ExprKind::MemberAccess(__a),
                ExprKind::MemberAccess(bx_member_access),
            ) => __a.member.name == bx_member_access.member.name
                && Self::exprs_structurally_eq(&__a.expr, &bx_member_access.expr),
            (
                ExprKind::Index {
                    expr: ea,
                    index: ia,
                },
                ExprKind::Index {
                    expr: eb,
                    index: ib,
                },
            ) => Self::exprs_structurally_eq(ea, eb) && Self::exprs_structurally_eq(ia, ib),
            (
                ExprKind::RangeSelect(__a),
                ExprKind::RangeSelect(bx_range_select),
            ) => {
                __a.kind == bx_range_select.kind
                    && Self::exprs_structurally_eq(&__a.expr, &bx_range_select.expr)
                    && Self::exprs_structurally_eq(&__a.left, &bx_range_select.left)
                    && Self::exprs_structurally_eq(&__a.right, &bx_range_select.right)
            }
            (ExprKind::Concatenation(va), ExprKind::Concatenation(vb)) => {
                va.len() == vb.len()
                    && va
                        .iter()
                        .zip(vb)
                        .all(|(x, y)| Self::exprs_structurally_eq(x, y))
            }
            (
                ExprKind::Replication(__a),
                ExprKind::Replication(bx_replication),
            ) => {
                Self::exprs_structurally_eq(&__a.count, &bx_replication.count)
                    && __a.exprs.len() == bx_replication.exprs.len()
                    && __a
                        .exprs
                        .iter()
                        .zip(&bx_replication.exprs)
                        .all(|(x, y)| Self::exprs_structurally_eq(x, y))
            }
            (
                ExprKind::Call(__a),
                ExprKind::Call(bx_call),
            ) => {
                Self::exprs_structurally_eq(&__a.func, &bx_call.func)
                    && __a.args.len() == bx_call.args.len()
                    && __a
                        .args
                        .iter()
                        .zip(&bx_call.args)
                        .all(|(x, y)| Self::exprs_structurally_eq(x, y))
            }
            (
                ExprKind::SystemCall(__a),
                ExprKind::SystemCall(bx_system_call),
            ) => {
                __a.name == bx_system_call.name
                    && __a.args.len() == bx_system_call.args.len()
                    && __a
                        .args
                        .iter()
                        .zip(&bx_system_call.args)
                        .all(|(x, y)| Self::exprs_structurally_eq(x, y))
            }
            (ExprKind::AssignmentPattern(ia), ExprKind::AssignmentPattern(ib)) => {
                use crate::ast::expr::AssignmentPatternItem as API;
                ia.len() == ib.len()
                    && ia.iter().zip(ib).all(|(x, y)| match (x, y) {
                        (API::Ordered(ea), API::Ordered(eb))
                        | (API::Default(ea), API::Default(eb)) => Self::exprs_structurally_eq(ea, eb),
                        (API::Named(ida, ea), API::Named(idb, eb)) => {
                            ida.ident.name == idb.ident.name && Self::exprs_structurally_eq(ea, eb)
                        }
                        (API::Keyed(ka, ea), API::Keyed(kb, eb)) => {
                            Self::exprs_structurally_eq(ka, kb)
                                && Self::exprs_structurally_eq(ea, eb)
                        }
                        _ => false,
                    })
            }
            (
                ExprKind::NamedArg(__a),
                ExprKind::NamedArg(bx_named_arg),
            ) => {
                __a.name.name == bx_named_arg.name.name
                    && match (&__a.expr, &bx_named_arg.expr) {
                        (Some(xa), Some(xb)) => Self::exprs_structurally_eq(xa, xb),
                        (None, None) => true,
                        _ => false,
                    }
            }
            (ExprKind::Empty, ExprKind::Empty)
            | (ExprKind::Dollar, ExprKind::Dollar)
            | (ExprKind::Null, ExprKind::Null)
            | (ExprKind::This, ExprKind::This) => true,
            _ => false,
        }
    }

    fn coalesce_struct_call_leaf<'c>(
        &self,
        ca: &'c crate::compiler::elaborate::FullContinuousAssignment,
    ) -> Option<(usize, String, &'c Expression, String)> {
        if ca.delay != 0
            || ca.delay_fall().is_some()
            || ca.delay_off().is_some()
            || ca.delay_exprs().is_some()
            || ca.gate_delay_fall().is_some()
        {
            return None;
        }
        let ExprKind::Ident(lhs_hier) = &ca.lhs.kind else {
            return None;
        };
        if !lhs_hier.path.iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        // The right-hand side must be a member of a call (`f(x).m`): test
        // that first, as it rules out almost every assignment without the
        // name resolution below.
        let mut chain = Vec::new();
        let mut cur = &ca.rhs;
        while let ExprKind::MemberAccess(bx_member_access1) = &cur.kind {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
            chain.push(member.name.as_str());
            cur = expr;
        }
        if chain.is_empty() || !matches!(cur.kind, ExprKind::Call(_)) {
            return None;
        }
        let leaf_name = Self::resolve_hier_name_static(lhs_hier, &self.module);
        let &leaf_id = self.signal_name_to_id.get(leaf_name.as_str())?;
        if self.sdf_delays.get(leaf_id).copied().unwrap_or(0) != 0
            || (self.preserve_sdf_wiring
                && self
                    .module_paths
                    .as_ref()
                    .is_some_and(|p| p.is_path_net(leaf_id)))
        {
            return None;
        }
        chain.reverse();
        let member_chain = chain.join(".");
        let base_name = leaf_name
            .strip_suffix(&member_chain)
            .and_then(|s| s.strip_suffix('.'))?;
        if base_name.is_empty() {
            return None;
        }
        Some((leaf_id, base_name.to_string(), cur, member_chain))
    }

    #[allow(clippy::type_complexity)]
    fn try_coalesce_struct_call_run(
        &mut self,
        run: &[(crate::compiler::elaborate::FullContinuousAssignment, usize, String, String)],
        reads: &mut HashSet<String>,
        writes: &mut HashSet<String>,
        t0_effects: &mut super::time0_effects::Time0Effects,
    ) -> Option<(
        CombItem,
        Vec<usize>,
        HashSet<String>,
        Option<String>,
        crate::ast::Span,
        bool,
        Option<Arc<str>>,
        HashSet<String>,
        bool,
    )> {
        let (ca0, _, base_name, _) = run.first()?;
        let mut cur = &ca0.rhs;
        while let ExprKind::MemberAccess(bx_member_access2) = &cur.kind {let expr = &bx_member_access2.expr;
            cur = expr;
        }
        let ExprKind::Call(bx_call1) = &cur.kind else {
            return None;
        };let (func, args) = (&bx_call1.func, &bx_call1.args);
        let ca_span = ca0.lhs.span;
        let call_expr = cur.clone();

        reads.clear();
        writes.clear();
        let frame_local_reads = Self::with_frame_local_reads(|| {
            Self::collect_expr_reads(&call_expr, &self.module, reads)
        });
        let mut rooted_reads: HashSet<String> = HashSet::default();
        Self::collect_rooted_ident_names(&call_expr, &mut rooted_reads);
        for &(_, id, _, _) in run {
            writes.insert(self.name_for_id(id).to_string());
        }
        // §6.6.7: the nettype pass folds every driver of a user-defined
        // nettype net into one resolver call per member,
        // `n.m = res('{d0, d1, ...}).m`, with the actuals named in the scope
        // that declares the net (`rhs_parent_scoped`). Those names resolve
        // as written, exactly as the uncoalesced path resolves them.
        let parent_scoped = ca0.rhs_parent_scoped;
        let scope_hint = if parent_scoped {
            None
        } else if self.signal_name_to_id.contains_key(base_name.as_str()) {
            base_name
                .rsplit_once('.')
                .map(|(sc, _)| sc.to_string())
                .or_else(|| self.infer_scope_from_rw_sets(writes, reads))
        } else {
            self.infer_scope_from_rw_sets(writes, reads)
        };

        let wids: Vec<usize> = run.iter().map(|&(_, id, _, _)| id).collect();
        let mut compiler = super::bytecode::BytecodeCompiler::new(
            &self.signal_name_to_id,
            &self.signal_signed,
            &self.signal_widths,
            &self.module.arrays,
            &self.widths,
        );
        compiler.set_unpacked_structs(&self.unpacked_struct_leaves);
        compiler.set_scope_hint(scope_hint.clone());
        compiler.set_pkg_enum_consts(&self.pkg_enum_consts);
        compiler.set_params(&self.module.parameters);
        compiler.set_param_leaf_idx(self.param_leaf_index());
        compiler.set_cast_widths(&self.cast_widths);
        compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
        compiler.set_packed_elem_widths(&self.module.packed_signal_elem_widths);
        compiler.set_signal_two_state(&self.signal_two_state);
        compiler.set_typedefs(&self.module.typedefs, &self.module.typedef_elem_widths);
        compiler.set_typedef_types(&self.module.typedef_types);
        compiler.set_assoc_elem_widths(&self.module.assoc_elem_widths);
        compiler.set_assoc_arrays(&self.module.associative_arrays);
        compiler.set_packed_full_dims(&self.module.packed_full_dims);
        Self::set_pattern_type_tables(&self.module, &mut compiler);
        compiler.set_multi_dim_arrays(&self.multi_dim_array_names);
        compiler.set_arrays_2d(&self.module.arrays_2d);
        compiler.set_collection_denies(&self.module.dynamic_arrays, &self.module.queue_vars);
        compiler.set_array_first_id(&self.array_first_id);
        compiler.set_array_nd_first_id(&self.array_nd_first_id);
        compiler.set_functions(&self.module.functions);
        compiler.set_signal_real(&self.signal_real);
        compiler.set_deferred_callables(
            &self.module.deferred_function_bodies,
            &self.module.deferred_task_bodies,
            &self.module.packages,
        );
        compiler.top_module_name = Some(self.module.name.clone());

        let item = if let Some(outputs) =
            compiler.compile_struct_call_multi(func.as_ref(), args.as_slice())
        {
            let mut matched = Vec::with_capacity(run.len());
            for &(_, leaf_id, _, ref member) in run {
                if let Some((_, out_reg, _, _)) = outputs.iter().find(|(m, _, _, _)| m == member) {
                    matched.push((leaf_id, *out_reg, self.signal_widths[leaf_id]));
                } else {
                    matched.clear();
                    break;
                }
            }
            if matched.len() == run.len() {
                for (leaf_id, out_reg, w) in matched {
                    compiler.emit(super::bytecode::Insn::BlockingAssign(
                        super::bytecode::as_sig_id(leaf_id),
                        out_reg,
                        w,
                    ));
                }
                Some(CombItem::CompiledContAssign {
                    compiled: compiler.finish(),
                })
            } else {
                None
            }
        } else {
            None
        };

        let item = match item {
            // §6.6.7: a compiled (so pure) resolver whose members each depend
            // only on the same member of the drivers is better left one
            // assign per member, each pruned to its own inputs
            // (`udn_fieldwise`): a write to one driver member then re-runs
            // one member's sum, not the whole resolver.
            Some(CombItem::CompiledContAssign { ref compiled })
                if parent_scoped
                    && std::env::var_os("XEZIM_NO_UDN_FIELDWISE").is_none()
                    && super::udn_fieldwise::store_slices(&compiled.instructions).is_some_and(
                        |s| s.len() == run.len() && super::udn_fieldwise::disjoint(&s),
                    ) =>
            {
                for &(_, id, _, _) in run {
                    self.udn_fieldwise_leaves.insert(id);
                }
                return None;
            }
            Some(compiled) => compiled,
            // A resolver the compiled form declined (an impure one among
            // them) keeps one assign per member, so it is called as often
            // as it was before members were coalesced.
            None if parent_scoped => return None,
            None => {
                // Interpreted single-eval fallback: evaluate `f(args)` ONCE in
                // `CombItem::ContAssign` via `spread_into_unpacked_struct`,
                // provided `base_name` resolves to a member-wise unpacked struct.
                let base_is_struct = self
                    .module
                    .var_decl_types
                    .get(base_name.as_str())
                    .is_some_and(|dt| {
                        matches!(
                            self.resolve_dt_ref(dt),
                            DataType::Struct(su) if Self::spreads_member_wise(su)
                        )
                    })
                    && !self.has_dynamic_array(base_name.as_str())
                    && !self.has_array_entry(base_name.as_str())
                    && !self.names_nd_subarray(base_name.as_str())
                    && !self.has_assoc_entry(base_name.as_str());
                if !base_is_struct {
                    return None;
                }
                CombItem::ContAssign {
                    lhs: Box::new(super::property_initialization::prop_ident_expr(base_name)),
                    rhs: Box::new(call_expr.clone()),
                    delay: 0,
                    delay_target: None,
                    delay_exprs: None,
                    hdl_delay: false,
                }
            }
        };

        let ca_time0_effects = {
            let frame = super::time0_effects::T0Frame::expr();
            self.t0_expr_has_effects(&call_expr, None, &frame, t0_effects)
        };
        for &(_, id, _, _) in run {
            let name = self.name_for_id(id);
            if !self.collapsed_port_children.contains(name) {
                self.cont_driven.insert(id);
            }
        }
        let origin_scope = ca0
            .extras
            .as_ref()
            .and_then(|e| e.origin.as_ref())
            .map(|(_, s)| Arc::clone(s));
        Some((
            item,
            wids,
            rooted_reads,
            scope_hint,
            ca_span,
            ca_time0_effects,
            origin_scope,
            frame_local_reads,
            parent_scoped,
        ))
    }

    /// §23.6: fold a hierarchical reference that walks through an INDEXED
    /// scope (`tb.gl[0].u.sig`) into the single hierarchical `Ident` spelling
    /// flat signal names use.
    ///
    /// `rewrite_expr_impl` folds `a.b.c` into one `Ident` path, but only when
    /// the rewritten base is itself an `Ident`: an `Index` base stays an
    /// `Index` node (a select is not a scope segment for a plain leaf), so
    /// `gl[0].u.sig` reaches the simulator as
    /// `MemberAccess{ MemberAccess{ Index{ MemberAccess{ Ident } } } }`.
    /// Every consumer of a continuous-assign TARGET names it from a single
    /// `Ident` — `collect_lhs_writes`, the alias fan-out, `cont_driven` — so
    /// that chain produced no write target at all: `wids` stayed empty and
    /// the assignment silently drove nothing, with no diagnostic. A testbench
    /// connecting an instance's INPUT PORT inside a for-generate
    /// (`assign tb.gen_blk[0].u.port_in = drv.value;`) therefore left the DUT
    /// input at `z` while the driver side ran normally.
    ///
    /// Name-guarded, like the member-access fold above: a packed-array
    /// element (`a[2].b` of a 2-D vector) or any path with no stored signal
    /// is left exactly as it was. A non-constant select cannot name a
    /// generate scope (§27.5), so such a path is left alone too.
    ///
    /// A select on the leaf (`g[0].u.c[0]`, `g[0].u.c[2:1]`) stays a select
    /// of the folded name, the shape `u.c[0]` already has.
    pub(super) fn fold_indexed_hier_path(&self, e: &Expression) -> Option<Expression> {
        // A constant unpacked select can name a stored scalar leaf. Resolve
        // the complete path first, then peel any remaining packed selects.
        if let Some(flat) = self.constant_selected_storage(e) {
            let mut stored = Self::flat_name_ident(flat, e.span);
            // §23.3.3: an actual of the parent stays one, so that a child's
            // own array of the name does not take its place.
            if let ExprKind::Ident(h) = &mut stored.kind {
                h.root = Self::name_root(e);
            }
            return Some(stored);
        }
        let expr = match &e.kind {
            ExprKind::Index { expr, .. } => expr,
            ExprKind::RangeSelect(__z) => &__z.expr,
            _ => return None,
        };
        let base = self.fold_indexed_hier_path(expr)?;
        let mut out = e.clone();
        match &mut out.kind {
            ExprKind::Index { expr, .. } => **expr = base,
            ExprKind::RangeSelect(__z) => *__z.expr = base,
            _ => {}
        }
        Some(out)
    }

    /// The root of the name at the head of a chain of selects and members.
    pub(super) fn name_root(e: &Expression) -> Option<crate::ast::expr::HierRoot> {
        match &e.kind {
            ExprKind::Ident(h) => h.root.clone(),
            ExprKind::Index { expr, .. } => Self::name_root(expr),
            ExprKind::MemberAccess(m) => Self::name_root(&m.expr),
            ExprKind::RangeSelect(r) => Self::name_root(&r.expr),
            _ => None,
        }
    }

    pub(super) fn constant_selected_storage(&self, expr: &Expression) -> Option<String> {
        self.selected_path_storage(expr, false)
    }

    /// §25.5: normalize an indexed interface instance's modport member
    /// before building the dependency of a port connection (#1602 H09).
    pub(super) fn indexed_modport_member(&self, expr: &Expression) -> Option<Expression> {
        if self.modport_names.is_empty() {
            return None;
        }
        let rooted_select = matches!(&expr.kind, ExprKind::Ident(h)
            if h.root.as_deref() == Some("$root")
                && h.path.iter().rev().skip(1).any(|seg| !seg.selects.is_empty()));
        if !rooted_select && !Self::select_entered_member_shape(expr) {
            return None;
        }
        let name = self.selected_path_storage(expr, true)?;
        Some(Self::flat_name_ident(name, expr.span))
    }

    pub(super) fn constant_path_spelling(&self, expr: &Expression) -> Option<(String, bool)> {
        fn append(
            e: &Expression,
            module: &ElaboratedModule,
            name: &mut String,
            selected: &mut bool,
        ) -> Option<()> {
            use std::fmt::Write;
            let index = |name: &mut String, sel: &Expression| {
                let i =
                    super::elaborate::const_eval_i64_with_params(sel, Some(&module.parameters))?;
                write!(name, "[{i}]").ok()
            };
            match &e.kind {
                ExprKind::Ident(h) => {
                    let rooted = h.root.as_deref() == Some("$root");
                    if rooted {
                        name.push_str("$root.");
                    } else if h.root.is_some() {
                        return None;
                    }
                    // Port substitution can mark an explicitly rooted path
                    // whose first segment already spells out `$root`.
                    let skip_root = usize::from(
                        rooted && h.path.first().is_some_and(|s| s.name.name == "$root"),
                    );
                    for (i, seg) in h.path[skip_root..].iter().enumerate() {
                        if i != 0 {
                            name.push('.');
                        }
                        name.push_str(&seg.name.name);
                        for sel in &seg.selects {
                            index(name, sel)?;
                            *selected = true;
                        }
                    }
                }
                ExprKind::MemberAccess(bx_member_access3) => {let (expr, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                    append(expr, module, name, selected)?;
                    name.push('.');
                    name.push_str(&member.name);
                }
                ExprKind::Index { expr, index: sel } => {
                    append(expr, module, name, selected)?;
                    index(name, sel)?;
                    *selected = true;
                }
                _ => return None,
            }
            Some(())
        }
        let mut path = String::new();
        let mut selected = false;
        append(expr, &self.module, &mut path, &mut selected)?;
        Some((path, selected))
    }

    /// §20.7, §23.6: resolve storage named through a selected generate or
    /// instance scope. An array root may have no scalar signal ID.
    pub(super) fn query_hier_storage(&self, expr: &Expression) -> Option<String> {
        match &expr.kind {
            ExprKind::MemberAccess(_) => {}
            ExprKind::Ident(h) if h.path.len() > 1
                && h.path.last().is_some_and(|seg| seg.selects.is_empty()) => {}
            _ => return None,
        }
        let (path, selected) = self.constant_path_spelling(expr)?;
        if !selected {
            return None;
        }
        let declared = |key: &str| {
            self.has_fixed_array_dims(key)
                || self.coll_shape_of(key).is_some()
                || self.has_dynamic_array(key)
                || self.has_queue_var(key)
                || self.module.packed_full_dims.contains_key(key)
                || self.signal_name_to_id.contains_key(key)
        };
        let rooted = path.strip_prefix("$root.");
        let raw = rooted.unwrap_or(&path);
        if rooted.is_none()
            && let Some(first) = raw.split(['.', '[']).next()
            && (self.method_local_shadows(first)
                || self.dyn_name_lookup(first).is_some()
                || self.module.var_decl_types.contains_key(first)
                || self.hint_scoped(first).is_some_and(|key| {
                    self.module.var_decl_types.contains_key(&key)
                }))
        {
            return None;
        }
        if rooted.is_none()
            && let Some(scope) = self.name_resolve_hint.borrow().as_deref()
            && !scope.is_empty()
        {
            let scoped = format!("{scope}.{raw}");
            if declared(&scoped) {
                return Some(scoped);
            }
        }
        if declared(raw) {
            return Some(raw.to_owned());
        }
        let relative = raw.strip_prefix(&self.module.name)?.strip_prefix('.')?;
        declared(relative).then(|| relative.to_owned())
    }

    fn selected_path_storage(&self, expr: &Expression, modport: bool) -> Option<String> {
        let (path, selected) = self.constant_path_spelling(expr)?;
        if !selected {
            return None;
        }
        let rooted = path.strip_prefix("$root.");
        let name = rooted.unwrap_or(&path);
        if modport {
            let name = name
                .strip_prefix(&self.module.name)
                .and_then(|tail| tail.strip_prefix('.'))
                .unwrap_or(name);
            let stored = self.strip_modport_segments(name)?;
            return self
                .signal_name_to_id
                .contains_key(&stored)
                .then_some(stored);
        }
        let stored = if rooted.is_none() && self.signal_name_to_id.contains_key(name) {
            name
        } else {
            let short = name.strip_prefix(&self.module.name)?.strip_prefix('.')?;
            self.signal_name_to_id.get(short)?;
            short
        };
        let (owner, _) = stored.rsplit_once('.')?;
        // An unpacked struct member's selected leaf has its own storage,
        // including when the member is itself an array.
        if self.module.struct_members.contains_key(owner) {
            return Some(stored.to_string());
        }
        // Arrays declared inside indexed scopes still need their selectors
        // for packed bounds and element types.
        if stored.ends_with(']') {
            let mut base = stored;
            while let Some(open) = base.rfind('[') {
                if !base.ends_with(']') {
                    break;
                }
                base = &base[..open];
                if (self.module.arrays.contains_key(base)
                    || self.module.arrays_2d.contains_key(base)
                    || self.module.arrays_nd.contains_key(base))
                    && !self.module.struct_members.contains_key(base)
                {
                    return None;
                }
            }
        }
        owner.contains(']').then(|| stored.to_string())
    }

    fn fold_indexed_scope_reads(&self, expr: &mut Expression) {
        if let Some(folded) = self.indexed_modport_member(expr).or_else(|| {
            Self::select_entered_member_shape(expr)
                .then(|| self.fold_indexed_hier_path(expr))?
        }) {
            *expr = folded;
            return;
        }
        match &mut expr.kind {
            ExprKind::Unary { operand, .. } => {
                self.fold_indexed_scope_reads(operand);
             },
            ExprKind::Paren(operand) => {
                self.fold_indexed_scope_reads(operand);
             },
            ExprKind::MemberAccess(bx_member_access4) => {let operand = &mut bx_member_access4.expr;
                self.fold_indexed_scope_reads(operand);
             }
            ExprKind::Binary { left, right, .. }
            | ExprKind::Index {
                expr: left,
                index: right,
            }
            | ExprKind::Range(left, right) => {
                self.fold_indexed_scope_reads(left);
                self.fold_indexed_scope_reads(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                for part in [condition, then_expr, else_expr] {
                    self.fold_indexed_scope_reads(part);
                }
            }
            ExprKind::RangeSelect(bx_range_select1) => {let (expr, left, right) = (&mut bx_range_select1.expr, &mut bx_range_select1.left, &mut bx_range_select1.right);
                for part in [expr, left, right] {
                    self.fold_indexed_scope_reads(part);
                }
            }
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&mut bx_replication1.count, &mut bx_replication1.exprs);
                self.fold_indexed_scope_reads(count);
                for part in exprs {
                    self.fold_indexed_scope_reads(part);
                }
            }
            ExprKind::Concatenation(parts) => {
                for part in parts {
                    self.fold_indexed_scope_reads(part);
                }
             },
            ExprKind::Call(bx_call2) => {let parts = &mut bx_call2.args;
                for part in parts {
                    self.fold_indexed_scope_reads(part);
                }
             },
            ExprKind::SystemCall(bx_system_call1) => {let parts = &mut bx_system_call1.args;
                for part in parts {
                    self.fold_indexed_scope_reads(part);
                }
             }
            ExprKind::NamedArg(bx_named_arg1) if bx_named_arg1.expr.is_some() => {let Some(value) = bx_named_arg1.expr.as_mut() else { unreachable!() };
                self.fold_indexed_scope_reads(value);
            }
            _ => {}
        }
    }

    /// An `Ident` whose single segment is already the fully-qualified stored
    /// name (`u.a`, `g[0].u.a`, `s.member`). The shape the member-access fold
    /// above and `fold_indexed_hier_path` both emit: `resolve_hier_name`
    /// passes a one-segment, select-free path through unchanged, so a name
    /// that has already been resolved survives the later resolution passes
    /// (re-resolving a `[0]`-selecting path truncated it back to the leaf).
    pub(super) fn flat_name_ident(flat: String, span: crate::ast::Span) -> Expression {
        Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier { name: flat, span },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        )
    }

    /// #1108, §9.4.2: an element of an unpacked array in a scope entered
    /// through a select (`lane[0].payload[2]`, an array of instances) as
    /// the element's own stored signal. `fold_indexed_hier_path` folds only
    /// up to a stored signal, and the array itself (`lane[0].payload`) is
    /// none, so an event control on the element waited on nothing.
    pub(super) fn fold_indexed_elem_path(&self, e: &Expression) -> Option<Expression> {
        if !matches!(e.kind, ExprKind::Index { .. }) {
            return None;
        }
        let flat = self.select_entered_stored_name(e)?;
        Some(Self::flat_name_ident(flat, e.span))
    }

    /// The stored name of path `e` when it enters a scope through a select.
    fn select_entered_stored_name(&self, e: &Expression) -> Option<String> {
        let mut path: Vec<crate::ast::expr::HierPathSegment> = Vec::new();
        if !Self::fold_hier_path_segments(e, &mut path) || path.len() < 2 {
            return None;
        }
        if !path[..path.len() - 1].iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        // The signal table stores top-level instance and signal names WITHOUT
        // the top module's own name (`top.u.a` is keyed `u.a`); the read side
        // strips it explicitly (`resolve_read_name`), the write side does not.
        // Strip it here so the folded path names a stored signal.
        if path.len() > 1
            && !self.module.name.is_empty()
            && path[0].selects.is_empty()
            && path[0].name.name == self.module.name
        {
            path.remove(0);
        }
        let hier = crate::ast::expr::HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path,
            span: e.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        };
        let flat = Self::resolve_hier_name_static(&hier, &self.module);
        self.signal_name_to_id.get(flat.as_str())?;
        Some(flat)
    }

    /// Whether any instance of the design sits in an indexed scope: an
    /// element of an array of instances, or a generate-loop block.
    #[inline]
    pub(super) fn has_indexed_scopes(&self) -> bool {
        *self
            .indexed_scopes
            .get_or_init(|| self.module.instances.iter().any(|i| i.path.contains('[')))
    }

    /// Whether `e` is a select chain over a member reached through a select
    /// (`lane[0].payload`, `lane[0].payload[2]`, `lane[0].nest[1][j]`).
    #[inline]
    pub(crate) fn select_entered_member_shape(e: &Expression) -> bool {
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => { cur = expr },
            ExprKind::RangeSelect(bx_range_select2) => { let expr = &bx_range_select2.expr; cur = expr },
                ExprKind::MemberAccess(bx_member_access5) => {let expr = &bx_member_access5.expr;
                    if matches!(expr.kind, ExprKind::Index { .. }) {
                        return true;
                    }
                    cur = expr;
                }
                // The same path as one identifier whose scope segment
                // carries the select (`foreach (lane[0].payload[i])`).
                ExprKind::Ident(h) => {
                    return h.root.is_none()
                        && h.path.len() >= 2
                        && h.path[..h.path.len() - 1]
                            .iter()
                            .any(|s| !s.selects.is_empty());
                }
                _ => return false,
            }
        }
    }

    /// §23.3.2, §7.4: an unpacked array that is a member of an element of
    /// an array of instances (`lane[0].payload`) is named, where the
    /// instance is not an array, by one identifier (`one.payload`), and
    /// every array operation resolves it from that: a whole-array read or
    /// assignment, a `foreach`, an array query, a subroutine actual, a
    /// nonblocking element write, an element of a multidimensional member.
    /// Through an array of instances the path stays a member access on a
    /// select, which none of them take for an array. Rewrite such a path
    /// (and a select chain over it) onto the array's stored name. `None`
    /// for any other path.
    pub(super) fn inst_array_member_canon(&self, e: &Expression) -> Option<Expression> {
        if !self.has_indexed_scopes() || !Self::select_entered_member_shape(e) {
            return None;
        }
        self.inst_array_member_canon_inner(e)
    }

    fn inst_array_member_canon_inner(&self, e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::Index { expr, .. } => {
                let base = self.inst_array_member_canon_inner(expr)?;
                let mut out = e.clone();
                match &mut out.kind {
                    ExprKind::Index { expr, .. } => **expr = base,
                    ExprKind::RangeSelect(__z) => *__z.expr = base,
                    _ => {}
                }
                Some(out)
             },
            ExprKind::RangeSelect(bx_range_select3) => {let expr = &bx_range_select3.expr;
                let base = self.inst_array_member_canon_inner(expr)?;
                let mut out = e.clone();
                match &mut out.kind {
                    ExprKind::Index { expr, .. } => **expr = base,
                    ExprKind::RangeSelect(__z) => *__z.expr = base,
                    _ => {}
                }
                Some(out)
             }
            ExprKind::MemberAccess(bx_member_access6) => {let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member);
                let flat = self.select_entered_array_name(expr, member)?;
                Some(Self::flat_name_ident(flat, e.span))
            }
            ExprKind::Ident(h) => {
                let (last, scope) = h.path.split_last()?;
                let flat = self.select_entered_array_name_of(scope.to_vec(), &last.name)?;
                let ident = Self::flat_name_ident(flat, e.span);
                // The array's own selects stay selects of the folded name.
                Some(last.selects.iter().fold(ident, |base, sel| {
                    Expression::new(
                        ExprKind::Index {
                            expr: Box::new(base),
                            index: Box::new(sel.clone()),
                        },
                        e.span,
                    )
                }))
            }
            _ => None,
        }
    }

    /// `inst_array_member_canon` for the member access `base.member`.
    pub(super) fn inst_array_member_canon_parts(
        &self,
        base: &Expression,
        member: &crate::ast::Identifier,
    ) -> Option<Expression> {
        if !self.has_indexed_scopes()
            || !(matches!(base.kind, ExprKind::Index { .. }) || Self::select_entered_member_shape(base))
        {
            return None;
        }
        let flat = self.select_entered_array_name(base, member)?;
        Some(Self::flat_name_ident(flat, base.span))
    }

    /// The stored name of the unpacked array the member path `e` names when
    /// it enters a scope through a select and the root of the path is not
    /// itself a variable.
    fn select_entered_array_name(
        &self,
        base: &Expression,
        member: &crate::ast::Identifier,
    ) -> Option<String> {
        // An element of a variable (`arr[0].m` of an array of structures, a
        // queue of handles) is not a scope. Checked first, on the borrowed
        // root name: this runs for every such member read.
        let root = Self::expr_root_first_seg(base)?;
        if self.has_array_entry(root)
            || self.has_dynamic_array(root)
            || self.has_queue_var(root)
            || self.has_assoc_entry(root)
            || self
                .local_stack
                .last()
                .is_some_and(|f| f.contains_key(root))
        {
            return None;
        }
        let mut path: Vec<crate::ast::expr::HierPathSegment> = Vec::new();
        if !Self::fold_hier_path_segments(base, &mut path) {
            return None;
        }
        self.select_entered_array_name_of(path, member)
    }

    /// `select_entered_array_name` for the scope segments `path` and the
    /// member `member` below them.
    fn select_entered_array_name_of(
        &self,
        mut path: Vec<crate::ast::expr::HierPathSegment>,
        member: &crate::ast::Identifier,
    ) -> Option<String> {
        let root = path.first()?.name.name.as_str();
        if self.has_array_entry(root)
            || self.has_dynamic_array(root)
            || self.has_queue_var(root)
            || self.has_assoc_entry(root)
            || self
                .local_stack
                .last()
                .is_some_and(|f| f.contains_key(root))
            || path.iter().any(|s| {
                s.selects
                    .iter()
                    .any(|x| !matches!(x.kind, ExprKind::Number(_)))
            })
        {
            return None;
        }
        path.push(crate::ast::expr::HierPathSegment {
            name: member.clone(),
            selects: Vec::new(),
            scoped: false,
        });
        let rooted = path.len() > 1 && path[0].name.name == "$root";
        if rooted {
            path.remove(0);
        }
        if path.len() > 1 && path[0].selects.is_empty() && path[0].name.name == self.module.name {
            path.remove(0);
        }
        let hier = crate::ast::expr::HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path,
            span: member.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        };
        let flat = Self::resolve_hier_name_static(&hier, &self.module);
        // §23.3.2, §7.4: a selected instance can contain a scalar or
        // packed vector as well as an unpacked array. Use its registered
        // storage so further selects keep that signal's packed geometry.
        let has_storage = |n: &str| {
            self.has_array_entry(n)
                || self.module.arrays_2d.contains_key(n)
                || self.module.arrays_nd.contains_key(n)
                || self.signal_name_to_id.contains_key(n)
        };
        if has_storage(&flat) {
            return Some(flat);
        }
        if rooted {
            return None;
        }
        self.hint_scoped(&flat).filter(|s| has_storage(s))
    }

    /// Flatten `a`, `a.b`, `a[0].b`, `a[0].b[1]` into segments, pushing an
    /// index onto the segment it selects. `false` for anything that is not a
    /// pure path, a `$root`-qualified path, or a non-constant index.
    pub(super) fn fold_hier_path_segments(
        e: &Expression,
        path: &mut Vec<crate::ast::expr::HierPathSegment>,
    ) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.is_empty() {
                    return false;
                }
                path.extend(h.path.iter().cloned());
                true
            }
            ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                if !Self::fold_hier_path_segments(expr, path) {
                    return false;
                }
                path.push(crate::ast::expr::HierPathSegment {
                    name: member.clone(),
                    selects: Vec::new(),
                    scoped: false,
                });
                true
            }
            ExprKind::Index { expr, index } => {
                // §27.5: only a constant index names a scope.
                if !matches!(index.kind, ExprKind::Number(_)) {
                    return false;
                }
                if !Self::fold_hier_path_segments(expr, path) {
                    return false;
                }
                match path.last_mut() {
                    Some(last) => {
                        last.selects.push(index.as_ref().clone());
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    pub(super) fn prepared_comb_cache_eligible(&self) -> bool {
        self.prepared_comb_cache_path.is_some()
            // Instrumented entries hold per-run counters.
            && self.code_cov.is_none()
            && self.module.udp_instances.is_empty()
            && self.module.timing_checks.is_empty()
            && self.sdf_delays.is_empty()
            // Region fusion (XEZIM_REGIONS) rewrites the entry list; a cache
            // written under one setting must not be replayed under the other.
            && !matches!(std::env::var("XEZIM_REGIONS").as_deref(), Ok("1" | "shared"))
            // Vector coalescing also rewrites the entry list and remains an
            // opt-in experiment, so keep its prepared form out of the shared
            // cache until the mode becomes part of the cache key.
            && !matches!(std::env::var("XEZIM_VEC_COALESCE").as_deref(), Ok("1"))
    }

    pub(super) fn drop_comb_source_ast(&mut self) {
        self.module.continuous_assigns = Vec::new();
        self.module.pending_cont_assign = Vec::new();
        self.module.always_blocks = Vec::new();
        #[cfg(all(target_env = "gnu", not(miri)))]
        unsafe {
            libc::malloc_trim(0);
        }
        // Hand the pages freed by the comb build (the source ASTs, the
        // ordering graph, the build's temporaries) back to the OS now: the
        // allocator would otherwise keep them resident through the whole
        // simulation (64k-cell DRAM: 1373 -> 857 MB steady RSS). The callee
        // skips a small process, where purging only splits huge pages.
        xezim_core::release_free_memory();
    }

    pub(super) fn prepared_comb_cache_is_valid(&self, cache: &PreparedCombCache) -> bool {
        let signal_count = self.signal_table.len();
        let entry_count = cache.entries.len();
        cache.signal_count == signal_count
            && cache.dep_offsets.len() == signal_count + 1
            && cache.dep_offsets.first().copied() == Some(0)
            && cache.dep_offsets.windows(2).all(|pair| pair[0] <= pair[1])
            && cache.dep_offsets.last().copied().map(|n| n as usize)
                == Some(cache.dep_entries.len())
            && cache
                .dep_entries
                .iter()
                .all(|&idx| (idx as usize) < entry_count)
            && cache.unresolved_idx.iter().all(|&idx| idx < entry_count)
            && cache.time0_idx.iter().all(|&idx| idx < entry_count)
            && cache
                .entries
                .iter()
                .chain(cache.time0_deferred.iter())
                .all(|entry| {
                    entry
                        .cold
                        .read_signal_ids
                        .iter()
                        .chain(entry.cold.write_signal_ids.iter())
                        .all(|&id| (id as usize) < signal_count)
                })
            && cache.cont_driven.iter().all(|&id| id < signal_count)
            && cache
                .gate_fall_delay_by_id
                .keys()
                .chain(cache.gate_off_delay_by_id.keys())
                .all(|&id| id < signal_count)
    }

    pub(super) fn try_load_prepared_comb_cache(&mut self) -> bool {
        if !self.prepared_comb_cache_eligible() {
            return false;
        }
        let path = self.prepared_comb_cache_path.as_ref().unwrap().clone();
        let result = (|| -> Result<PreparedCombCache, String> {
            use std::io::Read;
            let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            let mut reader = std::io::BufReader::new(file);
            let mut magic = [0u8; PREPARED_COMB_MAGIC.len()];
            reader.read_exact(&mut magic).map_err(|e| e.to_string())?;
            if &magic != PREPARED_COMB_MAGIC {
                return Err("bad format marker".to_string());
            }
            bincode::serde::decode_from_std_read(&mut reader, xezim_core::xez_bincode_config())
                .map_err(|e| e.to_string())
        })();
        let cache = match result {
            Ok(cache) if self.prepared_comb_cache_is_valid(&cache) => cache,
            Ok(_) => {
                eprintln!(
                    "[CACHE] prepared-comb rejected invalid payload: {}",
                    path.display()
                );
                let _ = std::fs::remove_file(&path);
                return false;
            }
            Err(err) if path.exists() => {
                eprintln!(
                    "[CACHE] prepared-comb unreadable ({}): {}",
                    err,
                    path.display()
                );
                let _ = std::fs::remove_file(&path);
                return false;
            }
            Err(_) => return false,
        };

        // The settle loop walks this CSR without bounds checks: a cache file
        // whose prefix sum is not monotone, does not end at the entry count,
        // or names an entry past the table is rejected and rebuilt.
        {
            let n_entries = cache.entries.len();
            let offs = &cache.dep_offsets;
            let csr_ok = offs.first().is_none_or(|&f| f == 0)
                && offs.windows(2).all(|w| w[0] <= w[1])
                && offs
                    .last()
                    .is_none_or(|&l| l as usize == cache.dep_entries.len())
                && cache.dep_entries.iter().all(|&e| (e as usize) < n_entries);
            if !csr_ok {
                eprintln!(
                    "[CACHE] prepared-comb dependency table inconsistent; rebuilding: {}",
                    path.display()
                );
                let _ = std::fs::remove_file(&path);
                return false;
            }
        }
        self.comb_writer_index = None;
        self.comb_entries = cache.entries;
        self.ts_comb.clear();
        self.comb_dep_offsets = cache.dep_offsets;
        self.comb_dep_entries = cache.dep_entries;
        self.comb_dep_edges.clear();
        self.gate_lane_valid = false;
        self.comb_unresolved_idx = cache.unresolved_idx;
        self.comb_time0_idx = cache.time0_idx;
        self.comb_time0_deferred = cache.time0_deferred;
        // Cached entries carry pids from the cache-producing run; allocate fresh
        // non-colliding pids in this Simulator's pid space and register them.
        let mut pid_remap: HashMap<usize, usize> = HashMap::default();
        let mut next_pid = self.next_pid;
        let mut new_always_pids: Vec<usize> = Vec::new();
        for e in &mut self.comb_entries {
            if matches!(
                e.item,
                CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. }
            ) {
                let new_pid = next_pid;
                next_pid += 1;
                if let Some(old) = e.cold.always_pid {
                    pid_remap.insert(old, new_pid);
                }
                e.cold.always_pid = Some(new_pid);
                new_always_pids.push(new_pid);
            }
        }
        for e in &mut self.comb_time0_deferred {
            if let Some(old) = e.cold.always_pid {
                let new_pid = *pid_remap.entry(old).or_insert_with(|| {
                    let p = next_pid;
                    next_pid += 1;
                    new_always_pids.push(p);
                    p
                });
                e.cold.always_pid = Some(new_pid);
            }
        }
        self.next_pid = next_pid;
        for p in new_always_pids {
            self.mark_always_block_pid(p);
        }
        self.cont_driven = cache.cont_driven;
        self.initialize_continuously_driven_nets();
        self.rebuild_packed_seg_deps();
        self.rebuild_sig_range_deps();
        self.gate_fall_delay_by_id
            .extend(cache.gate_fall_delay_by_id);
        self.gate_off_delay_by_id.extend(cache.gate_off_delay_by_id);
        self.drop_comb_source_ast();
        eprintln!(
            "[CACHE] prepared-comb hit: {} entries from {}",
            self.comb_entries.len(),
            path.display()
        );
        true
    }

    pub(super) fn write_prepared_comb_cache(&self) {
        if !self.prepared_comb_cache_eligible() {
            return;
        }
        let path = self.prepared_comb_cache_path.as_ref().unwrap();
        let Some(parent) = path.parent() else {
            return;
        };
        if let Err(err) = std::fs::create_dir_all(parent) {
            eprintln!("[CACHE] prepared-comb store skipped: {}", err);
            return;
        }
        let tmp = path.with_extension(format!("xezcomb.tmp.{}", std::process::id()));
        let result = (|| -> Result<(), String> {
            let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            let mut writer = std::io::BufWriter::new(file);
            writer
                .write_all(PREPARED_COMB_MAGIC)
                .map_err(|e| e.to_string())?;
            let payload = PreparedCombCacheRef {
                signal_count: self.signal_table.len(),
                entries: &self.comb_entries,
                dep_offsets: &self.comb_dep_offsets,
                dep_entries: &self.comb_dep_entries,
                unresolved_idx: &self.comb_unresolved_idx,
                time0_idx: &self.comb_time0_idx,
                time0_deferred: &self.comb_time0_deferred,
                cont_driven: &self.cont_driven,
                gate_fall_delay_by_id: &self.gate_fall_delay_by_id,
                gate_off_delay_by_id: &self.gate_off_delay_by_id,
            };
            bincode::serde::encode_into_std_write(
                &payload,
                &mut writer,
                xezim_core::xez_bincode_config(),
            )
            .map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
            drop(writer);
            std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
            Ok(())
        })();
        match result {
            Ok(()) => eprintln!(
                "[CACHE] prepared-comb stored: {} entries in {}",
                self.comb_entries.len(),
                path.display()
            ),
            Err(err) => {
                let _ = std::fs::remove_file(&tmp);
                eprintln!("[CACHE] prepared-comb store skipped: {}", err);
            }
        }
    }

    // Prepared tables store the program, not the initial signal values, so a
    // cache hit replays this initialization of the cold path before the
    // time-0 continuous assignments run.
    fn initialize_continuously_driven_nets(&mut self) {
        // §6.6.1 vs a DRIVEN net: an undriven net reads z, but a net that has a
        // continuous driver is not undriven — its value is whatever that driver
        // produces, and until the driver first resolves that is UNKNOWN, not
        // high-impedance. The distinction is invisible for a zero-delay driver
        // (the time-0 settle overwrites it immediately) but shows through the
        // whole delay window of a DELAYED one, which is exactly a gate-level
        // netlist: `and #(2,5) g(o, a, b);` leaves `o` readable for 5 ticks
        // before it first resolves, and it should read x there.
        //
        // A combinational CYCLE (`assign p = q; assign q = p;`) keeps this
        // x forever — measured: the reference does the SAME (cycles read x,
        // driven or not). `alias` is NOT a cycle — it unifies names onto one
        // net (see `alias_pairs`).
        //
        // Only all-z signals are touched, so a net given a real initial value
        // (supply0/1) keeps it. A tri0/tri1 net is no different from a wire
        // here: its pull is only the weak fallback where no driver drives, so
        // with a driver it is x as well until that driver resolves (measured
        // on the reference: `tri0 t; assign #2 t = a;` reads x until t=2).
        let cont_driven: Vec<usize> = self.cont_driven.iter().copied().collect();
        let has_pulled = self.module.resolved_net_kinds.values().any(|k| {
            matches!(
                k,
                xezim_core::elaborate::ResolvedNetKind::Tri0
                    | xezim_core::elaborate::ResolvedNetKind::Tri1
            )
        });
        for id in cont_driven {
            if self.signal_real[id] {
                continue;
            }
            let w = self.signal_widths[id];
            if w == 0 {
                continue;
            }
            let cur = &self.signal_table[id];
            let all_z = (0..w as usize).all(|i| cur.get_bit(i) == LogicBit::Z);
            let pulled = has_pulled
                && !all_z
                && self
                    .name_opt(id)
                    .and_then(|n| self.module.resolved_net_kinds.get(n))
                    .is_some_and(|k| {
                        matches!(
                            k,
                            xezim_core::elaborate::ResolvedNetKind::Tri0
                                | xezim_core::elaborate::ResolvedNetKind::Tri1
                        )
                    });
            if all_z || pulled {
                let mut v = Value::new(w); // all-x
                v.is_signed = self.signal_signed[id];
                self.signal_table[id] = v;
                self.sync_mirror(id);
            }
        }
    }

    /// Resolve a dotted static class-property read name (`"Cls.prop"`,
    /// `"pkg.Cls.prop"`, `"Derived.prop"`, `"c_t.prop"`, `"Cls.s.field"`)
    /// to `(static_key, width, is_signed)` using `static_prop_key_spec`.
    pub(super) fn resolve_static_read_proxy_key(
        &self,
        r: &str,
        scopes: &[Option<&str>],
    ) -> Option<(String, u32, bool)> {
        if self.module.classes.is_empty() || !r.contains('.') {
            return None;
        }
        let mut base = r;
        loop {
            let Some((cls_part, prop)) = base.rsplit_once('.') else {
                break;
            };
            let array_member = prop.split('[').next().unwrap_or(prop);
            if let Some(key) = self.static_fixed_key_in(cls_part, array_member) {
                // Fixed class arrays have no signal ID for their elements.
                // Their writes dirty a proxy shared by readers of the array.
                return Some((key, 1, false));
            }
            let mut key: Option<String> = None;
            if self.module.classes.contains_key(cls_part) {
                key = self.static_prop_key(cls_part, prop);
            } else if let Some((p, c)) = cls_part.split_once('.') {
                let pkg_cls = format!("{p}::{c}");
                if self.module.classes.contains_key(&pkg_cls) {
                    key = self.static_prop_key(&pkg_cls, prop);
                }
            }
            if key.is_none() {
                for sc in scopes.iter().flatten() {
                    let q = format!("{sc}.{cls_part}");
                    if self.module.classes.contains_key(&q) {
                        key = self.static_prop_key(&q, prop);
                        if key.is_some() {
                            break;
                        }
                    }
                }
            }
            if key.is_none()
                && let Some((spec_base, sig)) = self.scope_prefix_spec(cls_part)
            {
                let spec = (spec_base.clone(), sig);
                key = self.static_prop_key_spec(&spec_base, prop, Some(&spec));
            }
            if let Some(k) = key {
                let (w, s) = self.static_cell_width(&k, prop).unwrap_or((32, false));
                return Some((k, w.max(1), s));
            }
            base = cls_part;
        }
        None
    }

    pub(super) fn ensure_static_proxy_id(
        &mut self,
        key: &str,
        width: u32,
        is_signed: bool,
    ) -> (usize, bool) {
        let proxy = format!("{}{}", STATIC_PROXY_PREFIX, key);
        if let Some(&id) = self.signal_name_to_id.get(proxy.as_str()) {
            return (id, false);
        }
        let id = self.signal_table.len();
        let arc_name: Arc<str> = Arc::from(proxy.as_str());
        self.signal_name_to_id.insert(arc_name.clone(), id);
        self.id_to_name.push(arc_name);
        let init_val = self
            .class_statics
            .get(key)
            .cloned()
            .unwrap_or_else(|| Value::new(width));
        self.signal_has_xz
            .push(u8::from(init_val.raw_bits().1 != 0));
        self.signal_table.push(init_val);
        self.signal_widths.push(width);
        self.signal_signed.push(is_signed);
        self.signal_real.push(false);
        self.signal_two_state.push(false);
        self.signal_is_string.push(false);
        self.signal_gate_driven.push(false);
        self.dirty_signals.push(false);
        if !self.sdf_delays.is_empty() {
            self.sdf_delays.push(0);
        }
        (id, true)
    }

    /// Issue #1871 (P2.2): fuse the per-bit vector net-delay stages that
    /// §28.16 lowering elaborates into one [`CombItem::NetDelay`] node.
    /// `net_drivers.rs` emits, for a `wire [W-1:0] #(r,f) bus;` net:
    ///   - W `assign bus$netbit{i} = bus$netdrv >> i;` delayed 1-bit stages
    ///     (each compiled to an AST-interpreted `CombItem::ContAssign`), and
    ///   - one plain `assign bus = {…, bus$netbit{1}, bus$netbit{0}};` concat.
    /// Every toggle of `bus$netdrv` therefore dispatches all W AST stages.
    /// This pass rewrites the W stages into a single `NetDelay` entry that
    /// evals the bits together and schedules changed ones through the SAME
    /// scheduling senders the stages used (per-bit rise/fall/off and pulse
    /// filtering preserved by construction). The concat entry is untouched.
    /// Recognition is strict: exact `bus$netbit<i>` lhs names covering every
    /// bit of `bus`, `bus$netdrv >> i` shifts, and identical delay triplets —
    /// so user code that does not match stays on the unchanged per-bit path.
    pub(super) fn fuse_vector_net_delays(&mut self, entries: &mut Vec<CombEntry>) {
        struct Stage {
            idx: usize,
            bit: u32,
            net_id: usize,
            rise: u64,
            fall: Option<u64>,
            off: Option<u64>,
        }
        let mut drv_stages: std::collections::HashMap<usize, Vec<Stage>> =
            std::collections::HashMap::new();
        for (idx, entry) in entries.iter().enumerate() {
            let CombItem::ContAssign {
                lhs,
                rhs,
                delay,
                delay_target,
                delay_exprs,
                ..
            } = &entry.item
            else {
                continue;
            };
            if delay_target.is_some() || delay_exprs.is_some() {
                continue; // not a plain integer-delay stage
            }
            // lhs must be a bare single-segment `id` of form `net$netbit<bit>`.
            let ExprKind::Ident(h) = &lhs.kind else {
                continue;
            };
            if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
                continue;
            }
            let name = h.path[0].name.name.as_str();
            let Some((net, bit)) = Self::split_netbit(name) else {
                continue;
            };
            // rhs must be `net$netdrv >> bit`.
            let ExprKind::Binary {
                op: BinaryOp::ShiftRight,
                left,
                right,
            } = &rhs.kind
            else {
                continue;
            };
            let ExprKind::Ident(lh) = &left.kind else {
                continue;
            };
            if lh.root.is_some() || lh.path.len() != 1 || !lh.path[0].selects.is_empty() {
                continue;
            }
            let lname = lh.path[0].name.name.as_str();
            if lname != &format!("{net}$netdrv") {
                continue;
            }
            let Some(rbit) = Self::const_small_int(right) else {
                continue;
            };
            if rbit != bit as i64 {
                continue;
            }
            let Some(&net_id) = self.signal_name_to_id.get(name).or_else(|| {
                entry
                    .cold
                    .scope_hint
                    .as_ref()
                    .and_then(|sc| self.signal_name_to_id.get(&format!("{sc}.{name}")))
            }) else {
                continue;
            };
            let scope = entry.cold.scope_hint.clone();
            let drv_id = self
                .signal_name_to_id
                .get(lname)
                .or_else(|| {
                    scope.as_ref().and_then(|sc| {
                        self.signal_name_to_id.get(&format!("{sc}.{lname}"))
                    })
                })
                .copied();
            let Some(drv_id) = drv_id else {
                continue;
            };
            if drv_id == net_id {
                continue;
            }
            let fall = self.gate_fall_delay_by_id.get(&net_id).copied();
            let off = self.gate_off_delay_by_id.get(&net_id).copied();
            drv_stages.entry(drv_id).or_default().push(Stage {
                idx,
                bit,
                net_id,
                rise: *delay,
                fall,
                off,
            });
        }
        if drv_stages.is_empty() {
            return;
        }
        let drv_ids: Vec<usize> = drv_stages.keys().copied().collect();
        for drv_id in drv_ids {
            let stages = drv_stages.entry(drv_id).or_default();
            if stages.len() < 2 {
                continue; // single-bit nets take the whole-net `$netdrv` path
            }
            // Every bit 0..W of the net must appear exactly once (lsb-first)
            // with one consistent (rise, fall, off) triplet.
            let w = stages.len() as u32;
            let mut by_bit: Vec<Option<Stage>> = (0..w as usize).map(|_| None).collect();
            let mut consistent = true;
            let mut f0 = None;
            let mut o0 = None;
            let mut r0 = None;
            for s in stages.iter() {
                if (s.bit as usize) >= w as usize || by_bit[s.bit as usize].is_some() {
                    consistent = false;
                    break;
                }
                by_bit[s.bit as usize] = Some(Stage {
                    idx: s.idx,
                    bit: s.bit,
                    net_id: s.net_id,
                    rise: s.rise,
                    fall: s.fall,
                    off: s.off,
                });
                match r0 {
                    None => r0 = Some(s.rise),
                    Some(r) if r != s.rise => {
                        consistent = false;
                        break;
                    }
                    _ => {}
                }
                match f0 {
                    None => f0 = s.fall,
                    Some(f) if Some(f) != s.fall => {
                        consistent = false;
                        break;
                    }
                    _ => {}
                }
                match o0 {
                    None => o0 = s.off,
                    Some(o) if Some(o) != s.off => {
                        consistent = false;
                        break;
                    }
                    _ => {}
                }
            }
            if !consistent || by_bit.iter().any(|b| b.is_none()) {
                continue;
            }
            // Fuse: entry[stage0.idx] becomes the NetDelay; the rest Noop.
            let first_idx = stages[0].idx;
            let dst_bits: Vec<usize> = by_bit.iter().map(|s| s.as_ref().unwrap().net_id).collect();
            let mut write_ids = dst_bits.clone();
            write_ids.sort_unstable();
            write_ids.dedup();
            let cold = &mut entries[first_idx].cold;
            cold.write_signal_ids = write_ids.into_iter().map(signal_id_u32).collect();
            cold.read_signal_ids = vec![signal_id_u32(drv_id)];
            entries[first_idx].has_unresolved_reads = false;
            entries[first_idx].item = CombItem::NetDelay {
                src: drv_id,
                dst_bits: dst_bits.into_boxed_slice(),
                rise: r0.unwrap_or(0),
            };
            for s in stages.iter() {
                if s.idx != first_idx {
                    entries[s.idx].item = CombItem::Noop;
                    entries[s.idx].cold.write_signal_ids.clear();
                    entries[s.idx].cold.read_signal_ids.clear();
                    entries[s.idx].has_unresolved_reads = false;
                }
            }
        }
    }

    /// §7.2.1, §7.4, §10.6.2: add to `out` the signals that a continuous
    /// assign writes through selects below a member (`s.e[1]`, `s.e[1].v`,
    /// `a[1].f`, or a concatenation of such parts). `collect_lhs_writes` has
    /// no signal name for them, and a `release` finds no driver to
    /// re-establish without one. The signal is the longest prefix of the
    /// target that names one, in the writer's scope first unless the target
    /// is `$root`-marked (a substituted output-port actual).
    fn add_select_containers(&self, lhs: &Expression, scope: Option<&str>, out: &mut Vec<usize>) {
        if let ExprKind::Concatenation(parts) = &lhs.kind {
            for part in parts {
                self.add_select_containers(part, scope, out);
            }
            return;
        }
        // The selects after the root identifier, outermost first.
        let mut selects = Vec::new();
        let mut cur = lhs;
        let root = loop {
            let inner = match &cur.kind {
                ExprKind::Ident(h) => break h,
                ExprKind::Paren(inner) => {
                    cur = inner;
                    continue;
                }
                ExprKind::MemberAccess(m) => &m.expr,
                ExprKind::Index { expr, .. } => expr,
                ExprKind::RangeSelect(r) => &r.expr,
                _ => return,
            };
            selects.push(cur);
            cur = inner;
        };
        let mut name = Self::flat_ident_name(root, &self.module).into_owned();
        for select in selects.iter().rev() {
            match &select.kind {
                ExprKind::MemberAccess(m) => {
                    name.push('.');
                    name.push_str(&m.member.name);
                }
                ExprKind::Index { index, .. } => {
                    let Some(i) = super::elaborate::const_eval_i64_with_params(
                        index,
                        Some(&self.module.parameters),
                    ) else {
                        break;
                    };
                    name = Self::elem_name(&name, &[i]);
                }
                _ => break,
            }
        }
        if !name.contains('.') {
            return;
        }
        let find = |key: &str, skip: usize| {
            std::iter::once(key.len())
                .chain(key.rmatch_indices(['.', '[']).map(|(end, _)| end))
                .take_while(|&end| end > skip)
                .find_map(|end| self.elem_cell(&key[..end], &[]))
        };
        let id = scope
            .filter(|_| root.root.is_none())
            .and_then(|s| find(&format!("{s}.{name}"), s.len()))
            .or_else(|| find(&name, 0))
            .or_else(|| {
                let top = name.strip_prefix(self.module.name.as_str())?;
                find(top.strip_prefix('.')?, 0)
            });
        // A packed cell has no entry in the per-signal driver tables.
        if let Some(id) = id.filter(|&id| !is_packed_id(id)) {
            out.push(id);
        }
    }

    /// Split a `net$netbit<i>` name into (`net`, `i`).
    fn split_netbit(name: &str) -> Option<(&str, u32)> {
        let marker = "$netbit";
        let pos = name.find(marker)?;
        let digit = &name[pos + marker.len()..];
        if digit.is_empty() || !digit.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let bit: u32 = digit.parse().ok()?;
        let net = &name[..pos];
        if net.is_empty() {
            return None;
        }
        Some((net, bit))
    }

    /// Interpret a small integer constant literal.
    fn const_small_int(e: &Expression) -> Option<i64> {
        match &e.kind {
            ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {  value, ..  } = &**bx_number else { unreachable!() }; value.parse().ok() },
            _ => None,
        }
    }

    /// §4.7, §10.3.3: without `--late-zero-delays`, an explicit zero delay
    /// (`#0`, `#(0, 0)`) is no delay: `ca` updates its target at once.
    pub(super) fn drop_zero_delay(ca: &mut crate::compiler::elaborate::ContinuousAssignment) {
        let falls = [ca.delay_fall(), ca.delay_off(), ca.gate_delay_fall()];
        if late_zero_delays()
            || ca.delay() != 0
            || ca.delay_exprs().is_some()
            || falls.iter().all(Option::is_none)
            || falls.iter().flatten().any(|&d| d != 0)
        {
            return;
        }
        ca.set_delay_fall(None);
        ca.set_delay_off(None);
        ca.set_gate_delay_fall(None);
    }

    pub(super) fn build_comb_entries(&mut self) {
        // Entry indices are about to change — drop stale two-state bodies.
        self.ts_comb.clear();
        self.packed_array_copy_values.clear();
        if self.try_load_prepared_comb_cache() {
            return;
        }
        let mut entries = Vec::new();
        let mut dynamic_static_proxy_added = false;

        // Continuous assigns: drain by-value so that the per-CA AST
        // (lhs + rhs Expression trees) is freed as each entry is processed
        // — peak memory tracks bytecode size, not the full Vec of source
        // ASTs. Chains the eager-elab module.continuous_assigns with the
        // lazy-prefix pending_cont_assign vec; pending entries are
        // materialized one at a time inside the iterator.
        //
        // Measured on c910: serialized continuous_assigns is ~394 MB
        // (501 K entries with hierarchical-name expressions). In-memory
        // (with allocator overhead + Box<Expression> per node) is roughly
        // 4 GB. Streaming drain releases per-CA allocations as we iterate.
        let cas = std::mem::take(&mut self.module.continuous_assigns);
        let pending_ca = std::mem::take(&mut self.module.pending_cont_assign);
        // §20.14 (#1839): retain flattened per-net continuous driver ASTs only
        // when the design actually invokes `$countdrivers`.
        let record_net_drivers = self.design_uses_countdrivers();
        // Hoisted out of the loop to reuse capacity across iterations.
        // Avoids ~2 × N HashMap allocs/drops where N = cont_assign count
        // (63K on c906, 501K on c910). Clear() preserves the bucket array.
        let mut reads: HashSet<String> = HashSet::default();
        let mut writes: HashSet<String> = HashSet::default();
        let mut t0_effects = super::time0_effects::Time0Effects::default();
        let mut ca_compile_fail: HashMap<&'static str, usize> = HashMap::default();
        let mut ca_compile_fail_samples = 0usize;
        let cont_loop_t0 = std::time::Instant::now();
        // Read once, not per assign (a `getenv` scan per assign is
        // measurable at 150k assigns).
        let dump_ca_reads = std::env::var_os("XEZIM_DUMP_CA_READS").is_some();
        let dump_unresolved = std::env::var_os("XEZIM_DUMP_UNRESOLVED").is_some();
        // Reusable per-CA expansion buffers: borrowing `self.module` tables
        // directly before each inner loop avoids cloning `port_aliases`,
        // `parameters`, and unpacked-array maps (hundreds of MB on large
        // fabrics) and eliminates 2x `vec![ca]` heap allocs per assign.
        let mut expanded_parts: Vec<crate::compiler::elaborate::FullContinuousAssignment> =
            Vec::new();
        let mut expanded_cas: Vec<crate::compiler::elaborate::FullContinuousAssignment> =
            Vec::new();
        let mut raw_iter = cas
            .into_iter()
            .map(Ok)
            .chain(pending_ca.into_iter().map(Err));
        let mut ready_cas: std::collections::VecDeque<
            crate::compiler::elaborate::FullContinuousAssignment,
        > = std::collections::VecDeque::new();
        let mut flush_queue: std::collections::VecDeque<
            crate::compiler::elaborate::FullContinuousAssignment,
        > = std::collections::VecDeque::new();
        let mut pending_run: Vec<(
            crate::compiler::elaborate::FullContinuousAssignment,
            usize,
            String,
            String,
        )> = Vec::new();
        let mut eof = false;
        loop {
            let mut single_ca = flush_queue.pop_front();
            let mut coalesced = None;
            if single_ca.is_none() {
                while ready_cas.is_empty() && !eof {
                    let Some(raw_ca) = raw_iter.next() else {
                        eof = true;
                        break;
                    };
                    let mut raw_ca = match raw_ca {
                        Ok(c) => c,
                        Err(p) => {
                            let mut ca = p.materialize(&self.module.parameters);
                            if !self.preserve_sdf_wiring {
                                Self::drop_zero_delay(&mut ca);
                            }
                            ca
                        }
                    };
            expanded_parts.clear();
            if let crate::compiler::elaborate::ContinuousAssignment::PlainLink { lhs, .. } = &raw_ca
                && !self.module.unpacked_decl_dims.contains_key(lhs.as_str())
                && !self.has_array_entry(lhs.as_str())
                && !self.module.arrays_2d.contains_key(lhs.as_str())
            {
                expanded_parts.push(raw_ca.into_full());
            } else {
                // §10.6.2 / §10.10: expand whole-array / row / slice / pattern /
                // concat unpacked-array assigns using borrowed module tables.
                raw_ca.make_full_mut();
                let is_bulk_candidate = if let Some(f) = raw_ca.as_full()
                    && !f.rhs_parent_scoped
                    && f.delay == 0
                    && f.delay_fall().is_none()
                    && f.delay_off().is_none()
                    && f.delay_exprs().is_none()
                    && self.module.is_bulk_array_copy_candidate(&raw_ca)
                {
                    let bulk_scope = self.infer_contassign_scope_hint(&f.lhs, &f.rhs);
                    self.try_build_bulk_array_copy(&f.lhs, &f.rhs, bulk_scope.as_deref())
                        .is_some()
                } else {
                    false
                };
                let expanded = if is_bulk_candidate {
                    None
                } else {
                    let f = raw_ca.as_full().expect("promoted to Full above");
                    let m = &self.module;
                    m.whole_array_driver_parts(&f.lhs, &f.rhs, f.delay, &m.unpacked_decl_dims)
                        .or_else(|| {
                            crate::compiler::elaborate::whole_array_row_assign_parts(
                                &f.lhs,
                                &f.rhs,
                                f.delay,
                                &m.arrays,
                                &m.arrays_2d,
                                &m.parameters,
                                Some(&m.descending_arrays),
                                Some(&m.unpacked_decl_dims),
                            )
                        })
                        .or_else(|| {
                            crate::compiler::elaborate::slice_array_assign_parts(
                                &f.lhs,
                                &f.rhs,
                                f.delay,
                                &m.arrays,
                                Some(&m.descending_arrays),
                                Some(&m.unpacked_decl_dims),
                                &m.parameters,
                            )
                        })
                        .or_else(|| {
                            Self::row_pattern_assign_parts(
                                m,
                                &raw_ca,
                                &m.unpacked_decl_dims,
                                &m.parameters,
                            )
                        })
                        .or_else(|| {
                            m.with_unpacked_array_tables(|tables| {
                                crate::compiler::elaborate::concat_array_assign_parts(
                                    &f.lhs, &f.rhs, f.delay, tables,
                                )
                            })
                        })
                };
                match expanded {
                    Some(parts) => {
                        for mut part in parts {
                            part.inherit_driver_metadata(&raw_ca);
                            expanded_parts.push(part.into_full());
                        }
                    }
                    None => expanded_parts.push(raw_ca.into_full()),
                }
            }
            expanded_cas.clear();
            for ca in expanded_parts.drain(..) {
                // §23.9/§6.10: a HIERARCHICAL continuous assign can target a
                // sub-instance INPUT PORT (`assign uut.mid.core.i_clk = tb_clk;`
                // with the port chain above unconnected). Fan the drive out to
                // EVERY name in the alias chain so all of them stay coherent.
                let chain: Option<Vec<String>> = match &ca.lhs.kind {
                    ExprKind::Ident(h)
                        if h.path.len() > 1 && h.path.iter().all(|s| s.selects.is_empty()) =>
                    {
                        let flat = Self::resolve_hier_name_static(h, &self.module);
                        if flat.contains('.') && self.module.port_aliases.contains_key(&flat) {
                            let w0 = self.module.signals.get(&flat).map(|sig| sig.width);
                            let mut names = vec![flat.clone()];
                            let mut cur = flat;
                            for _ in 0..64 {
                                let Some(p) = self.module.port_aliases.get(&cur) else {
                                    break;
                                };
                                if self.module.signals.get(p.as_str()).map(|sig| sig.width) != w0
                                    || names.iter().any(|n| n == p)
                                {
                                    break;
                                }
                                names.push(p.to_string());
                                cur = p.to_string();
                            }
                            (names.len() > 1).then_some(names)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                match chain {
                    None => expanded_cas.push(ca),
                    Some(names) => {
                        for n in names {
                            let mut c = ca.clone();
                            c.lhs = Expression::new(
                                ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                                    root: None,
                                    module_scoped: false,
                                    path: vec![crate::ast::expr::HierPathSegment {
                                        name: crate::ast::Identifier {
                                            name: n,
                                            span: crate::ast::Span::dummy(),
                                        },
                                        selects: Vec::new(),
                                        scoped: false,
                                    }],
                                    span: crate::ast::Span::dummy(),
                                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                                    bound: crate::ast::binding::Bound::UNSET,
                                })),
                                ca.lhs.span,
                            );
                            expanded_cas.push(c);
                        }
                    }
                }
            }
            // Normalize `n.V` member targets and indexed paths up front so
            // multi-leaf struct driver coalescing sees canonical leaf idents.
            for ca in &mut expanded_cas {
                if let ExprKind::MemberAccess(bx_member_access8) = &ca.lhs.kind
                    && let ExprKind::Ident(h) = &bx_member_access8.expr.kind
                    && h.root.is_none()
                    && h.path.iter().all(|s| s.selects.is_empty())
                {let (_base, member) = (&bx_member_access8.expr, &bx_member_access8.member);
                    let leaf = format!(
                        "{}.{}",
                        h.path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("."),
                        member.name
                    );
                    if self.signal_name_to_id.contains_key(leaf.as_str()) {
                        let span = ca.lhs.span;
                        ca.lhs = Expression::new(
                            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                                root: None,
                                module_scoped: false,
                                path: vec![crate::ast::expr::HierPathSegment {
                                    name: crate::ast::Identifier { name: leaf, span },
                                    selects: Vec::new(),
                                    scoped: false,
                                }],
                                span,
                                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                cached_resolved_name: crate::ast::cache::NameCache::new(),
                                bound: crate::ast::binding::Bound::UNSET,
                            })),
                            span,
                        );
                    }
                }
                if let Some(folded) = self.fold_indexed_hier_path(&ca.lhs) {
                    ca.lhs = folded;
                }
                if self.has_indexed_scopes() {
                    self.fold_indexed_scope_reads(&mut ca.rhs);
                }
            }
                    ready_cas.extend(expanded_cas.drain(..));
                }
                if let Some(ca) = ready_cas.pop_front() {
                    if self.code_cov.is_none()
                        && let Some((idk, basek, callk, memk)) =
                            self.coalesce_struct_call_leaf(&ca)
                    {
                        if pending_run.is_empty() {
                            pending_run.push((ca, idk, basek, memk));
                            continue;
                        }
                        let (ca0, _, base0, _) = &pending_run[0];
                        let mut call0 = &ca0.rhs;
                        while let ExprKind::MemberAccess(bx_member_access9) = &call0.kind {let expr = &bx_member_access9.expr;
                            call0 = expr;
                        }
                        if basek == *base0
                            && ca.rhs_parent_scoped == ca0.rhs_parent_scoped
                            && Self::exprs_structurally_eq(call0, callk)
                            && !pending_run
                                .iter()
                                .any(|(_, id, _, m)| *id == idk || m == &memk)
                        {
                            pending_run.push((ca, idk, basek, memk));
                            continue;
                        }
                        ready_cas.push_front(ca);
                    } else if pending_run.is_empty() {
                        single_ca = Some(ca);
                    } else {
                        ready_cas.push_front(ca);
                    }
                }
                if single_ca.is_none() {
                    if pending_run.is_empty() {
                        break;
                    }
                    if pending_run.len() >= 2 {
                        if let Some(built) = self.try_coalesce_struct_call_run(
                            &pending_run,
                            &mut reads,
                            &mut writes,
                            &mut t0_effects,
                        ) {
                            pending_run.clear();
                            coalesced = Some(built);
                        } else {
                            flush_queue.extend(pending_run.drain(..).map(|(c, ..)| c));
                            continue;
                        }
                    } else {
                        single_ca = Some(pending_run.pop().unwrap().0);
                    }
                }
            }
                let mut late_update = false;
                let (
                    item,
                    wids,
                    rooted_reads,
                    scope_hint,
                    lhs_is_absolute,
                    ca_span,
                    ca_time0_effects,
                    cov_counter,
                    rhs_parent_scoped,
                    origin_scope_preset,
                    frame_local_reads,
                ) = if let Some((
                    item,
                    wids,
                    rooted_reads,
                    scope_hint,
                    ca_span,
                    ca_time0_effects,
                    origin_scope_preset,
                    frame_local_reads,
                    parent_scoped,
                )) = coalesced
                {
                    (
                        item,
                        wids,
                        rooted_reads,
                        scope_hint,
                        false,
                        ca_span,
                        ca_time0_effects,
                        None,
                        parent_scoped,
                        origin_scope_preset,
                        frame_local_reads,
                    )
                } else {
                    let Some(mut ca) = single_ca else {
                        unreachable!("single_ca is always populated when coalesced is None");
                    };
            let rhs_parent_scoped = ca.rhs_parent_scoped;
            let origin_scope_preset = ca
                .extras
                .as_ref()
                .and_then(|e| e.origin.as_ref())
                .map(|(_, s)| Arc::clone(s));
            // Annex E: the delay mode of a `delay_mode_*` directive applies
            // in the instance that holds the assignment (a run-time option
            // overrides it, so the two never both apply).
            let ca_mode = match origin_scope_preset.as_deref() {
                Some(scope) => self.directive_delay_mode(scope),
                None => Self::base_ident_name(&ca.lhs)
                    .map_or(0, |name| self.directive_delay_mode(&name)),
            };
            let ca_mode = if ca_mode != 0 { ca_mode } else { delay_mode() };
            let apply_delay_mode = |d| {
                apply_delay_mode(super::delay_mode_directives::mode_delay(ca_mode, d))
            };
            if ca_mode != 0 {
                ca.delay = apply_delay_mode(ca.delay);
                if ca_mode == 1 {
                    ca.set_delay_fall(None);
                    ca.set_delay_off(None);
                    ca.set_delay_exprs(None);
                } else {
                    ca.set_delay_fall(ca.delay_fall().map(apply_delay_mode));
                    ca.set_delay_off(ca.delay_off().map(apply_delay_mode));
                }
            }
            let explicit_delay = ca.delay;
            // §10.3.3, §4.9.1: a delay of zero the source gives (`#0`, a
            // parameter that is 0, `#(0, 0)`) is not the absence of one:
            // elaboration keeps it as a zero fall delay beside the zero rise
            // delay, and its update commits late in the Active region.
            // `+delay_mode_zero` or its directive (Annex E.7) drops every delay,
            // this one included, and without `--late-zero-delays` it is no delay
            // (`drop_zero_delay`).
            let late = late_zero_delays();
            let zero_delay = late
                && ca_mode != 1
                && explicit_delay == 0
                && ca.delay_exprs().is_none()
                && (ca.delay_fall() == Some(0) || ca.gate_delay_fall() == Some(0))
                && ca.delay_off().is_none_or(|t| t == 0);
            late_update = zero_delay;
            let given = |d: Option<u64>| d.is_some_and(|d| late || d > 0);
            let hdl_delay = ca_mode != 1
                && (explicit_delay > 0
                    || ca.delay_exprs().is_some()
                    || given(ca.delay_fall())
                    || given(ca.delay_off())
                    || given(ca.gate_delay_fall()));
            // Captured before `ca.lhs` may be moved into the CombItem below.
            let ca_span = ca.lhs.span;
            // §10.3.2, §4.9.1: an assignment whose evaluation is observable
            // waits for the time-0 start batch (see `time0_effects`).
            let ca_time0_effects = {
                let frame = super::time0_effects::T0Frame::expr();
                self.t0_expr_has_effects(&ca.rhs, None, &frame, &mut t0_effects)
                    || self.t0_expr_has_effects(&ca.lhs, None, &frame, &mut t0_effects)
            };
            // Statement coverage counts this assignment's evaluations: keep it
            // on a form that runs a counter (compiled, or interpreted).
            let cov_counter = if self.code_cov.is_some() {
                Self::cov_contassign(
                    &self.module,
                    &mut self.code_cov,
                    &mut self.code_cov_hits,
                    &mut ca,
                )
            } else {
                None
            };
            // §21.7.2.1 `var_type`: an object whose only driver is continuous is
            // a `wire` in a dump (see `cont_driven`). Recorded here — this is the
            // last point at which the continuous assigns still exist as ASTs.
            // Only a WHOLE-name LHS counts: `assign a[3] = …` leaves the rest of
            // `a` to other drivers, so the object is not purely continuous.
            if let ExprKind::Ident(lhs_hier) = &ca.lhs.kind {
                if lhs_hier.path.iter().all(|s| s.selects.is_empty()) {
                    let n = Self::resolve_hier_name_static(lhs_hier, &self.module);
                    // A collapsed identity connect is a dropped self-copy, not
                    // a driver of the shared id — the PARENT keeps its own kind.
                    if !self.collapsed_port_children.contains(n.as_str()) {
                        if let Some(&id) = self.signal_name_to_id.get(n.as_str()) {
                            self.cont_driven.insert(id);
                        }
                    }
                }
            }
            // A whole-name identity assign (`assign dst = src`, the shape of
            // every port connect) resolves both ids up front: when a collapsed
            // identity port net made it a self-copy (see
            // `collapse_identity_port_nets`) it is dropped here, before any of
            // the read/write/scope analysis below, none of which it needs.
            let ident_copy_ids: Option<(usize, usize)> =
                if explicit_delay == 0 && cov_counter.is_none() {
                    if let (ExprKind::Ident(lhs_hier), ExprKind::Ident(rhs_hier)) =
                        (&ca.lhs.kind, &ca.rhs.kind)
                    {
                        let dst_name = Self::resolve_hier_name_static(lhs_hier, &self.module);
                        let src_name = Self::resolve_hier_name_static(rhs_hier, &self.module);
                        let is_arr = |n: &str| {
                            self.array_first_id.contains_key(n)
                                || self.array_nd_first_id.contains_key(n)
                        };
                        if is_arr(dst_name.as_str()) || is_arr(src_name.as_str()) {
                            None
                        } else {
                            match (
                                self.signal_name_to_id.get(dst_name.as_str()),
                                self.signal_name_to_id.get(src_name.as_str()),
                            ) {
                                (Some(&dst_id), Some(&src_id)) => Some((dst_id, src_id)),
                                _ => None,
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
            if ident_copy_ids.is_some_and(|(dst_id, src_id)| dst_id == src_id) {
                continue;
            }
            if !ca.rhs_parent_scoped
                && explicit_delay == 0
                && !zero_delay
                && ca.delay_fall().is_none()
                && ca.delay_off().is_none()
                && ca.delay_exprs().is_none()
                && cov_counter.is_none()
                && !ca_time0_effects
                && Self::bulk_array_copy_shape(&ca.lhs, &ca.rhs)
            {
                let bulk_scope = self.infer_contassign_scope_hint(&ca.lhs, &ca.rhs);
                if let Some((runs, mut rids, mut wids)) =
                    self.try_build_bulk_array_copy(&ca.lhs, &ca.rhs, bulk_scope.as_deref())
                {
                    if runs.is_empty() {
                        continue;
                    }
                    for &d in &wids {
                        self.cont_driven.insert(d);
                    }
                    rids.shrink_to_fit();
                    wids.shrink_to_fit();
                    entries.push(CombEntry {
                        item: CombItem::BulkArrayCopy {
                            runs: runs.into_boxed_slice(),
                        },
                        cold: Box::new(CombEntryCold {
                            rhs_time_scope: None,
                            scope_hint: bulk_scope,
                            read_signal_ids: rids.into_iter().map(signal_id_u32).collect(),
                            write_signal_ids: wids.into_iter().map(signal_id_u32).collect(),
                            span: ca_span,
                            cov: None,
                            time0_effects: false,
                            alias_t0_reads: None,
                            time0_const_port_reads: None,
                            read_packed_segs: Vec::new(),
                            read_sig_ranges: Vec::new(),
                            always_pid: None,
                            self_latch: None,
                        }),
                        has_unresolved_reads: false,
                        defer_at_time0: false,
                    });
                    continue;
                }
            }
            // So is an element connect of an unpacked-array port collapsed
            // onto its actual (see `collapse_array_port_nets`).
            if ca.rhs_parent_scoped
                && explicit_delay == 0
                && cov_counter.is_none()
                && matches!(ca.lhs.kind, ExprKind::Index { .. })
            {
                let cell = |e: &Expression| {
                    let (base, idx) = Self::const_elem_ref(e, &self.module)?;
                    self.elem_cell(&base, &idx)
                };
                if let (Some(dst), Some(src)) = (cell(&ca.lhs), cell(&ca.rhs)) {
                    if dst == src {
                        continue;
                    }
                }
            }
            reads.clear();
            writes.clear();
            let frame_local_reads = Self::with_frame_local_reads(|| {
                Self::collect_expr_reads(&ca.rhs, &self.module, &mut reads)
            });
            // Lower a constant sequence of member selects once, using the
            // same declared dimensions and bit offsets as procedural writes.
            let inner = match &ca.lhs.kind {
                ExprKind::Index { expr, .. } => Some(expr),
                ExprKind::RangeSelect(r) => Some(&r.expr),
                _ => None,
            };
            if inner.is_some_and(|e| matches!(e.kind, ExprKind::Index { .. } | ExprKind::RangeSelect(_)))
                && Self::select_indices_all(&ca.lhs, |e| matches!(e.kind, ExprKind::Number(_)))
                && let Some(Some(bits)) = self.packed_member_select_bits(&ca.lhs)
                && bits.skip == 0 && bits.width == bits.value_width && bits.width > 0
            {
                let span = ca.lhs.span;
                let base = Self::flat_name_ident(self.name_for_id(bits.id).to_string(), span);
                ca.lhs = Expression::new(ExprKind::RangeSelect(Box::new(crate::ast::expr::RangeSelectData {
                    expr: Box::new(base),
                    kind: crate::ast::expr::RangeKind::Constant,
                    left: Box::new(Self::int_literal_expr((bits.lo + bits.width - 1) as i64, span)),
                    right: Box::new(Self::int_literal_expr(bits.lo as i64, span)),
                })), span);
            }
            Self::collect_lhs_writes(&ca.lhs, &self.module, &mut writes);
            // Substituted port actuals whose bare name collides with a child
            // declaration arrive ROOT-marked (core rewrite_expr_impl, issue
            // #128: `.v_node(out_val)` into a module with its own `out_val`).
            // `collect_expr_reads` flattens the root away, so gather the
            // rooted names separately: such a read resolves ABSOLUTELY, and
            // the scope-candidate machinery below must not requalify it back
            // into the child — that self-loop (dep AND eval on `b0.out_val`)
            // silently severed the parent feedback path.
            let mut rooted_reads: HashSet<String> = HashSet::default();
            Self::collect_rooted_ident_names(&ca.rhs, &mut rooted_reads);
            // A bare LHS that IS a registered top-level signal resolves
            // absolutely — force no scope hint (both inferences would
            // otherwise scope a multi-driven net's folded
            // `b = $__wres(u1.b, u2.b)` into one INSTANCE, writing u2.b
            // instead of b and leaving the net z forever).
            // The base ident of the LHS, looking through ONE select layer —
            // `t[1:0] = …` and `t[i] = …` anchor on `t` just as `t = …` does.
            let lhs_base_hier: Option<&crate::ast::expr::HierarchicalIdentifier> =
                match &ca.lhs.kind {
                    ExprKind::Ident(h) => Some(h),
                    ExprKind::Index { expr: b, .. } => {
                        match &b.kind {
                            ExprKind::Ident(h) => Some(h),
                            _ => None,
                        }
                     },
            ExprKind::RangeSelect(bx_range_select4) => {let b = &bx_range_select4.expr;
                        match &b.kind {
                            ExprKind::Ident(h) => Some(h),
                            _ => None,
                        }
                     }
                    _ => None,
                };
            // Applies to select-form LHS too: a port hop whose actual shares
            // the SUBMODULE PORT's name (`.t(t[1:0])` in the testbench, tb
            // signal also `t`) built `t[1:0] = u_t.t` with scope hint `u_t`,
            // so the write resolved scope-first to `u_t.t` — a self-assign —
            // and the testbench signal stayed X forever.
            let lhs_is_absolute = lhs_base_hier.is_some_and(|h| {
                h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !h.path[0].name.name.contains('.')
                    && self
                        .signal_name_to_id
                        .contains_key(h.path[0].name.name.as_str())
            });
            let scope_hint = if lhs_is_absolute || ca.rhs_parent_scoped {
                // A port-connection assign's RHS names live in the PARENT
                // scope by construction (§23.3.3) — the child hint turned
                // `.d(d ^ 1)` with a same-named parent net into the
                // self-loop `u1.d = u1.d ^ 1` (x forever).
                None
            } else {
                self.infer_contassign_scope_hint(&ca.lhs, &ca.rhs)
                    .or_else(|| self.infer_scope_from_rw_sets(&writes, &reads))
            };
            // Detect identity assigns: assign dst = src (simple signal-to-signal copy)
            let direct_copy = if let Some((dst_id, src_id)) = ident_copy_ids.filter(|_| !zero_delay) {
                let width = self.signal_widths[dst_id];
                let delay = self.sdf_delays.get(dst_id).copied().unwrap_or(0);
                // A raw-bit copy cannot carry a REAL across a type change:
                // `assign r = n;` where `r` is a real variable and `n` a net
                // whose value is held as an integer would copy the integer
                // bit pattern into the real's float storage. The typed path
                // (compiled / AST cont-assign) does the conversion the LRM
                // asks for, so a copy BETWEEN a real and a non-real keeps
                // that path. A copy between two reals (or two non-reals)
                // carries the same representation on both sides and stays
                // on the fast path.
                let dst_real = self.signal_real.get(dst_id).copied().unwrap_or(false);
                let src_real = self.signal_real.get(src_id).copied().unwrap_or(false);
                if dst_real != src_real
                    || (dst_real && self.shortreal_signals.contains(&dst_id)
                        && !self.shortreal_signals.contains(&src_id))
                {
                    None
                } else if width == self.signal_widths[src_id] {
                    if width <= 64 && delay == 0 {
                        Some(CombItem::FastDirectCopy { dst_id, src_id })
                    } else if self
                        .module_paths
                        .as_ref()
                        .is_some_and(|mp| mp.is_path_net(dst_id))
                    {
                        // §30.4 path-delayed output: the general
                        // cont-assign path cancels a pending update
                        // when the source reverts (§28.16 pulse
                        // rejection); DirectCopy does not.
                        None
                    } else {
                        Some(CombItem::DirectCopy {
                            dst_id,
                            src_id,
                            width,
                        })
                    }
                } else if delay == 0 {
                    // Width-mismatched bare ident copy (e.g. a wider
                    // parent net driving a narrower input port).
                    // Resolve both ids statically here instead of
                    // falling through to the bytecode compiler, whose
                    // scope_hint can mis-resolve a parent-scope RHS to a
                    // same-named local port signal (self-assign -> X).
                    // DirectCopy resizes the source to `width` (the
                    // destination width). (pr2224949)
                    Some(CombItem::DirectCopy {
                        dst_id,
                        src_id,
                        width,
                    })
                } else {
                    None
                }
            } else {
                None
            };

            // Resolve write targets, retrying with scope_hint for bare names,
            // and expanding whole unpacked-array targets (e.g. `assign arr = f()`,
            // #1834) to their element signal IDs so downstream readers of
            // `arr[i]` and scope-hint recovery see the driven cells.
            let mut wids: Vec<usize> = Vec::new();
            for w in &writes {
                if let Some(&id) = self.signal_name_to_id.get(w.as_str()) {
                    wids.push(id);
                    continue;
                }
                if let Some(scope) = &scope_hint {
                    let qualified = format!("{}.{}", scope, w);
                    if let Some(&id) = self.signal_name_to_id.get(qualified.as_str()) {
                        wids.push(id);
                        continue;
                    }
                }
                let top_prefix = format!("{}.", self.module.name);
                if let Some(Some(ids)) =
                    self.whole_array_read_ids(w, &[scope_hint.as_deref()], &top_prefix)
                {
                    Self::extend_new_ids(&mut wids, ids);
                }
            }
            if record_net_drivers && !wids.is_empty() {
                let bit_sel = match &ca.lhs.kind {
                    ExprKind::Index { index, .. } => {
                        super::elaborate::const_eval_i64_with_params(
                            index,
                            Some(&self.module.parameters),
                        )
                    }
                    _ => None,
                };
                let mut flat_drivers = Vec::new();
                Self::collect_wres_driver_exprs(&ca.rhs, &mut flat_drivers);
                // Each folded net has its own ordered list of origins. Source
                // offsets alone repeat across instances and source files.
                let mut origins = std::collections::HashMap::new();
                if ca.origin().is_none() && writes.len() == 1
                    && let Some(drivers) = writes.iter().next()
                        .and_then(|name| self.module.resolved_driver_scopes.get(name.as_str()))
                {
                    for (start, end, scope) in drivers.iter().rev() {
                        origins.entry((*start, *end)).or_insert_with(Vec::new).push(scope);
                    }
                }
                for d in flat_drivers {
                    let origin = ca.origin().map(|(_, scope)| scope.clone()).or_else(|| {
                        origins.get_mut(&(d.span.start, d.span.end))?.pop().cloned()
                    });
                    for &wid in &wids {
                        self.net_driver_exprs.entry(wid).or_default()
                            .push((d.clone(), bit_sel, origin.clone()));
                    }
                }
            }

            // An unpacked array element is its own net. Use its cell
            // name for the delayed write, so it cannot be mistaken for a
            // packed bit-select of the (nonexistent) array-wide net.
            if (explicit_delay > 0 || zero_delay || ca.delay_fall().is_some()
                || ca.delay_off().is_some() || ca.delay_exprs().is_some())
                && let Some((base, indices)) = Self::const_elem_ref(&ca.lhs, &self.module)
            {
                let cell = scope_hint.as_ref().and_then(|scope| {
                    let scoped = format!("{scope}.{base}");
                    self.elem_cell(&scoped, &indices)
                }).or_else(|| self.elem_cell(&base, &indices));
                if let Some(id) = cell.filter(|&id| !is_packed_id(id)) {
                    // §6.6.1: a delayed write to an unpacked element is still
                    // a continuous driver of a net. Before the delay first
                    // resolves the element reads UNKNOWN, not z (see
                    // initialize_continuously_driven_nets) — record the cell
                    // here, after the whole-name check above already skipped
                    // the `Index` LHS, so the x-window covers the element.
                    self.cont_driven.insert(id);
                    let span = ca.lhs.span;
                    ca.lhs = super::property_initialization::prop_ident_expr(self.name_for_id(id));
                    ca.lhs.span = span;
                }
            }
            // For bare-identifier LHS, compile the RHS and use BlockingAssign
            // (whole-signal write). For BitSelect/PartSelect/Concat LHS, use
            // compile_cont_assign_lhs which routes through compile_blocking_target
            // so only the addressed sub-range is updated — essential for yosys
            // gate-level netlists whose per-bit assigns `assign d[0] = expr;`
            // would otherwise clobber the whole vector wire.
            let lhs_is_bare_ident = matches!(ca.lhs.kind, ExprKind::Ident(_));
            // A packed-struct member LHS (`assign s.m0 = …`) parses as a 2+-
            // segment `Ident` whose base names a container with a registered
            // field layout (after submodule inlining the scope is baked into
            // the first segment, e.g. `Ident(["d1.s", "m0"])`). It resolves to
            // no leaf signal, so `wids` is empty and it would fall to the AST
            // interpreter — where its read dependency mis-resolves bare-first
            // to the wrong (top-scope) input and never re-triggers when the
            // real scoped input changes. Detect it here so it is routed through
            // the bytecode sub-range path (which splices into the container),
            // and record the container id as the write target so downstream
            // readers re-fire when the member changes.
            let struct_member_base_id: Option<usize> = if let ExprKind::Ident(h) = &ca.lhs.kind {
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) {
                    // §7.2.1: the member may sit any number of levels down
                    // (`assign s.r.resp = …`). The layout records a nested
                    // member under its dotted path, so try every split point,
                    // longest container first, as `packed_leaf_of_hier` does.
                    // Splitting only at the last dot left a nested target with
                    // no container, and the interpreted write then fell back
                    // to the leaf name and drove a same-named signal of the
                    // top module instead.
                    let full: String = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    let container_id = |base: &str, member: &str| -> Option<usize> {
                        let scoped = scope_hint.as_ref().map(|sc| format!("{}.{}", sc, base));
                        let has_field = self
                            .packed_struct_layouts
                            .get(base)
                            .or_else(|| {
                                scoped
                                    .as_ref()
                                    .and_then(|s| self.packed_struct_layouts.get(s))
                            })
                            .is_some_and(|l| l.get(member).is_some());
                        if !has_field {
                            return None;
                        }
                        self.signal_name_to_id.get(base).copied().or_else(|| {
                            scoped
                                .as_ref()
                                .and_then(|s| self.signal_name_to_id.get(s.as_str()).copied())
                        })
                    };
                    full.rmatch_indices('.')
                        .find_map(|(dot, _)| container_id(&full[..dot], &full[dot + 1..]))
                } else {
                    None
                }
            } else {
                None
            };
            // Ensure the container is in the write set so the settle DAG links
            // this entry to downstream readers of the whole struct.
            let wids: Vec<usize> = if let Some(bid) = struct_member_base_id {
                if wids.contains(&bid) {
                    wids
                } else {
                    let mut w = wids;
                    w.push(bid);
                    w
                }
            } else {
                wids
            };
            // Kept apart from `wids` until the item is built: a fall or
            // turn-off delay recorded there for a container would reach the
            // other drivers of its bits.
            let mut containers = Vec::new();
            if !lhs_is_bare_ident
                && (wids.is_empty() || matches!(ca.lhs.kind, ExprKind::Concatenation(_)))
            {
                self.add_select_containers(&ca.lhs, scope_hint.as_deref(), &mut containers);
            }
            // §28.16: primitive fall delays have already had the structural
            // delay-mode override applied. Keep that value when recording the
            // assignment's per-driver transition delays below.
            if ca.gate_delay_fall().is_some()
                && ca.delay_fall().is_some()
                && wids.len() == 1
                && lhs_is_bare_ident
                && self
                    .module
                    .gate_fall_delays
                    .contains_key(self.name_for_id(wids[0]))
            {
                ca.set_delay_fall(self.gate_fall_delay_by_id.get(&wids[0]).copied());
            }
            // Try fused-gate fast path first: recognizes yosys patterns like
            // `assign d[0] = a & b` or `assign d[0] = ~(a & b)` — executes
            // without VM dispatch, just bit reads + 4-state combinator + set_bit.
            // §28.16: a primitive that is the only driver of its net keeps
            // its fall delay in the name map alone, so one with a zero rise
            // delay (`buf #(0, 5)`) shows no delay of its own here; it took
            // the undelayed gate path and fell at once.
            let primitive_fall = ca.gate_delay_fall().is_some()
                && wids.len() == 1
                && lhs_is_bare_ident
                && self
                    .gate_fall_delay_by_id
                    .get(&wids[0])
                    .is_some_and(|&d| d > 0);
            // §28.16: a primitive keeps its fall delay apart from the
            // assignment's own; like the per-driver map of a whole-net output
            // it follows the structural delay mode.
            let select_target = matches!(
                ca.lhs.kind,
                ExprKind::Index { .. } | ExprKind::RangeSelect(_)
            );
            let select_fall = ca.delay_fall().or_else(|| {
                ca.gate_delay_fall()
                    .filter(|_| select_target && ca_mode != 1)
                    .map(apply_delay_mode)
            });
            let has_transition_delay = explicit_delay > 0
                || primitive_fall
                || ca.delay_fall().is_some_and(|d| d > 0)
                || ca.delay_off().is_some_and(|d| d > 0)
                || ca.delay_exprs().is_some()
                || (select_target && select_fall.is_some_and(|d| d > 0));
            // §10.3.3 versus §28.16: use the assignment's origin, not the
            // target's gate marker. Multi-driver lowering can give a gate
            // and an assignment separate, unmarked driver nets.
            let delay_target = if has_transition_delay && wids.len() == 1 && lhs_is_bare_ident {
                ca.delay_select()
                    .or_else(|| {
                        ca.origin().and_then(|_| {
                            xezim_core::elaborate::continuous_assign_delay_select(
                                &ca.lhs,
                                &self.module,
                                Some(self.signal_widths[wids[0]]),
                            )
                        })
                    })
                    .map(|(lo, width, vector)| DelayTarget {
                        lo,
                        width,
                        vector: ca.origin().is_some() && vector,
                        select_delays: None,
                    })
            } else if has_transition_delay
                && select_target
                && (ca.delay_exprs().is_some() || select_fall.is_some_and(|f| f != explicit_delay)
                    || ca.delay_off().is_some_and(|t| t != explicit_delay))
            {
                // §10.3.3 / §28.16: a constant select keeps a select target
                // (no other driver overlaps it), so the per-driver maps of
                // its net cannot hold its fall and turn-off delays. A
                // part-select is a vector target; a bit-select (or a gate
                // output on one) takes the gate rules unless it selects a
                // vector element.
                Some(DelayTarget {
                    lo: 0,
                    width: 0,
                    vector: ca.origin().is_some()
                        && matches!(ca.lhs.kind, ExprKind::RangeSelect(_)),
                    select_delays: Some((select_fall, ca.delay_off())),
                })
            } else {
                None
            };
            let fused = if !has_transition_delay && !zero_delay && cov_counter.is_none() {
                self.try_build_fused_gate(&ca.lhs, &ca.rhs, scope_hint.as_deref())
            } else {
                None
            };
            // `assign #(rise, fall[, turnoff]) net = …` (§10.3.3): the lowered
            // item carries the rise delay; the fall / turn-off values go to
            // the per-driver maps consulted by `schedule_delayed_with_delay`,
            // the one point where both the target and the new value are
            // known. Whole-net targets only, including widened overlapping
            // selects, like the gate form (§28.16). §10.3.3: a concatenation
            // or packed-struct-member LHS is also driven as a unit, so its
            // constituent nets take the same per-driver transition delays
            // (each concat element, and the member's container).
            if ca.delay_exprs().is_none() && has_transition_delay
                && (lhs_is_bare_ident || !select_target)
            {
                let f = ca.delay_fall().filter(|&f| f != explicit_delay);
                let t = ca.delay_off().filter(|&t| t != explicit_delay);
                for &id in &wids {
                    if let Some(f) = f {
                        self.gate_fall_delay_by_id.insert(id, f);
                    }
                    if let Some(t) = t {
                        self.gate_off_delay_by_id.insert(id, t);
                    }
                }
            }
            // Packed cells have no per-element dependency epochs. Retain
            // these port copies as AST entries so their evaluator can poll
            // the source without redriving an unchanged value (§38.34).
            let packed_array_copy = ca.rhs_parent_scoped
                && Self::const_elem_ref(&ca.rhs, &self.module)
                    .and_then(|(base, idx)| self.elem_cell(&base, &idx))
                    .is_some_and(is_packed_id);
            // §30.7, §32.9: a zero-delay specify path can acquire a runtime
            // SDF delay. Keep its driver on the path that also cancels a
            // pending update when the input pulse ends before it matures.
            // Runtime SDF can independently delay each bit of an input
            // port. Its port connection must retain the delay-aware evaluator.
            // §32.4: `delay_compiled_store` handles a NETDELAY that arrives after
            // compilation on another net.
            let annotatable_vector_input = wids.iter().any(|&id| self.is_annotatable_vector_port(id));
            let annotatable_path = self.preserve_sdf_wiring
                && self.module_paths.as_ref().is_some_and(|paths| {
                    wids.iter().any(|&id| paths.is_path_net(id))
                });
            // A whole-net continuous assignment with one delay value (no
            // fall/off, no select / part-select target, no SDF or gate
            // per-driver maps, no vector-net coalescing stage) can drive its
            // destination through the `BlockingAssignDelayed` bytecode store
            // instead of the AST interpreter: the RHS is compiled exactly as
            // for the immediate form and the run-time handler schedules the
            // write through the delayed-update scheduler (inertial
            // cancellation + transition selection). The delay is the
            // explicit `#N`, or one run-time expression (`#(d)`, §10.3.3)
            // that `BlockingAssignDelayedReg` evaluates on every execution.
            // Everything else keeps the correct AST delayed path.
            let runtime_rise = match ca.delay_exprs().map(|e| &**e) {
                Some([Some(rise), None, None]) => Some(rise),
                _ => None,
            };
            // §10.3.3, §28.16: with one delay value every transition takes
            // it (`transition_delay`), so a delay target that names the
            // whole net selects nothing. Designs read with SDF keep the
            // interpreter, which also applies interconnect delays.
            let whole_net_target = match &delay_target {
                None => true,
                Some(t) => {
                    !self.preserve_sdf_wiring
                        && t.select_delays.is_none()
                        && t.lo == 0
                        && wids.len() == 1
                        && t.width == self.signal_widths[wids[0]]
                }
            };
            let delayed_ca_bytecode =
                !matches!(std::env::var("XEZIM_DELAYED_CA_BYTECODE").as_deref(), Ok("0"));
            let simple_delayed = (if ca.delay_exprs().is_some() {
                runtime_rise.is_some() && !self.preserve_sdf_wiring
            } else {
                explicit_delay > 0 || zero_delay
            })
                && delayed_ca_bytecode
                && !primitive_fall
                && (zero_delay || ca.delay_fall().is_none())
                && (zero_delay || ca.delay_off().is_none())
                && !select_target
                && whole_net_target
                && !annotatable_path
                && !annotatable_vector_input
                && !packed_array_copy
                && wids.len() == 1
                && lhs_is_bare_ident
                && struct_member_base_id.is_none()
                && self.sdf_delays.get(wids[0]).copied().unwrap_or(0) == 0
                && !self.gate_fall_delay_by_id.contains_key(&wids[0])
                && !self.gate_off_delay_by_id.contains_key(&wids[0])
                && !self.name_for_id(wids[0]).contains("$netbit");
            // §10.3.3: a constant bit- or part-select of a plain vector with
            // one run-time delay (`assign #(d) v[3] = rhs;`) schedules its
            // bits through the delayed-slice scheduler, as the interpreter's
            // `schedule_delayed_cont_lhs` does: with one delay value every
            // transition takes it, so the select's fall and turn-off rules
            // never apply.
            let delayed_slice = if (runtime_rise.is_some() || zero_delay)
                && delayed_ca_bytecode
                && !self.preserve_sdf_wiring
                && select_target
                && !primitive_fall
                && (zero_delay
                    || ca.delay_fall().is_none()
                        && ca.delay_off().is_none()
                        && delay_target.is_some_and(|t| t.select_delays == Some((None, None))))
                && !annotatable_path
                && !annotatable_vector_input
                && !packed_array_copy
                && wids.len() == 1
                && struct_member_base_id.is_none()
                && !self.name_for_id(wids[0]).contains("$netbit")
            {
                self.const_vector_select(&ca.lhs, wids[0])
            } else {
                None
            };
            let runtime_precision_diff = if (simple_delayed && runtime_rise.is_some()) || delayed_slice.is_some() {
                let scope = self.cont_assign_time_scope(
                    origin_scope_preset.clone(),
                    wids.first().copied(),
                    rhs_parent_scoped,
                );
                Some(self.delay_precision_diff_in(scope.as_deref()))
            } else {
                None
            };
            // Shared bytecode-compiler construction for the immediate and
            // simple-delayed whole-net paths. Captures `&self` immutably;
            // `scope_hint`/`cov_counter` are cloned/copied into it.
            let new_compiler = || {
                let mut compiler = super::bytecode::BytecodeCompiler::new(
                    &self.signal_name_to_id,
                    &self.signal_signed,
                    &self.signal_widths,
                    &self.module.arrays,
                    &self.widths,
                );
                compiler.set_unpacked_structs(&self.unpacked_struct_leaves);
                compiler.set_scope_hint(scope_hint.clone());
                compiler.set_pkg_enum_consts(&self.pkg_enum_consts);
                compiler.set_params(&self.module.parameters);
                compiler.set_param_leaf_idx(self.param_leaf_index());
                compiler.set_cast_widths(&self.cast_widths);
                compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
                compiler.set_packed_elem_widths(&self.module.packed_signal_elem_widths);
                compiler.set_signal_two_state(&self.signal_two_state);
                compiler.set_typedefs(&self.module.typedefs, &self.module.typedef_elem_widths);
                compiler.set_typedef_types(&self.module.typedef_types);
                compiler.set_assoc_elem_widths(&self.module.assoc_elem_widths);
                compiler.set_assoc_arrays(&self.module.associative_arrays);
                compiler.set_packed_full_dims(&self.module.packed_full_dims);
                Self::set_pattern_type_tables(&self.module, &mut compiler);
                compiler.set_multi_dim_arrays(&self.multi_dim_array_names);
                compiler.set_arrays_2d(&self.module.arrays_2d);
                compiler
                    .set_collection_denies(&self.module.dynamic_arrays, &self.module.queue_vars);
                compiler.set_array_first_id(&self.array_first_id);
                compiler.set_array_nd_first_id(&self.array_nd_first_id);
                compiler.set_string_signals(&self.module.string_signals);
                // Without the function table, `compile_pure_call` cannot even
                // LOOK UP a callee, so any RHS containing a function call
                // bailed to the AST interpreter (`Expr_Call`) — dragging the
                // hottest RTL idiom there is (`assign x = f(sel)` decode
                // helpers) onto the slowest path. Every other compiler
                // instantiation passes it; this one simply never did.
                compiler.set_functions(&self.module.functions);
                // §6.12.1: which operands are real decides the conversions
                // (an integral net driven by a real rounds it).
                compiler.set_signal_real(&self.signal_real);
                compiler.set_deferred_callables(
                    &self.module.deferred_function_bodies,
                    &self.module.deferred_task_bodies,
                    &self.module.packages,
                );
                compiler.top_module_name = Some(self.module.name.clone());
                if let Some(c) = cov_counter {
                    compiler.emit_cov_hit(c);
                }
                compiler
            };
            let item = if simple_delayed || delayed_slice.is_some() {
                let dst_id = wids[0];
                let width = self.signal_widths[dst_id];
                let mut compiler = new_compiler();
                let comp_delay = explicit_delay as u64;
                let compiled = match (runtime_rise, runtime_precision_diff, delayed_slice) {
                    (rise, Some(precision_diff), Some((lo, sel_width))) => {
                        compiler.compile_cont_assign_delay_slice_reg(
                            &ca.lhs,
                            &ca.rhs,
                            dst_id,
                            lo,
                            sel_width,
                            rise,
                            precision_diff,
                        )
                    }
                    (Some(rise), Some(precision_diff), None) => compiler.compile_cont_assign_delay_reg(
                        &ca.lhs,
                        &ca.rhs,
                        dst_id,
                        width,
                        rise,
                        precision_diff,
                    ),
                    _ => compiler.compile_cont_assign(
                        &ca.lhs,
                        &ca.rhs,
                        dst_id,
                        width,
                        Some(comp_delay),
                    ),
                };
                if compiled {
                    CombItem::CompiledContAssign {
                        compiled: compiler.finish(),
                    }
                } else {
                    let cont_delay_exprs = ca.take_delay_exprs();
                    CombItem::ContAssign {
                        lhs: Box::new(ca.lhs),
                        rhs: Box::new(ca.rhs),
                        delay: explicit_delay,
                        delay_target: delay_target.map(Box::new),
                        delay_exprs: cont_delay_exprs,
                        hdl_delay,
                    }
                }
            } else if has_transition_delay
                || zero_delay
                || packed_array_copy
                || annotatable_path
                || annotatable_vector_input
            {
                let cont_delay_exprs = ca.take_delay_exprs();
                CombItem::ContAssign {
                    lhs: Box::new(ca.lhs),
                    rhs: Box::new(ca.rhs),
                    delay: explicit_delay,
                    delay_target: delay_target.map(Box::new),
                    delay_exprs: cont_delay_exprs,
                    hdl_delay,
                }
            } else if let Some(op) = fused {
                CombItem::FusedGate { op }
            } else if let Some(dc_val) = direct_copy {
                dc_val
            } else if wids.len() == 1
                && lhs_is_bare_ident
                && struct_member_base_id.is_none()
                // A specify/SDF path delay on the destination must route the
                // write through the delayed-update scheduler. The bytecode's
                // writeback commits immediately, so compiling here dropped the
                // delay for any non-trivial RHS: the DirectCopy/fused-gate
                // paths already refuse a delayed dst, but a cell whose output
                // is `assign y = a & b;` (every behavioral gate model) took
                // this branch and its `(a => y) = 3` specify was ignored.
                && self.sdf_delays.get(wids[0]).copied().unwrap_or(0) == 0
            {
                let dst_id = wids[0];
                let width = self.signal_widths[dst_id];
                let mut compiler = new_compiler();
                if compiler.compile_cont_assign(&ca.lhs, &ca.rhs, dst_id, width, None) {
                    let mut compiled = compiler.finish();
                    // §6.6.7: one member of a field-separable resolver (see
                    // `try_coalesce_struct_call_run`): keep only the
                    // instructions feeding this member's store, and depend
                    // only on the driver members they load.
                    if self.udn_fieldwise_leaves.contains(&dst_id)
                        && let Some(slice) =
                            super::udn_fieldwise::store_slices(&compiled.instructions)
                                .and_then(|s| s.into_iter().find(|s| s.sig == dst_id))
                    {
                        compiled.instructions = slice.insns;
                        reads.clear();
                        for id in slice.loads {
                            reads.insert(self.name_for_id(id).to_string());
                        }
                    }
                    CombItem::CompiledContAssign { compiled }
                } else {
                    if std::env::var("XEZIM_COMPILE_FAIL_STATS").is_ok()
                        && !self.cont_assign_lhs_is_noop(&ca.lhs)
                    {
                        *ca_compile_fail
                            .entry(compiler.bail_reason.unwrap_or("unknown"))
                            .or_insert(0) += 1;
                        if ca_compile_fail_samples < 8 && !self.cont_assign_lhs_is_noop(&ca.lhs) {
                            let lhs_base = Self::base_ident_name(&ca.lhs);
                            eprintln!(
                                "[COMPILE_FAIL_SAMPLE] reason={} lhs_w={} base={:?} array={:?} array2d={:?} signal={:?} lhs={:?} rhs={:?}",
                                compiler.bail_reason.unwrap_or("unknown"),
                                width,
                                lhs_base,
                                lhs_base.as_ref().and_then(|n| self.array_bounds_opt(n)),
                                lhs_base.as_ref().and_then(|n| self.module.arrays_2d.get(n)),
                                lhs_base
                                    .as_ref()
                                    .and_then(|n| self.signal_name_to_id.get(n.as_str()))
                                    .map(|id| (*id, self.signal_widths[*id])),
                                ca.lhs.kind,
                                ca.rhs.kind
                            );
                            ca_compile_fail_samples += 1;
                        }
                    }
                    if self.cont_assign_lhs_is_noop(&ca.lhs) {
                        CombItem::Noop
                    } else {
                        CombItem::ContAssign {
                            lhs: Box::new(ca.lhs),
                            rhs: Box::new(ca.rhs),
                            delay: 0,
                            delay_target: None,
                            delay_exprs: None,
                            hdl_delay: false,
                        }
                    }
                }
            } else if (!lhs_is_bare_ident || struct_member_base_id.is_some())
                && wids
                    .iter()
                    .any(|&id| self.sdf_delays.get(id).copied().unwrap_or(0) > 0)
            {
                // §30.4: a driver of some bits of a path-delayed output. The
                // compiled store commits at once; the interpreter schedules
                // the bits with the delay of their net.
                CombItem::ContAssign {
                    lhs: Box::new(ca.lhs),
                    rhs: Box::new(ca.rhs),
                    delay: 0,
                    delay_target: None,
                    delay_exprs: None,
                    hdl_delay: false,
                }
            } else if !lhs_is_bare_ident || struct_member_base_id.is_some() {
                // Sub-range LHS: try bytecode compile so bit/range writes run
                // at VM speed instead of through the interpreted assign_value.
                // Packed-struct member LHS (`s.m0`) also routes here — the
                // compiler splices it into the container's bit range.
                let mut compiler = super::bytecode::BytecodeCompiler::new(
                    &self.signal_name_to_id,
                    &self.signal_signed,
                    &self.signal_widths,
                    &self.module.arrays,
                    &self.widths,
                );
                compiler.set_unpacked_structs(&self.unpacked_struct_leaves);
                compiler.set_scope_hint(scope_hint.clone());
                compiler.set_pkg_enum_consts(&self.pkg_enum_consts);
                compiler.set_params(&self.module.parameters);
                compiler.set_param_leaf_idx(self.param_leaf_index());
                compiler.set_cast_widths(&self.cast_widths);
                compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
                compiler.set_packed_elem_widths(&self.module.packed_signal_elem_widths);
                compiler.set_signal_two_state(&self.signal_two_state);
                compiler.set_typedefs(&self.module.typedefs, &self.module.typedef_elem_widths);
                compiler.set_typedef_types(&self.module.typedef_types);
                compiler.set_assoc_elem_widths(&self.module.assoc_elem_widths);
                compiler.set_assoc_arrays(&self.module.associative_arrays);
                compiler.set_packed_full_dims(&self.module.packed_full_dims);
                Self::set_pattern_type_tables(&self.module, &mut compiler);
                compiler.set_multi_dim_arrays(&self.multi_dim_array_names);
                compiler.set_arrays_2d(&self.module.arrays_2d);
                compiler
                    .set_collection_denies(&self.module.dynamic_arrays, &self.module.queue_vars);
                compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
                compiler.set_array_first_id(&self.array_first_id);
                compiler.set_array_nd_first_id(&self.array_nd_first_id);
                compiler.set_string_signals(&self.module.string_signals);
                // Same omission as the single-dest site above: without the
                // function table a concat-LHS decode assign
                // (`assign {a,b} = ({N{hit}} & f(w)) | ...`) could never
                // inline its calls and stayed on the AST interpreter.
                compiler.set_functions(&self.module.functions);
                compiler.set_signal_real(&self.signal_real);
                compiler.set_deferred_callables(
                    &self.module.deferred_function_bodies,
                    &self.module.deferred_task_bodies,
                    &self.module.packages,
                );
                compiler.top_module_name = Some(self.module.name.clone());
                if let Some(c) = cov_counter {
                    compiler.emit_cov_hit(c);
                }
                let lhs_w = compiler.infer_lhs_width_pub(&ca.lhs);
                // §11.5.1: a target select whose bounds did not fold leaves
                // the assignment's width unknown (`infer_lhs_width_pub` gives
                // 0, or the compile met one further down).
                if lhs_w > 0
                    && compiler.compile_cont_assign_lhs(&ca.lhs, &ca.rhs, lhs_w)
                    && !compiler.lhs_width_unresolved()
                {
                    CombItem::CompiledContAssign {
                        compiled: compiler.finish(),
                    }
                } else {
                    if std::env::var("XEZIM_COMPILE_FAIL_STATS").is_ok()
                        && !self.cont_assign_lhs_is_noop(&ca.lhs)
                    {
                        *ca_compile_fail
                            .entry(compiler.bail_reason.unwrap_or("unknown"))
                            .or_insert(0) += 1;
                        if ca_compile_fail_samples < 8 && !self.cont_assign_lhs_is_noop(&ca.lhs) {
                            let lhs_base = Self::base_ident_name(&ca.lhs);
                            eprintln!(
                                "[COMPILE_FAIL_SAMPLE] reason={} lhs_w={} base={:?} array={:?} array2d={:?} signal={:?} lhs={:?} rhs={:?}",
                                compiler.bail_reason.unwrap_or("unknown"),
                                lhs_w,
                                lhs_base,
                                lhs_base.as_ref().and_then(|n| self.array_bounds_opt(n)),
                                lhs_base.as_ref().and_then(|n| self.module.arrays_2d.get(n)),
                                lhs_base
                                    .as_ref()
                                    .and_then(|n| self.signal_name_to_id.get(n.as_str()))
                                    .map(|id| (*id, self.signal_widths[*id])),
                                ca.lhs.kind,
                                ca.rhs.kind
                            );
                            ca_compile_fail_samples += 1;
                        }
                    }
                    if self.cont_assign_lhs_is_noop(&ca.lhs) {
                        CombItem::Noop
                    } else {
                        CombItem::ContAssign {
                            lhs: Box::new(ca.lhs),
                            rhs: Box::new(ca.rhs),
                            delay: 0,
                            delay_target: None,
                            delay_exprs: None,
                            hdl_delay: false,
                        }
                    }
                }
            } else {
                CombItem::ContAssign {
                    lhs: Box::new(ca.lhs),
                    rhs: Box::new(ca.rhs),
                    delay: 0,
                    delay_target: None,
                    delay_exprs: None,
                    hdl_delay: false,
                }
            };

                    let mut wids = wids;
                    for id in containers {
                        if !wids.contains(&id) {
                            wids.push(id);
                        }
                    }
                    (
                        item,
                        wids,
                        rooted_reads,
                        scope_hint,
                        lhs_is_absolute,
                        ca_span,
                        ca_time0_effects,
                        cov_counter,
                        rhs_parent_scoped,
                        origin_scope_preset,
                        frame_local_reads,
                    )
                };

            // Resolve reads, retrying with scope_hint prefix for bare local names.
            // Without this, references like `mem_valid` from a top-level cont_assign
            // would not match `testbench.mem_valid` in signal_name_to_id, and the
            // entry would be marked has_unresolved_reads=true and re-fired every
            // settle iteration.
            let mut rids: Vec<usize> = Vec::with_capacity(reads.len());
            let mut unresolved_count = 0usize;
            // Secondary scope for read resolution, derived from the entry's
            // already-resolved WRITE names. An inlined member-fanout assign
            // (`assign out[k] = port.f;`) can end up with scope_hint=None
            // (absolute LHS / failed inference) while its bare RHS base name
            // ALSO exists at TB level (port named like its connected signal):
            // the dep then landed only on the TB signal, the runtime read the
            // instance-scoped port copy, and the entry never re-fired when
            // that copy updated — the member fanout froze on the pre-update
            // value. Probing the write-side scope registers the scoped id
            // too (superset, dedup'd).
            let write_scope: Option<String> = if scope_hint.is_none() {
                wids.iter()
                    .filter_map(|&id| {
                        let n = self.name_for_id(id);
                        n.rfind('.').map(|p| n[..p].to_string())
                    })
                    .next()
            } else {
                None
            };
            // Top-module name (e.g. "tb") used to detect and strip
            // top-prefixed cross-hierarchical references. Some E902 modules
            // emit `tb.x_soc.biu_pad_hwdata`-style names through xezim's
            // port-rewriting; the signal table stores top-level instances
            // without the top-name prefix (`x_soc.biu_pad_hwdata`), so the
            // lookup misses unless we strip "<top_name>." up front.
            let top_prefix = format!("{}.", self.module.name);
            // Bytecode-compiled entries (CompiledContAssign / FusedGate)
            // resolve bare reads SCOPE-FIRST (bytecode.rs `resolve_ident`):
            // a local `<scope>.<name>` shadows a same-named top signal.
            // The dependency edge MUST resolve to the same id the entry
            // actually reads, else the entry never re-triggers when its
            // true input changes. Direct-copy / fused / delayed-cont-assign
            // entries resolve their reads the bare way (resolve_hier_name_
            // static) — for those, keep bare-first so we don't mis-scope a
            // port-connection source like `u.a = a` (where `a` is genuinely
            // the top signal, not `<scope>.a`).
            let entry_is_bytecode = matches!(&item, CombItem::CompiledContAssign { .. });
            // The scope of the assignment's target (see the whole-array
            // fallback below).
            let ca_lhs_scope: Option<&str> = writes
                .iter()
                .next()
                .and_then(|w| w.rsplit_once('.').map(|(head, _)| head));
            let mut read_packed_segs: Vec<usize> = Vec::new();
            let mut read_sig_ranges: Vec<(usize, usize)> = Vec::new();
            for r in &reads {
                let mut found = false;
                // Root-marked read: the name is absolute by construction —
                // never scope-qualify it (bytecode resolve_ident and the AST
                // resolver both honor the root the same way).
                let read_is_rooted = rooted_reads.contains(r.as_str());
                if entry_is_bytecode && !r.contains('.') && !read_is_rooted {
                    if let Some(scope) = &scope_hint {
                        let q = format!("{}.{}", scope, r);
                        if !self.array_first_id.contains_key(q.as_str())
                            && !self.array_nd_first_id.contains_key(q.as_str())
                            && let Some(&id) = self.signal_name_to_id.get(q.as_str())
                        {
                            rids.push(id);
                            // `a[1]` can be an element of the parent's `a`.
                            if let Some((array, _)) = r.split_once('[')
                                && rooted_reads.contains(array)
                                && let Some(&id) = self.signal_name_to_id.get(r.as_str())
                            {
                                rids.push(id);
                            }
                            continue;
                        }
                    }
                }
                let scopes = if read_is_rooted {
                    [None, None]
                } else {
                    [ca_lhs_scope, scope_hint.as_deref()]
                };
                if let Some(war) = self.resolve_whole_array_read(r, &scopes, &top_prefix) {
                    Self::record_whole_array_read(
                        war,
                        &mut rids,
                        &mut read_packed_segs,
                        &mut read_sig_ranges,
                    );
                    continue;
                }
                if let Some(&id) = self.signal_name_to_id.get(r.as_str()) {
                    rids.push(id);
                    // An AST-evaluated entry resolves a bare name SCOPE-FIRST at
                    // run time (`resolve_hier_name`), so depending only on the
                    // top-level match is wrong: the entry evaluates `<scope>.r`
                    // but is woken by a change to `r`. It then latched whatever
                    // the scoped signal held on the first settle — X — and never
                    // re-fired when the port copy actually arrived. Register the
                    // scoped id too; a superset sensitivity only costs an extra
                    // evaluation, while missing one loses the value entirely.
                    if !entry_is_bytecode && !r.contains('.') && !read_is_rooted {
                        for sc in [scope_hint.as_ref(), write_scope.as_ref()] {
                            if let Some(scope) = sc {
                                if let Some(&sid) = self
                                    .signal_name_to_id
                                    .get(format!("{}.{}", scope, r).as_str())
                                {
                                    if sid != id && !rids.contains(&sid) {
                                        rids.push(sid);
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                // Bytecode lookup also qualifies unresolved multi-segment
                // relative names with scope_hint. Keep the dependency id in
                // lockstep with the signal id the VM will read; otherwise a
                // successfully compiled entry remains "unresolved" and is
                // needlessly evaluated on every settle call.
                if (!entry_is_bytecode || r.contains('.')) && !read_is_rooted {
                    if let Some(scope) = &scope_hint {
                        let qualified = format!("{}.{}", scope, r);
                        if let Some(&id) = self.signal_name_to_id.get(qualified.as_str()) {
                            rids.push(id);
                            found = true;
                        }
                    }
                }
                // Large arrays omit individual names. Resolve literal
                // indices arithmetically so a same-delta write wakes its reader.
                if !found && r.ends_with(']') {
                    let resolve = |name: &str| {
                        super::signal_map::resolve_array_elem_id(name, &self.array_first_id)
                            .or_else(|| super::signal_map::resolve_nd_array_elem_id(name, &self.array_nd_first_id))
                    };
                    // Late #0 loops must track the selected input, not
                    // every forced write to another bit of the same cell.
                    if !late_update && let Some(id) = resolve(r).or_else(|| scopes.iter().flatten()
                        .find_map(|scope| resolve(&format!("{scope}.{r}")))) {
                        if is_packed_id(id) {
                            read_packed_segs.push(packed_mem::packed_seg_idx(id));
                        } else {
                            rids.push(id);
                        }
                        continue;
                    }
                    if self.read_names_unnamed_cell(r, scope_hint.as_deref(), ca_lhs_scope.unwrap_or_default()) {
                        unresolved_count += 1;
                        continue;
                    }
                }
                // Top-prefix strip fallback: `<top>.<rest>` → `<rest>`. Fixes
                // E902 cross-hierarchical refs that prefix-rewriting in
                // elaborate.rs left with the top-module name baked in,
                // even though the simulator stores top-level instance
                // signals without that prefix.
                if !found {
                    if let Some(id) = self.resolve_read_name(r, &top_prefix) {
                        rids.push(id);
                        found = true;
                        // resolve_read_name may have matched via BASE-prefix
                        // stripping ("port.f" -> TB-level "port"). The AST
                        // runtime resolves scope-first, so when the entry's
                        // scope (or its WRITE-side scope, for inlined entries
                        // whose scope_hint inference failed) holds a
                        // same-named port copy, register that id too — else
                        // the entry fires on the TB signal, reads the stale
                        // scoped copy, and never re-fires when the copy
                        // updates (member-fanout assigns froze on the
                        // pre-update port value).
                        let mut cands: Vec<&str> = vec![r.as_str()];
                        {
                            let mut b: &str = r.as_str();
                            while let Some(p) = b.rfind('.') {
                                b = &b[..p];
                                cands.push(b);
                            }
                        }
                        for sc in [scope_hint.as_ref(), write_scope.as_ref()] {
                            if let Some(scope) = sc {
                                for c in &cands {
                                    let q = format!("{}.{}", scope, c);
                                    if let Some(&sid) = self.signal_name_to_id.get(q.as_str()) {
                                        if !rids.contains(&sid) {
                                            rids.push(sid);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // A MEMBER read ("p.lo") has no signal of its own — it is a
                // slice of its base. Depend on the BASE signal so the entry
                // re-fires when it changes; dropping the read entirely left
                // pattern CAs (`assign r = '{hi: p.lo, …}`) frozen at their
                // time-0 value.
                if !found && r.contains('.') {
                    let mut base: &str = r.as_str();
                    while let Some(pos) = base.rfind('.') {
                        base = &base[..pos];
                        // Register BOTH the instance-scoped and the bare/top
                        // resolution of the base — same superset rule as the
                        // whole-read path above. When a TB signal and the
                        // instance port SHARE a name, scoped-or-bare picked
                        // one id; the entry then fired only on that one and
                        // read the OTHER (stale) copy — a member-fanout
                        // assign latched the pre-update port value and never
                        // re-fired when the port copy arrived. `write_scope`
                        // covers the scope_hint=None inlined case.
                        for sc in [scope_hint.as_ref(), write_scope.as_ref()] {
                            if let Some(scope) = sc {
                                let q = format!("{}.{}", scope, base);
                                if let Some(&id) = self.signal_name_to_id.get(q.as_str()) {
                                    if !rids.contains(&id) {
                                        rids.push(id);
                                    }
                                    found = true;
                                }
                            }
                        }
                        if let Some(id) = self.resolve_read_name(base, &top_prefix) {
                            if !rids.contains(&id) {
                                rids.push(id);
                            }
                            found = true;
                        }
                        if found {
                            break;
                        }
                    }
                }
                if !found {
                    // Last chance: the FULL runtime resolver, which knows the
                    // §23.8/§23.10.1 upward walk a bound module's references
                    // need (`assign x = target_child.sig;` inside a bind).
                    // The static attempts above left such reads unresolved,
                    // so the entry evaluated with an EMPTY read set — right
                    // values, wrong times (it only re-ran when unrelated
                    // settle activity happened to occur).
                    let hier = HierarchicalIdentifier {
                        root: None,
                        module_scoped: false,
                        path: r
                            .split('.')
                            .map(|seg| HierPathSegment {
                                name: crate::ast::Identifier {
                                    name: seg.to_string(),
                                    span: crate::ast::Span::dummy(),
                                },
                                selects: Vec::new(),
                                scoped: false,
                            })
                            .collect(),
                        span: crate::ast::Span::dummy(),
                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                        bound: crate::ast::binding::Bound::UNSET,
                    };
                    let saved_hint = self.name_resolve_hint.borrow().clone();
                    *self.name_resolve_hint.borrow_mut() = scope_hint.clone();
                    let full = self.resolve_hier_name(&hier);
                    *self.name_resolve_hint.borrow_mut() = saved_hint;
                    if let Some(&id) = self.signal_name_to_id.get(full.as_ref()) {
                        if !rids.contains(&id) {
                            rids.push(id);
                        }
                        found = true;
                    }
                }
                if !found {
                    // A TYPE name is not a signal and can never resolve.
                    // Several cast lowerings leak the cast's type into the
                    // read set (`ibex_mubi_t'(x)`, `cpu_ctrl_sts_part_t'(x)`
                    // on Ibex), which pinned `has_unresolved_reads` and
                    // re-evaluated the entry on every settle call forever.
                    // Recognising type-ness here covers every AST shape a
                    // cast can take, rather than special-casing one.
                    // Reached only after every signal lookup failed, so a
                    // name that is BOTH a type and a signal already
                    // resolved as the signal above.
                    let leaf = r.rsplit('.').next().unwrap_or(r.as_str());
                    if self.module.typedef_types.contains_key(leaf)
                        || self.module.typedefs.contains_key(leaf)
                    {
                        continue;
                    }
                }
                if !found
                    && let Some((skey, w, s)) = self
                        .resolve_static_read_proxy_key(r.as_str(), &[scope_hint.as_deref(), write_scope.as_deref()])
                {
                    let (id, added) = self.ensure_static_proxy_id(&skey, w, s);
                    dynamic_static_proxy_added |= added;
                    if !rids.contains(&id) {
                        rids.push(id);
                    }
                    found = true;
                }
                // #1126: a called function's loop variable or block local
                // (`i` of `foreach (s[i])`) is frame state, not an operand
                // (§10.3.2, §13.4).
                if !found && !frame_local_reads.contains(r) {
                    unresolved_count += 1;
                }
            }
            // §10.3.2, §7.2: a whole unpacked struct or struct-array
            // operand changes when any member does. Array resolution above
            // yields element containers; those never change on a member
            // write, so depend on their registered leaves as well.
            for i in 0..rids.len() {
                if let Some(leaves) = self.unpacked_struct_sens.get(self.name_for_id(rids[i])) {
                    for &id in leaves {
                        if !rids.contains(&id) {
                            rids.push(id);
                        }
                    }
                }
            }
            if dump_ca_reads {
                let rn: Vec<&str> = rids.iter().map(|&i| self.name_for_id(i)).collect();
                eprintln!(
                    "[CA-READS] scope_hint={:?} reads={:?} rids={:?} lhs_abs={}",
                    scope_hint, reads, rn, lhs_is_absolute
                );
            }
            let has_unresolved_reads = unresolved_count > 0;
            if has_unresolved_reads && dump_unresolved {
                let unresolved: Vec<&String> = reads
                    .iter()
                    .filter(|r| {
                        if self.signal_name_to_id.contains_key((*r).as_str()) {
                            return false;
                        }
                        if let Some(scope) = &scope_hint {
                            if self
                                .signal_name_to_id
                                .contains_key(format!("{}.{}", scope, r).as_str())
                            {
                                return false;
                            }
                        }
                        true
                    })
                    .collect();
                eprintln!(
                    "[UNRES] cont_assign scope={:?} unresolved={:?} resolved={}/{}",
                    scope_hint,
                    unresolved,
                    rids.len(),
                    reads.len()
                );
            }
            if matches!(&item, CombItem::Noop) {
                continue;
            }
            // §20.3: the name hint can follow a hierarchical destination. Time
            // calls belong to the module that authored the RHS. For synthesized
            // input connections the expression belongs to the port's parent;
            // a synthesized resolver runs in its net's own scope.
            let rhs_time_scope = if matches!(&item, CombItem::ContAssign { .. })
                || matches!(&item, CombItem::CompiledContAssign { compiled } if compiled.has_fallback)
            {
                self.cont_assign_time_scope(
                    origin_scope_preset,
                    wids.first().copied(),
                    rhs_parent_scoped,
                )
            } else {
                None
            };
            let cov = cov_counter.filter(|_| matches!(&item, CombItem::ContAssign { .. }));
            let mut rids = rids;
            let mut wids = wids;
            rids.shrink_to_fit();
            wids.shrink_to_fit();
            entries.push(CombEntry {
                item,
                cold: Box::new(CombEntryCold {
                    rhs_time_scope,
                    scope_hint,
                    read_signal_ids: rids.into_iter().map(signal_id_u32).collect(),
                    write_signal_ids: wids.into_iter().map(signal_id_u32).collect(),
                    span: ca_span,
                    cov,
                    time0_effects: ca_time0_effects,
                    alias_t0_reads: None,
                    time0_const_port_reads: None,
                    read_packed_segs,
                    read_sig_ranges,
                    always_pid: None,
                    self_latch: None,
                }),
                has_unresolved_reads,
                defer_at_time0: false,
            });
        }

        self.initialize_continuously_driven_nets();

        // Always @* and always_comb blocks. Reuse `reads`/`writes` from the
        // continuous_assigns loop above (clear-not-realloc). always_latch is
        // wired into the same path: the `if (cond) lhs <= rhs;` body is
        // level-sensitive on its conditions just like an always_comb, and
        // NBA semantics preserve the LHS when the condition is false (the
        // standard latch behaviour). Symptom of missing this: cv32e40p's
        // `cv32e40p_sim_clock_gate` clk_en stayed X, so the gated core
        // clock never propagated and the controller FSM never advanced.
        if std::env::var("XEZIM_COMPILE_PHASES").is_ok() {
            eprintln!(
                "[COMPILE-PHASE]   cont-assign compile loop: {:.1}ms ({} assigns)",
                cont_loop_t0.elapsed().as_secs_f64() * 1000.0,
                entries.len()
            );
        }
        // A literal actual has no read-signal IDs for the time-0 input-port
        // wake. The elaborator preserves its source span when substituting it
        // into the child statement, so index constant actuals once and let each
        // always block record exactly the ports whose expressions it contains.
        let mut time0_const_ports: HashMap<String, Vec<(u32, crate::ast::Span)>> =
            HashMap::default();
        for (port_idx, port) in self.module.input_port_actuals.iter().enumerate() {
            if port.actual().span == crate::ast::Span::dummy() {
                continue;
            }
            let mut actual_reads = HashSet::default();
            Self::collect_expr_reads(port.actual(), &self.module, &mut actual_reads);
            if !actual_reads.is_empty() {
                continue;
            }
            time0_const_ports
                .entry(Self::port_formal_inst(port.formal()).to_string())
                .or_default()
                .push((
                    u32::try_from(port_idx).expect("input port index exceeds u32"),
                    port.actual().span,
                ));
        }
        let mut pending_static_proxies: Vec<(usize, String, u32, bool)> = Vec::new();
        let mut next_always_pid = self.next_pid;
        let mut new_always_pids: Vec<usize> = Vec::new();
        for ab in &self.module.always_blocks {
            if matches!(
                ab.kind,
                AlwaysKind::AlwaysComb | AlwaysKind::Always | AlwaysKind::AlwaysLatch
            ) {
                let is_always_comb =
                    matches!(ab.kind, AlwaysKind::AlwaysComb | AlwaysKind::AlwaysLatch);
                reads.clear();
                writes.clear();
                if !is_always_comb {
                    SKIP_FN_BODY_READS.with(|c| c.set(true));
                }
                let (whole, _) = self.collect_stmt_reads_sized(&ab.stmt, &mut reads, &mut writes);
                SKIP_FN_BODY_READS.with(|c| c.set(false));
                // Top-prefix-strip helper: `<top>.<rest>` → `<rest>`. Used
                // to resolve hierarchical refs whose path includes the
                // top-module name (e.g. `tb.x_soc.foo`) where the signal
                // table stores top-level instance signals without that
                // prefix (`x_soc.foo`). Same fix as the cont_assign read
                // resolver above — without it, deeply-nested CPU
                // always_ff blocks that observe cross-hierarchical
                // signals via xezim's port-rewritten absolute paths
                // never get the source signal in their dep graph and
                // miss re-triggering. Symptom on E902: CPU stalls after
                // 2 instructions because the bus-arbiter always_ff
                // doesn't re-fire when its sensitivity inputs change.
                let top_prefix = format!("{}.", self.module.name);
                let resolve_one =
                    |name: &str| -> Option<usize> { self.resolve_read_name(name, &top_prefix) };
                // The block's own inlining scope is authoritative; infer from
                // the read/write sets only when it has none (top module).
                // This mirrors the edge-block path, which has preferred
                // `block.scope` for the same reason. Inference picks the first
                // scope that explains the r/w names, so with two instances of
                // one module BOTH comb blocks came back as the FIRST
                // instance's scope — `u_beta`'s block reported `u_alpha`,
                // which mis-scoped its bare names and made `%m` name the wrong
                // instance.
                let scope_hint = if !ab.scope.is_empty() {
                    Some(ab.scope.clone())
                } else {
                    self.infer_scope_from_rw_sets(&writes, &reads)
                };
                if std::env::var("XEZIM_AB_DBG").is_ok() {
                    let unresolved: Vec<&String> = reads
                        .iter()
                        .filter(|r| {
                            !self.signal_name_to_id.contains_key(r.as_str())
                                && !self
                                    .signal_name_to_id
                                    .contains_key(format!("{}.{}", self.module.name, r).as_str())
                        })
                        .collect();
                    eprintln!(
                        "[ABDBG] always-block writes={:?} reads={:?} -> scope={:?} unresolved={:?}",
                        writes, reads, scope_hint, unresolved
                    );
                }
                let wids: Vec<usize> = writes
                    .iter()
                    .filter_map(|w| resolve_one(w.as_str()))
                    .collect();
                // For comb-sensitivity purposes, exclude signals that are written by
                // this block. Loop variables and local temps are written-then-read
                // within a single execution; external re-triggering on them would
                // cause infinite settle loops (e.g. `for (j = 0; j < N; j++)` in an
                // always @* block).
                //
                // §9.2.2.2.1: the exclusion must also hold at MEMBER granularity —
                // `out = in; if (out.vld) out.f = …;` reads `out.vld`, which is not
                // string-equal to any write ("out"/"out.f") but IS a read of a
                // variable this block writes. Keeping it as a dependency makes the
                // block re-queue itself every settle pass (the pass-through write
                // then the field write commit two different values per eval), which
                // churns to the settle limit. Strip a read whose '.'-base prefix is
                // in the write set — and a bare base that is read only through
                // members this block writes (`self_written_read`), also when
                // it reads a compilation-unit variable it writes as `x`
                // through `$unit::x` (`self_written_unit_read`).
                // Packed regions are excluded before resolving backing ids
                // by the same origin collector as struct member reads (#844).
                let sens_reads: HashSet<String> = reads
                    .iter()
                    .filter(|r| {
                        !Self::self_written_read(r, &reads, &writes, &whole)
                            && !self.self_written_unit_read(r, &ab.scope, &reads, &writes, &whole)
                    })
                    .cloned()
                    .collect();
                // A bare read may resolve BOTH to a top-level signal and to
                // this block's instance-scoped one ("trig" vs "u_s.trig") —
                // the bytecode resolves scope-FIRST at runtime, so the dep
                // graph must include the scoped id or the block fires on the
                // wrong signal's change and never re-fires when its actual
                // input (fed by the port's continuous assign) settles later.
                // Register BOTH: a superset sensitivity is always safe.
                let mut rids: Vec<usize> = Vec::new();
                // Nonzero `alias_t0_kind` for collapsed input-port / identity
                // net reads of non-`always_comb` blocks (fire_time0_input_port_blocks).
                let collect_alias = !is_always_comb && !self.collapsed_port_children.is_empty();
                let mut alias_t0_reads: Vec<(usize, u8)> = Vec::new();
                let mut record_rid = |id: usize, key: &str, rids: &mut Vec<usize>| {
                    if !rids.contains(&id) {
                        rids.push(id);
                    }
                    if collect_alias {
                        let k = self.alias_t0_kind(key, id);
                        if k != 0 {
                            let pair = (id, k);
                            if !alias_t0_reads.contains(&pair) {
                                alias_t0_reads.push(pair);
                            }
                        }
                    }
                };
                let mut read_packed_segs: Vec<usize> = Vec::new();
                let mut read_sig_ranges: Vec<(usize, usize)> = Vec::new();
                let latch_names = if is_always_comb || !always_rerun_late_inputs() {
                    Vec::new()
                } else {
                    self_latch::self_latch_sources(&ab.stmt)
                };
                let mut latch_ids: Vec<usize> = Vec::new();
                for r in sens_reads.iter() {
                    let first_rid = rids.len();
                    if let Some(scope) = &scope_hint {
                        let q = format!("{}.{}", scope, r);
                        if let Some(&id) = self.signal_name_to_id.get(q.as_str()) {
                            record_rid(id, q.as_str(), &mut rids);
                        }
                    }
                    // The block's own INSTANCE scope is authoritative even
                    // when the read/write leaf inference above found nothing
                    // (e.g. every leaf is a loop variable). A port named like
                    // its connected signal ("grant" → tb `grant`) resolves at
                    // runtime to the instance's port copy `dut.grant`, which
                    // updates a settle-cascade step LATER than the top signal
                    // — without the scoped id in the dep graph the block reads
                    // one NBA application behind (a FIFO level tracker lagged
                    // its reference model by one clock).
                    if !ab.scope.is_empty() && Some(&ab.scope) != scope_hint.as_ref() {
                        let q = format!("{}.{}", ab.scope, r);
                        if let Some(&id) = self.signal_name_to_id.get(q.as_str()) {
                            record_rid(id, q.as_str(), &mut rids);
                        }
                    }
                    // Whether the read resolved: the fallbacks below are for
                    // a read that resolved nowhere. They asked only whether
                    // `rids` grew, and it does not when the signal is listed
                    // already: a struct for a member read after its whole
                    // read (`s.m` after `s`), an array's cells for its whole
                    // read after an element read, or an array that adds no
                    // id at all (a range or a packed-arena segment). Such a
                    // read went on to the upward reference below, which took
                    // the whole dotted name as one segment and came back
                    // with its first segment, the placeholder of a top-level
                    // instance (`u` of `u.s.m`). With the flag a read listed
                    // second resolves as the same read did when it came
                    // first, so the result no longer depends on the order of
                    // the reads. The placeholder was a dependency of every
                    // such block of the instance, and a settle that defers a
                    // process write re-dirties the reads of the entries it
                    // skips: it woke all of those blocks at each such write
                    // (§9.2.2.2).
                    //
                    // §23.6: an instance's or a generate block's placeholder
                    // names a scope and nothing writes it, so no path below
                    // lists it, and a match on it alone (`u.C.a`, a static
                    // property of a class declared in `u`) is no resolution:
                    // the read goes on to the fallbacks. Neither is a match
                    // on an unpacked struct that holds the member read
                    // (`a[0].q.size` on `a[0]`), whose members are signals of
                    // their own.
                    let mut hit = false;
                    // #1108, §9.2.2.2: a dotted whole unpacked-array read
                    // (`lane[0].payload` of an instance-array element,
                    // `u.mem`, `top.a`) stands for the array's element
                    // signals, as in a continuous assignment. The fallbacks
                    // below resolved it only to an enclosing scope's proxy
                    // signal, which no write dirties, so the block never ran
                    // again. A packed-arena array has no per-cell ids: the
                    // block then re-evaluates at every settle.
                    let own = (!ab.scope.is_empty()).then_some(ab.scope.as_str());
                    if let Some(war) = self.resolve_whole_array_read(
                        r,
                        &[scope_hint.as_deref(), own],
                        &top_prefix,
                    ) {
                        Self::record_whole_array_read(
                            war,
                            &mut rids,
                            &mut read_packed_segs,
                            &mut read_sig_ranges,
                        );
                        hit = true;
                    }
                    if let Some((id, key)) = self.resolve_read_name_and_key(r.as_str(), &top_prefix)
                        && !self.is_scope_placeholder(id, key)
                    {
                        let exact =
                            key == r.as_str() || r.strip_prefix(top_prefix.as_str()) == Some(key);
                        if exact || self.may_have_members(key) {
                            record_rid(id, key, &mut rids);
                            hit = exact || !self.is_unpacked_struct_holder(key);
                        }
                    }
                    // §3.12.1: `$unit::x` names the compilation-unit
                    // variable, which is stored under `x` unless a variable
                    // of the top module takes the name. No lookup above
                    // strips the prefix, so such a read had no dependency.
                    if !hit && let Some(rest) = self.unit_read_name(r.as_str()) {
                        if let Some(war) = self.resolve_whole_array_read(rest, &[], "") {
                            Self::record_whole_array_read(
                                war,
                                &mut rids,
                                &mut read_packed_segs,
                                &mut read_sig_ranges,
                            );
                            hit = true;
                        }
                        if let Some((id, key)) = self.resolve_read_name_and_key(rest, "")
                            && (key == rest || self.may_have_members(key))
                        {
                            record_rid(id, key, &mut rids);
                            hit = hit || key == rest || !self.is_unpacked_struct_holder(key);
                        }
                    }
                    // §23.8 / §23.10.1: a dotted read that resolved nowhere
                    // may be an UPWARD reference (a bound module reading its
                    // host through the host's module name — `host_mod.clk`
                    // from a monitor bound under a `host_mod` instance). Run
                    // the full hierarchical resolution anchored at the
                    // block's own scope, or the entry gets no dependency
                    // edge at all and never re-fires after time 0.
                    if !hit && r.contains('.') {
                        let span = crate::ast::Span::dummy();
                        let ident = crate::ast::expr::HierarchicalIdentifier {
                            root: None,
                            module_scoped: false,
                            path: vec![crate::ast::expr::HierPathSegment {
                                name: crate::ast::Identifier {
                                    name: r.clone(),
                                    span,
                                },
                                selects: Vec::new(),
                                scoped: false,
                            }],
                            span,
                            cached_signal_id: crate::ast::cache::SignalCache::new(None),
                            cached_resolved_name: crate::ast::cache::NameCache::new(),
                            bound: crate::ast::binding::Bound::UNSET,
                        };
                        let saved = self.name_resolve_hint.borrow().clone();
                        *self.name_resolve_hint.borrow_mut() = (!ab.scope.is_empty()).then(|| ab.scope.clone());
                        let resolved = self.resolve_hier_name(&ident);
                        *self.name_resolve_hint.borrow_mut() = saved;
                        // A result that stops short of the read's last name
                        // (`u` of `u.C.a`) is a member read of it only if it
                        // can have members.
                        let last = |n: &str| {
                            let seg = n.rsplit('.').next().unwrap_or(n);
                            seg.split('[').next().unwrap_or(seg).to_string()
                        };
                        if resolved != *r
                            && let Some(&id) = self.signal_name_to_id.get(resolved.as_ref())
                            && !self.is_scope_placeholder(id, resolved.as_ref())
                            && (last(resolved.as_ref()) == last(r.as_str())
                                || self.may_have_members(resolved.as_ref()))
                        {
                            record_rid(id, resolved.as_ref(), &mut rids);
                            hit = true;
                        }
                    }
                    if !hit && r.contains('.') {
                        let own = (!ab.scope.is_empty()).then_some(ab.scope.as_str());
                        if let Some((skey, w, s)) = self.resolve_static_read_proxy_key(
                            r.as_str(),
                            &[scope_hint.as_deref(), own],
                        ) {
                            let proxy = format!("{}{}", STATIC_PROXY_PREFIX, skey);
                            if let Some(&id) = self.signal_name_to_id.get(proxy.as_str()) {
                                if !rids.contains(&id) {
                                    rids.push(id);
                                }
                                hit = true;
                            } else {
                                pending_static_proxies.push((entries.len(), skey, w, s));
                            }
                        }
                    }
                    // A MEMBER read ("req.vld") has no signal of its own —
                    // depend on the BASE signal, mirroring the cont-assign
                    // path. Without this, a block whose ONLY reads of a
                    // struct are member-granular got NO dependency on it and
                    // never re-fired on its changes (a multi-slot queue write
                    // enable computed from req.vld/req.id missed every
                    // request; state updates silently froze). Reads whose
                    // base the block writes were already stripped above.
                    if !hit && r.contains('.') {
                        let mut base: &str = r.as_str();
                        while let Some(pos) = base.rfind('.') {
                            base = &base[..pos];
                            let mut found = false;
                            if let Some(scope) = &scope_hint {
                                let q = format!("{}.{}", scope, base);
                                if let Some(&id) = self.signal_name_to_id.get(q.as_str())
                                    && !self.is_scope_placeholder(id, q.as_str())
                                {
                                    record_rid(id, q.as_str(), &mut rids);
                                    found = true;
                                }
                            }
                            if !ab.scope.is_empty() && Some(&ab.scope) != scope_hint.as_ref() {
                                let q = format!("{}.{}", ab.scope, base);
                                if let Some(&id) = self.signal_name_to_id.get(q.as_str())
                                    && !self.is_scope_placeholder(id, q.as_str())
                                {
                                    record_rid(id, q.as_str(), &mut rids);
                                    found = true;
                                }
                            }
                            if let Some((id, key)) =
                                self.resolve_read_name_and_key(base, &top_prefix)
                                && !self.is_scope_placeholder(id, key)
                            {
                                record_rid(id, key, &mut rids);
                                found = true;
                            }
                            if found {
                                break;
                            }
                        }
                    }
                    let name = r.split_once('[').map_or(r.as_str(), |(base, _)| base);
                    if latch_names.iter().any(|n| n == name) {
                        latch_ids.extend(&rids[first_rid..]);
                    }
                }
                // §9.2.2.2.1 + §7.2: a WHOLE unpacked struct read (`l = t;`)
                // resolves to the container signal, which never changes, or
                // inside an instance to no signal at all — the members are
                // the signals that do. Depend on the member leaves, or
                // `always_comb l = t;` never re-fired after time zero.
                for r in sens_reads.iter() {
                    let scoped = [
                        scope_hint.as_ref().map(|s| format!("{s}.{r}")),
                        (!ab.scope.is_empty()).then(|| format!("{}.{}", ab.scope, r)),
                        Some(r.clone()),
                        // #1110: `top.a` names the top module's `a`.
                        r.strip_prefix(top_prefix.as_str()).map(str::to_string),
                    ];
                    for name in scoped.iter().flatten() {
                        for &lid in self.unpacked_struct_sens.get(name).into_iter().flatten() {
                            record_rid(lid, name.as_str(), &mut rids);
                        }
                    }
                }
                if !self.unpacked_struct_sens.is_empty() {
                    for i in 0..rids.len() {
                        if let Some(leaves) =
                            self.unpacked_struct_sens.get(self.name_for_id(rids[i]))
                        {
                            for &id in leaves {
                                if !rids.contains(&id) {
                                    rids.push(id);
                                }
                            }
                        }
                    }
                }
                if std::env::var("XEZIM_DUMP_COMB_SENS").is_ok() {
                    let names: Vec<&str> = rids.iter().map(|&id| self.name_for_id(id)).collect();
                    eprintln!(
                        "[COMB-SENS] scope='{}' reads={:?} writes={:?} sens_reads={:?} rids={:?}",
                        ab.scope, reads, writes, sens_reads, names
                    );
                }
                // Unresolved reads in always @* are usually parameters, genvars,
                // typedefs, or loop-local integer variables — none of which change
                // at runtime. Don't mark the block as has_unresolved_reads for
                // those cases; it causes the block to fire every settle iteration
                // and can produce infinite settle loops when the block itself
                // writes temporary variables (loop indices, scratch regs).
                // The exception is a read of a memory cell stored without an
                // element name (packed arena, unnamed bulk array): it changes
                // at run time but no dependency edge can name it, so the block
                // re-evaluates on every settle — the way a continuous assign
                // reading one is tracked (§10.3; `packed_store` keeps such
                // settles running).
                let has_unresolved_reads = sens_reads
                    .iter()
                    .any(|r| self.read_names_unnamed_cell(r, scope_hint.as_deref(), &ab.scope));
                // Try bytecode-compiling the comb always block. On success
                // the settle path skips exec_statement entirely and runs
                // the flat Insn stream via exec_insns.
                let item = {
                    let mut compiler = super::bytecode::BytecodeCompiler::new(
                        &self.signal_name_to_id,
                        &self.signal_signed,
                        &self.signal_widths,
                        &self.module.arrays,
                        &self.widths,
                    );
                    compiler.set_unpacked_structs(&self.unpacked_struct_leaves);
                    compiler.set_scope_hint(scope_hint.clone());
                    compiler.set_pkg_enum_consts(&self.pkg_enum_consts);
                    compiler.set_tasks(&self.module.tasks);
                    compiler.set_functions(&self.module.functions);
                    compiler.set_deferred_callables(
                        &self.module.deferred_function_bodies,
                        &self.module.deferred_task_bodies,
                        &self.module.packages,
                    );
                    compiler.set_params(&self.module.parameters);
                    compiler.set_param_leaf_idx(self.param_leaf_index());
                    compiler.set_cast_widths(&self.cast_widths);
                    compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
                    compiler.set_packed_elem_widths(&self.module.packed_signal_elem_widths);
                    compiler.set_typedefs(&self.module.typedefs, &self.module.typedef_elem_widths);
                    compiler.set_typedef_types(&self.module.typedef_types);
                    compiler.set_assoc_elem_widths(&self.module.assoc_elem_widths);
                    compiler.set_assoc_arrays(&self.module.associative_arrays);
                    compiler.set_packed_full_dims(&self.module.packed_full_dims);
                    Self::set_pattern_type_tables(&self.module, &mut compiler);
                    compiler.set_multi_dim_arrays(&self.multi_dim_array_names);
                    compiler.set_arrays_2d(&self.module.arrays_2d);
                    compiler.set_collection_denies(
                        &self.module.dynamic_arrays,
                        &self.module.queue_vars,
                    );
                    compiler.set_array_first_id(&self.array_first_id);
                    compiler.set_array_nd_first_id(&self.array_nd_first_id);
                    compiler.set_string_signals(&self.module.string_signals);
                    compiler.set_signal_real(&self.signal_real);
                    compiler.set_signal_two_state(&self.signal_two_state);
                    compiler.top_module_name = Some(self.module.name.clone());
                    // Enable AST fallback so partially-unsupported constructs
                    // compile to StmtFallback insns instead of failing the
                    // whole block. Simple parts still benefit from bytecode
                    // signal-ID pre-resolution.
                    compiler.set_ast_fallback(true);
                    compiler.set_comb_block(true);
                    if compiler.compile_stmt(&ab.stmt) {
                        CombItem::CompiledAlwaysBlock {
                            compiled: compiler.finish(),
                            is_always_comb,
                        }
                    } else {
                        CombItem::AlwaysBlock {
                            stmt: Box::new(ab.stmt.clone()),
                            is_always_comb,
                        }
                    }
                };
                let _is_pure_observer = wids.is_empty();
                // §9.2.2.2: see `time0_effects`.
                let ab_time0_effects = is_always_comb
                    && self.t0_stmt_has_effects(
                        &ab.stmt,
                        scope_hint.as_deref(),
                        &super::time0_effects::T0Frame::block(&ab.stmt),
                        &mut t0_effects,
                    );
                let mut rids = rids;
                let mut wids = wids;
                rids.shrink_to_fit();
                wids.shrink_to_fit();
                alias_t0_reads.shrink_to_fit();
                let self_latch = self_latch::self_latch_of(&rids, &latch_ids);
                let time0_const_port_reads = if is_always_comb {
                    None
                } else {
                    scope_hint
                        .as_deref()
                        .map(|s| s.strip_prefix(top_prefix.as_str()).unwrap_or(s))
                        .and_then(|inst| time0_const_ports.get(inst))
                        .and_then(|ports| {
                            let mut hits = Vec::new();
                            super::elaborate::for_each_stmt_expr(&ab.stmt, &mut |e| {
                                super::elaborate::for_each_sub_expr(e, &mut |x| {
                                    for &(port_idx, span) in ports {
                                        if x.span == span && !hits.contains(&port_idx) {
                                            hits.push(port_idx);
                                        }
                                    }
                                });
                            });
                            (!hits.is_empty()).then(|| Box::new(hits))
                        })
                };
                let always_pid = next_always_pid;
                next_always_pid += 1;
                new_always_pids.push(always_pid);
                entries.push(CombEntry {
                    item,
                    cold: Box::new(CombEntryCold {
                        rhs_time_scope: Some(Arc::from(ab.scope.as_str())),
                        scope_hint,
                        read_signal_ids: rids.into_iter().map(signal_id_u32).collect(),
                        write_signal_ids: wids.into_iter().map(signal_id_u32).collect(),
                        span: ab.stmt.span,
                        cov: None,
                        time0_effects: ab_time0_effects,
                        alias_t0_reads: (!alias_t0_reads.is_empty())
                            .then(|| Box::new(alias_t0_reads)),
                        time0_const_port_reads,
                        read_packed_segs,
                        read_sig_ranges,
                        always_pid: Some(always_pid),
                        self_latch,
                    }),
                    has_unresolved_reads,
                    // §9.2.2.1: a level-only `always @(sensitivity)` block
                    // suspends at its event control initially and runs only on
                    // a sensitivity CHANGE — declaration init is not an event
                    // (§6.8). xezim routes such blocks through the comb-settle
                    // path, which would fire them once at t0 against their X
                    // init. For a block that WRITES a signal this is
                    // observationally harmless (X-in -> X-out, recomputed on
                    // the first real change), so keep firing it (combinational
                    // modeling relies on t0 settle). For a pure OBSERVER
                    // (no signal write: `always @(y) $display(...)`) or one
                    // that can $finish, the t0 fire is a spurious side effect a
                    // reference simulator does not produce — defer it.
                    // §9.2.2.1/§9.2.2.2.2: a PLAIN `always` (star or list)
                    // suspends at its event control first — it does NOT run
                    // at time 0; only always_comb/always_latch do. The old
                    // compromise fired writer blocks at t0 anyway; the
                    // reference leaves their outputs X until a real input
                    // change, and now so do we.
                    defer_at_time0: !is_always_comb,
                });
            }
        }
        self.next_pid = next_always_pid;
        for p in new_always_pids {
            self.mark_always_block_pid(p);
        }
        for (eidx, skey, w, s) in pending_static_proxies {
            let (id, added) = self.ensure_static_proxy_id(&skey, w, s);
            dynamic_static_proxy_added |= added;
            let rids = &mut entries[eidx].cold.read_signal_ids;
            let id_u32 = signal_id_u32(id);
            if !rids.contains(&id_u32) {
                rids.push(id_u32);
            }
        }

        // Add UDPs before ordering so library-cell chains participate in the
        // same writer-before-reader schedule as continuous assignments.
        self.build_udp_entries(&mut entries);
        self.build_timing_check_entries(&mut entries);
        self.push_timing_watch_entries(&mut entries);
        // Stateful and generic UDP runtimes have observable initialization and
        // event ordering. Keep their established post-combinational position;
        // only proven-pure fused gates participate in the topological pass.
        // Timing checks ride along, so a `&&&` condition reads settled logic.
        let mut deferred_udp_entries = Vec::new();
        let mut orderable_entries = Vec::with_capacity(entries.len());
        for entry in entries.drain(..) {
            if matches!(
                entry.item,
                CombItem::Udp { .. } | CombItem::UdpBatch { .. } | CombItem::TimingCheck { .. }
            ) {
                deferred_udp_entries.push(entry);
            } else {
                orderable_entries.push(entry);
            }
        }
        entries = orderable_entries;

        // Topologically reorder `entries` so that writers come before readers
        // where possible. This collapses feedforward chains to 1 settle iter.
        // Cycles are broken arbitrarily; feedback still needs multi-iter.
        let num_signals = self.signal_table.len();
        entries = if std::env::var_os("XEZIM_COMPILE_PHASES").is_some() {
            self.order_comb_entries::<true>(entries, num_signals)
        } else {
            self.order_comb_entries::<false>(entries, num_signals)
        };
        entries.extend(deferred_udp_entries);
        self_latch::set_self_latch_cone(&mut entries);

        // Collapse replicated exact-width copies with a common source into a
        // single worklist entry. Only single-writer destinations qualify: a
        // multiply-driven destination can depend on procedural ordering and
        // must retain its original entry position. Four copies is the minimum
        // that amortizes the boxed destination list and fanout dispatch.
        let mut writer_counts = vec![0u32; num_signals];
        for entry in &entries {
            for &dst in &entry.cold.write_signal_ids {
                let dst = dst as usize;
                if dst < writer_counts.len() {
                    writer_counts[dst] = writer_counts[dst].saturating_add(1);
                }
            }
        }
        let mut copies_by_src: HashMap<usize, Vec<(usize, usize)>> = HashMap::default();
        for (eidx, entry) in entries.iter().enumerate() {
            if let CombItem::FastDirectCopy { dst_id, src_id } = &entry.item {
                if dst_id != src_id && writer_counts.get(*dst_id).copied() == Some(1) {
                    copies_by_src
                        .entry(*src_id)
                        .or_default()
                        .push((eidx, *dst_id));
                }
            }
        }
        let mut fanout_replacement: Vec<Option<(usize, Box<[usize]>)>> = vec![None; entries.len()];
        let mut fanout_skip = vec![false; entries.len()];
        let mut fanout_groups = 0usize;
        let mut fanout_copies = 0usize;
        for (src_id, copies) in copies_by_src {
            if copies.len() < 4 {
                continue;
            }
            let first = copies[0].0;
            let dst_ids: Vec<usize> = copies.iter().map(|(_, dst)| *dst).collect();
            for &(eidx, _) in copies.iter().skip(1) {
                fanout_skip[eidx] = true;
            }
            fanout_groups += 1;
            fanout_copies += dst_ids.len();
            fanout_replacement[first] = Some((src_id, dst_ids.into_boxed_slice()));
        }
        if fanout_groups != 0 {
            let mut grouped = Vec::with_capacity(entries.len() - fanout_copies + fanout_groups);
            for (eidx, mut entry) in entries.into_iter().enumerate() {
                if fanout_skip[eidx] {
                    continue;
                }
                if let Some((src_id, dst_ids)) = fanout_replacement[eidx].take() {
                    entry.cold.read_signal_ids.clear();
                    entry.cold.read_signal_ids.push(signal_id_u32(src_id));
                    entry.cold.write_signal_ids.clear();
                    entry.cold.write_signal_ids.extend(dst_ids.iter().map(|&x| signal_id_u32(x)));
                    entry.has_unresolved_reads = false;
                    entry.cold.scope_hint = None;
                    entry.item = CombItem::FastDirectFanout { src_id, dst_ids };
                }
                grouped.push(entry);
            }
            entries = grouped;
            sim_dbg_eprintln!(
                "[OPT] grouped {} direct copies into {} fanout entries",
                fanout_copies,
                fanout_groups
            );
        }

        writer_counts.fill(0);
        for entry in &entries {
            for &dst in &entry.cold.write_signal_ids {
                let dst = dst as usize;
                if dst < writer_counts.len() {
                    writer_counts[dst] = writer_counts[dst].saturating_add(1);
                }
            }
        }
        let mut bufs_by_src: HashMap<(u32, u32, bool), Vec<(usize, BitRef)>> = HashMap::default();
        for (eidx, entry) in entries.iter().enumerate() {
            if let CombItem::FusedGate {
                op: FusedGate::Buf1 { dst, src, invert },
            } = &entry.item
            {
                let dst_id = dst.sig_id as usize;
                if *dst != *src && writer_counts.get(dst_id).copied() == Some(1) {
                    bufs_by_src
                        .entry((src.sig_id, src.bit, *invert))
                        .or_default()
                        .push((eidx, *dst));
                }
            }
        }
        let mut buf_replacement: Vec<Option<(BitRef, Box<[BitRef]>, bool)>> =
            vec![None; entries.len()];
        let mut buf_skip = vec![false; entries.len()];
        let mut buf_groups = 0usize;
        let mut buf_copies = 0usize;
        for ((sig_id, bit, invert), copies) in bufs_by_src {
            if copies.len() < 4 {
                continue;
            }
            let first = copies[0].0;
            let dsts: Vec<BitRef> = copies.iter().map(|(_, dst)| *dst).collect();
            for &(eidx, _) in copies.iter().skip(1) {
                buf_skip[eidx] = true;
            }
            buf_groups += 1;
            buf_copies += dsts.len();
            buf_replacement[first] =
                Some((BitRef { sig_id, bit }, dsts.into_boxed_slice(), invert));
        }
        if buf_groups != 0 {
            let mut grouped = Vec::with_capacity(entries.len() - buf_copies + buf_groups);
            for (eidx, mut entry) in entries.into_iter().enumerate() {
                if buf_skip[eidx] {
                    continue;
                }
                if let Some((src, dsts, invert)) = buf_replacement[eidx].take() {
                    entry.cold.read_signal_ids.clear();
                    entry.cold.read_signal_ids.push(src.sig_id);
                    entry.cold.write_signal_ids.clear();
                    entry
                        .cold
                        .write_signal_ids
                        .extend(dsts.iter().map(|dst| dst.sig_id));
                    entry.has_unresolved_reads = false;
                    entry.cold.scope_hint = None;
                    entry.item = CombItem::FusedBufFanout { src, dsts, invert };
                }
                grouped.push(entry);
            }
            entries = grouped;
            sim_dbg_eprintln!(
                "[OPT] grouped {} fused buffers into {} fanout entries",
                buf_copies,
                buf_groups
            );
        }

        // Batch AND/NAND gates with a frequently shared operand. This is the
        // structural form of a clock-gate bank (`gclk_i = clk & enable_i`),
        // but the transformation is valid for arbitrary one-bit logic and
        // therefore needs no hierarchy or signal-name heuristic.
        let mut and_operand_uses: HashMap<BitRef, usize> = HashMap::default();
        for entry in &entries {
            if let CombItem::FusedGate {
                op:
                    FusedGate::Bin2 {
                        dst,
                        a,
                        b,
                        op: GateBin::And,
                        ..
                    },
            } = &entry.item
            {
                if dst != a
                    && dst != b
                    && a != b
                    && writer_counts.get(dst.sig_id as usize).copied() == Some(1)
                {
                    *and_operand_uses.entry(*a).or_default() += 1;
                    *and_operand_uses.entry(*b).or_default() += 1;
                }
            }
        }
        let mut and_groups: HashMap<(BitRef, bool), Vec<(usize, FusedAndBranch)>> =
            HashMap::default();
        for (eidx, entry) in entries.iter().enumerate() {
            if let CombItem::FusedGate {
                op:
                    FusedGate::Bin2 {
                        dst,
                        a,
                        b,
                        op: GateBin::And,
                        invert,
                    },
            } = &entry.item
            {
                if dst == a
                    || dst == b
                    || a == b
                    || writer_counts.get(dst.sig_id as usize).copied() != Some(1)
                {
                    continue;
                }
                let a_uses = and_operand_uses.get(a).copied().unwrap_or(0);
                let b_uses = and_operand_uses.get(b).copied().unwrap_or(0);
                let (common, other) = if a_uses >= b_uses { (*a, *b) } else { (*b, *a) };
                and_groups
                    .entry((common, *invert))
                    .or_default()
                    .push((eidx, FusedAndBranch { dst: *dst, other }));
            }
        }
        let mut and_replacement: Vec<Option<(BitRef, Box<[FusedAndBranch]>, bool)>> =
            vec![None; entries.len()];
        let mut and_skip = vec![false; entries.len()];
        let mut and_batch_count = 0usize;
        let mut and_gate_count = 0usize;
        for ((common, invert), branches) in and_groups {
            if branches.len() < 4 {
                continue;
            }
            let first = branches[0].0;
            let packed: Vec<FusedAndBranch> = branches.iter().map(|(_, branch)| *branch).collect();
            for &(eidx, _) in branches.iter().skip(1) {
                and_skip[eidx] = true;
            }
            and_batch_count += 1;
            and_gate_count += packed.len();
            and_replacement[first] = Some((common, packed.into_boxed_slice(), invert));
        }
        if and_batch_count != 0 {
            let mut grouped = Vec::with_capacity(entries.len() - and_gate_count + and_batch_count);
            for (eidx, mut entry) in entries.into_iter().enumerate() {
                if and_skip[eidx] {
                    continue;
                }
                if let Some((common, branches, invert)) = and_replacement[eidx].take() {
                    entry.cold.read_signal_ids.clear();
                    entry.cold.read_signal_ids.push(common.sig_id);
                    for branch in branches.iter() {
                        let id = branch.other.sig_id;
                        if !entry.cold.read_signal_ids.contains(&id) {
                            entry.cold.read_signal_ids.push(id);
                        }
                    }
                    entry.cold.write_signal_ids.clear();
                    entry
                        .cold
                        .write_signal_ids
                        .extend(branches.iter().map(|branch| branch.dst.sig_id));
                    entry.has_unresolved_reads = false;
                    entry.cold.scope_hint = None;
                    entry.item = CombItem::FusedAndFanout {
                        common,
                        branches,
                        invert,
                    };
                }
                grouped.push(entry);
            }
            entries = grouped;
            sim_dbg_eprintln!(
                "[OPT] grouped {} fused AND/NAND gates into {} shared-input batches",
                and_gate_count,
                and_batch_count
            );
        }

        // A constant source slice assigned directly to an equally sized
        // destination slice does not need a VM register. Use the existing
        // four-state vector path so the read, partial write, observers, and
        // dependency propagation happen in one entry operation. Restrict the
        // first rollout to descending, at-most-word-sized ranges; those are
        // the common bus-lane form and require no bit-order transformation.
        if matches!(std::env::var("XEZIM_RANGE_COPY").as_deref(), Ok("1")) {
            use super::bytecode::Insn as I;

            let mut lowered = 0usize;
            for entry in entries.iter_mut() {
                if entry.has_unresolved_reads || entry.defer_at_time0 {
                    continue;
                }
                let CombItem::CompiledContAssign { compiled } = &entry.item else {
                    continue;
                };
                let [
                    I::LoadSignalRange(bx1),
                    I::BlockingAssignRange(bx2_r),
                ] = compiled.instructions.as_slice()
                else {
                    continue;
                };
                let (reg, src, src_hi, src_lo) =
                    (&bx1.dest, &bx1.signal_id, &bx1.left, &bx1.right);
                let (dst, dst_hi, dst_lo, value_reg) =
                    (&bx2_r.signal_id, &bx2_r.hi, &bx2_r.lo, &bx2_r.value_reg);
                if reg != value_reg || src_hi < src_lo || dst_hi < dst_lo {
                    continue;
                }
                let src_width = src_hi - src_lo + 1;
                let dst_width = dst_hi - dst_lo + 1;
                if src_width != dst_width || src_width == 0 || src_width > 64 {
                    continue;
                }
                let src_id = *src as usize;
                let dst_id = *dst as usize;
                if self.signal_widths.get(src_id).is_none_or(|&w| *src_hi >= w)
                    || self
                        .signal_widths
                        .get(dst_id)
                        .is_none_or(|&w| w > 64 || *dst_hi >= w)
                    || self.signal_real.get(src_id).copied().unwrap_or(false)
                    || self.signal_real.get(dst_id).copied().unwrap_or(false)
                    || self.signal_two_state.get(dst_id).copied().unwrap_or(false)
                    || self.sdf_delays.get(dst_id).copied().unwrap_or(0) != 0
                {
                    continue;
                }
                let overlaps = src_id == dst_id && *src_lo <= *dst_hi && *dst_lo <= *src_hi;
                if overlaps {
                    continue;
                }
                entry.item = CombItem::VectorGate {
                    op: VectorGate::Buf {
                        dst: VectorRef {
                            sig_id: *dst,
                            lo: *dst_lo,
                        },
                        src: VectorRef {
                            sig_id: *src,
                            lo: *src_lo,
                        },
                        width: src_width as u8,
                        invert: false,
                    },
                };
                lowered += 1;
            }
            eprintln!(
                "[RANGE-COPY] lowered {} constant-range assignments",
                lowered
            );
        }

        // Amalgamate straight-line compiled cont-assigns that share one read
        // set (typically the N same-shape port connects of N instances all
        // fed by one testbench net). One worklist dispatch then evaluates the
        // whole wave via a single concatenated instruction stream instead of
        // N pops + N exec setups. Members are independent by construction:
        // identical read sets and no member writing into the shared read set
        // means no member observes another's output, so concatenation order
        // (ascending entry index) cannot change the fixpoint.
        {
            let mut ca_groups: HashMap<Vec<u32>, Vec<usize>> = HashMap::default();
            for (eidx, e) in entries.iter().enumerate() {
                let CombItem::CompiledContAssign { compiled } = &e.item else {
                    continue;
                };
                if e.has_unresolved_reads || e.cold.read_signal_ids.is_empty() {
                    continue;
                }
                // Straight-line only: no branch targets to rebase, and no AST
                // fallbacks (those would need per-member scope hints). Every
                // branch form counts, the fused compare-and-branch and the
                // jump tables included: a member's targets are relative to
                // its own first instruction, so a later member's branch would
                // land in the first member's body (#1284: four inlined
                // `if (k > N) k = N;` taps looped there for ever).
                use super::bytecode::Insn as I;
                if compiled.instructions.iter().any(|i| {
                    i.is_branch()
                        || matches!(
                            i,
                            I::StmtFallback(..)
                                | I::EvalExprFallback(..)
                                | I::TimeRead(..)
                                | I::RealMath(..)
                                | I::NbaAssignDelayedReg(..)
                                | I::FormatWrite(..)
                                | I::LoadDynElem(..)
                                | I::QueuePop(..)
                                | I::StoreDynElem(..)
                                | I::AssertImm(..)
                                | I::QualViolation(..)
                                | I::QualCheck(..)
                        )
                }) {
                    continue;
                }
                if e.cold
                    .write_signal_ids
                    .iter()
                    .any(|w| e.cold.read_signal_ids.contains(w))
                {
                    continue;
                }
                let mut key = e.cold.read_signal_ids.clone();
                key.sort_unstable();
                key.dedup();
                ca_groups.entry(key).or_default().push(eidx);
            }
            let mut batches: Vec<Vec<usize>> =
                ca_groups.into_values().filter(|v| v.len() >= 4).collect();
            // Deterministic order regardless of map iteration.
            batches.sort_unstable_by_key(|v| v[0]);
            if !batches.is_empty() {
                let mut ca_skip = vec![false; entries.len()];
                let mut ca_batch_members = 0usize;
                for members in &batches {
                    let first = members[0];
                    let mut combined = match &entries[first].item {
                        CombItem::CompiledContAssign { compiled } => compiled.clone(),
                        _ => unreachable!("filtered above"),
                    };
                    let mut writes = entries[first].cold.write_signal_ids.clone();
                    for &m in &members[1..] {
                        let CombItem::CompiledContAssign { compiled } = &entries[m].item else {
                            unreachable!("filtered above")
                        };
                        combined
                            .instructions
                            .extend(compiled.instructions.iter().cloned());
                        combined.num_regs = combined.num_regs.max(compiled.num_regs);
                        for &w in &entries[m].cold.write_signal_ids {
                            if !writes.contains(&w) {
                                writes.push(w);
                            }
                        }
                        ca_skip[m] = true;
                    }
                    ca_batch_members += members.len();
                    entries[first].item = CombItem::CompiledContAssign { compiled: combined };
                    entries[first].cold.write_signal_ids = writes;
                }
                let batch_count = batches.len();
                let mut grouped =
                    Vec::with_capacity(entries.len() + batch_count - ca_batch_members);
                for (eidx, entry) in entries.into_iter().enumerate() {
                    if !ca_skip[eidx] {
                        grouped.push(entry);
                    }
                }
                entries = grouped;
                sim_dbg_eprintln!(
                    "[OPT] amalgamated {} compiled cont-assigns into {} shared-read batches",
                    ca_batch_members,
                    batch_count
                );
            }
        }

        // Chain fusion: A writes s; B is s's ONLY comb reader and A its only
        // writer — merge B's body into A's entry so the s hop skips the
        // whole dispatch round trip (write -> mark dirty -> worklist ->
        // re-dispatch). The ibex cone census: 51.8% of entries sit on such
        // chains; fusing removes ~32% of entry dispatches. `s` is still
        // WRITTEN (edge blocks / waiters / VCD see it); only its comb-CSR
        // hop disappears, because the merged entry's read set drops `s`.
        // B re-runs whenever A fires even if `s` did not change — comb
        // bodies are idempotent, so that trades a possible extra eval for
        // the dispatch. OPT-IN (XEZIM_FUSE_CHAINS=1): measured on ibex the
        // guarded merge is timing-neutral-to-slightly-negative — the
        // dispatch-plan cache already collected the cheap dispatches, and
        // the safety guards (no sens widening, no feedback; the unguarded
        // form was 11x SLOWER from union-sensitivity over-triggering)
        // exclude most census candidates. Kept for designs with long
        // pass-through chains.
        if matches!(std::env::var("XEZIM_FUSE_CHAINS").as_deref(), Ok("1")) {
            let n = entries.len();
            // An entry with unresolved reads re-runs every settle pass; the
            // merged entry would drop that flag for its absorbed members.
            let latch_cone = self_latch::self_latch_cone_signals(&entries);
            let mergeable = |e: &CombEntry| {
                !e.has_unresolved_reads
                    && e.cold.self_latch.is_none()
                    && !e
                        .cold
                        .write_signal_ids
                        .iter()
                        .any(|w| latch_cone.contains(w))
                    && matches!(
                        e.item,
                        CombItem::CompiledContAssign { .. } | CombItem::CompiledAlwaysBlock { .. }
                    )
                    && !match &e.item {
                        CombItem::CompiledContAssign { compiled }
                        | CombItem::CompiledAlwaysBlock { compiled, .. } => {
                            compiled.has_fallback
                                || compiled.instructions.iter().any(|i| {
                                    matches!(
                                        i,
                                        // A delayed store schedules lazily; the
                                        // fused chain would drop the linking
                                        // write and mis-schedule it.
                                        super::bytecode::Insn::BlockingAssignDelayed(..)
                                            | super::bytecode::Insn::BlockingAssignDelayedReg(..)
                                            | super::bytecode::Insn::BlockingAssignDelayedSliceReg(
                                                ..
                                            )
                                    )
                                })
                        }
                        _ => false,
                    }
            };
            // Classes never mix, as in region fusion below: a continuous
            // assign runs at time 0 while a plain `always @(...)` waits for
            // its first event (§9.2.2.1, §10.3.2), and the merged entry keeps
            // only the head's kind and `defer_at_time0`.
            let class = |e: &CombEntry| match &e.item {
                CombItem::CompiledAlwaysBlock { is_always_comb, .. } => {
                    (1u8 + u8::from(!*is_always_comb), e.defer_at_time0)
                }
                _ => (0u8, e.defer_at_time0),
            };
            // writer/reader maps over COMB entries only.
            let mut writer: HashMap<u32, Option<usize>> = HashMap::default();
            for (i, e) in entries.iter().enumerate() {
                for &w in &e.cold.write_signal_ids {
                    writer.entry(w).and_modify(|v| *v = None).or_insert(Some(i));
                }
            }
            let mut readers: HashMap<u32, Vec<usize>> = HashMap::default();
            for (i, e) in entries.iter().enumerate() {
                for &r in &e.cold.read_signal_ids {
                    readers.entry(r).or_default().push(i);
                }
            }
            // next[a] = (b, link_signal) when a's write s links uniquely to b.
            let mut next: Vec<Option<(usize, u32)>> = vec![None; n];
            let mut has_pred: Vec<bool> = vec![false; n];
            for (i, e) in entries.iter().enumerate() {
                if !mergeable(&entries[i]) {
                    continue;
                }
                let mut link: Option<(usize, u32)> = None;
                let mut ok = true;
                for &sw in &e.cold.write_signal_ids {
                    let rs = readers.get(&sw).map(|v| v.as_slice()).unwrap_or(&[]);
                    let uniq: Vec<usize> = {
                        let mut u: Vec<usize> = rs.iter().copied().filter(|&r| r != i).collect();
                        u.sort_unstable();
                        u.dedup();
                        u
                    };
                    if uniq.len() == 1 {
                        let b = uniq[0];
                        if writer.get(&sw) == Some(&Some(i))
                            && mergeable(&entries[b])
                            && class(&entries[b]) == class(e)
                            && !entries[b].cold.write_signal_ids.contains(&sw)
                        {
                            match link {
                                None => link = Some((b, sw)),
                                // Two write signals both linking to the SAME
                                // successor is fine; different successors is
                                // not a simple chain — skip.
                                Some((pb, _)) if pb == b => {}
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                    } else if !uniq.is_empty() {
                        // A write with multiple comb readers keeps its normal
                        // dispatch; it does not block linking via another
                        // single-reader write, but B must see EVERY A-write it
                        // reads through the merge, which the union handles.
                    }
                }
                if ok {
                    if let Some((b, sw)) = link {
                        if b != i {
                            next[i] = Some((b, sw));
                        }
                    }
                }
            }
            for &nx in next.iter() {
                if let Some((b, _)) = nx {
                    has_pred[b] = true;
                }
            }
            // A successor with TWO predecessors would be duplicated into
            // both — disallow: only keep a link when it is b's only one.
            {
                let mut pred_count = vec![0u32; n];
                for &nx in next.iter() {
                    if let Some((b, _)) = nx {
                        pred_count[b] += 1;
                    }
                }
                for slot in next.iter_mut() {
                    if let Some((b, _)) = *slot {
                        if pred_count[b] > 1 {
                            *slot = None;
                        }
                    }
                }
                has_pred = vec![false; n];
                for &nx in next.iter() {
                    if let Some((b, _)) = nx {
                        has_pred[b] = true;
                    }
                }
            }
            let mut absorbed = vec![false; n];
            let mut n_links = 0usize;
            for head in 0..n {
                if has_pred[head] || next[head].is_none() || absorbed[head] {
                    continue;
                }
                // Walk the chain from its head, absorbing successors.
                let mut cur = head;
                let mut in_chain: HashSet<usize> = HashSet::default();
                in_chain.insert(head);
                while let Some((b, sw)) = next[cur] {
                    if absorbed[b] || in_chain.contains(&b) {
                        break;
                    }
                    // GUARDS (the unguarded merge measured 11x SLOWER on
                    // ibex: union sensitivity made every B-input change run
                    // A+B, and B->A feedback re-triggered merged entries):
                    //  1. no sens widening — B's other reads must already be
                    //     in the head's read set, so the merged entry fires
                    //     exactly when the head fired before;
                    //  2. no feedback — nothing B writes may be read by the
                    //     merged entry.
                    {
                        let he = &entries[head];
                        let be = &entries[b];
                        let widen = be
                            .cold
                            .read_signal_ids
                            .iter()
                            .any(|r| *r != sw && !he.cold.read_signal_ids.contains(r));
                        let feedback = be.cold.write_signal_ids.iter().any(|w| {
                            he.cold.read_signal_ids.contains(w)
                                || be.cold.read_signal_ids.contains(w)
                        });
                        if widen || feedback {
                            break;
                        }
                    }
                    // Merge b into head.
                    let (b_compiled, b_reads, b_writes) = {
                        let be = &entries[b];
                        let c = match &be.item {
                            CombItem::CompiledContAssign { compiled }
                            | CombItem::CompiledAlwaysBlock { compiled, .. } => compiled.clone(),
                            _ => break,
                        };
                        (
                            c,
                            be.cold.read_signal_ids.clone(),
                            be.cold.write_signal_ids.clone(),
                        )
                    };
                    {
                        let he = &mut entries[head];
                        let hc = match &mut he.item {
                            CombItem::CompiledContAssign { compiled }
                            | CombItem::CompiledAlwaysBlock { compiled, .. } => compiled,
                            _ => unreachable!(),
                        };
                        // B's branch targets are relative to its own first
                        // instruction: relocate them past the head's body,
                        // or a guard or loop in B jumps back into the head
                        // (wrong values, or a loop that never ends: #1284).
                        let off = hc.instructions.len() as u32;
                        hc.instructions
                            .extend(b_compiled.instructions.iter().map(|i| {
                                let mut i = i.clone();
                                i.offset_branch_targets(off);
                                i
                            }));
                        hc.num_regs = hc.num_regs.max(b_compiled.num_regs);
                        hc.has_fallback |= b_compiled.has_fallback;
                        for r in b_reads {
                            if r != sw && !he.cold.read_signal_ids.contains(&r) {
                                he.cold.read_signal_ids.push(r);
                            }
                        }
                        for w in b_writes {
                            if !he.cold.write_signal_ids.contains(&w) {
                                he.cold.write_signal_ids.push(w);
                            }
                        }
                    }
                    absorbed[b] = true;
                    in_chain.insert(b);
                    n_links += 1;
                    cur = b;
                }
            }
            if n_links > 0 {
                let mut kept = Vec::with_capacity(n - n_links);
                for (i, entry) in entries.into_iter().enumerate() {
                    if !absorbed[i] {
                        kept.push(entry);
                    }
                }
                entries = kept;
                sim_dbg_eprintln!(
                    "[OPT] chain-fused {} comb entries into their producers",
                    n_links
                );
            }
        }

        // Dead-cone census (XEZIM_DEAD_CENSUS=1, analysis-only). Their
        // hanging-logic elimination is a default, production-grade pass in the
        // reference simulator
        // and xezim has no equivalent. Count comb entries whose outputs
        // nothing observable reads, closed transitively.
        //
        // CAVEAT, stated in the output: reads from PROCESS/AST code (initial
        // blocks, delayed always, tasks, $display args) and from dump/VPI are
        // not modelled here, so this is an UPPER BOUND. It exists to decide
        // whether a precise implementation is worth building.
        if std::env::var("XEZIM_DEAD_CENSUS").is_ok() {
            use super::bytecode::Insn as DI;
            let mut observed: std::collections::HashSet<usize> = std::collections::HashSet::new();
            let mut opaque = 0usize;
            for (bi, cb) in self.compiled_edge_blocks.iter().enumerate() {
                if let Some(b) = self.edge_blocks.get(bi) {
                    for t in &b.resolved_sensitivities {
                        observed.insert(t.signal_id);
                    }
                }
                match cb {
                    None => opaque += 1,
                    Some(cb) if cb.has_fallback => opaque += 1,
                    Some(cb) => {
                        for ins in cb.instructions.iter() {
                            match ins {
                                DI::LoadSignal(_, sig) => {
                                    observed.insert(*sig as usize);
                                }, DI::LoadSignalSigned(_, sig) => {
                                    observed.insert(*sig as usize);
                                }, DI::LoadSignalBit(_, sig, _) => {
                                    observed.insert(*sig as usize);
                                }, DI::LoadSignalRange(b_load_signal_range) => { let (_, sig, _, _) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right); {
                                    observed.insert(*sig as usize);
                                } }, DI::BranchIfSignalFalse(sig, _, _) => {
                                    observed.insert(*sig as usize);
                                }
                                DI::NbaAssignArrayRead(b_nba_assign_array_read) => {let (_, _, idx, _) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width);
                                    observed.insert(*idx as usize);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            let mut alive: Vec<bool> = vec![true; entries.len()];
            let mut dead_rounds = 0usize;
            for _round in 0..32 {
                let mut reads: std::collections::HashSet<usize> = observed.clone();
                for (i, e) in entries.iter().enumerate() {
                    if !alive[i] {
                        continue;
                    }
                    for &r in &e.cold.read_signal_ids {
                        reads.insert(r as usize);
                    }
                }
                let mut changed = false;
                for (i, e) in entries.iter().enumerate() {
                    if !alive[i] || e.cold.write_signal_ids.is_empty() {
                        continue;
                    }
                    if e.cold.write_signal_ids.iter().all(|&w| !reads.contains(&(w as usize))) {
                        alive[i] = false;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
                dead_rounds += 1;
            }
            let dead = alive.iter().filter(|a| !**a).count();
            eprintln!(
                "[DEAD-CENSUS] reader-visibility probe: initial_blocks={} always_blocks={} pending_initial={} pending_always={} tasks={} fns={} | dumps vcd={} fst={} xtrace={}",
                self.module.initial_blocks.len(),
                self.module.always_blocks.len(),
                self.module.pending_initial.len(),
                self.module.pending_always.len(),
                self.module.tasks.len(),
                self.module.functions.len(),
                self.vcd_file.is_some(),
                self.fst_file.is_some(),
                self.xtrace_file.is_some(),
            );
            eprintln!(
                "[DEAD-CENSUS] UPPER BOUND (process/AST/dump reads NOT modelled): dead={} of {} comb entries ({:.1}%), {} rounds, opaque_edge={}",
                dead,
                entries.len(),
                100.0 * dead as f64 / entries.len().max(1) as f64,
                dead_rounds,
                opaque
            );
        }
        // Block-splitting census (XEZIM_SPLIT_CENSUS=1, analysis-only).
        // Splitting combinational always blocks into single-statement blocks
        // is a default pass in the reference simulator, and it is the one gap
        // that survives the per-firing filter: a block whose statements read
        // disjoint inputs currently re-runs ALL of them whenever ANY input
        // changes. Splitting narrows each piece's sensitivity.
        //
        // Payoff proxy: for a block with read set R and top-level statements
        // s_i with read sets R_i, an input change today costs the whole
        // block; after splitting it costs only the statements that read it.
        // `work_ratio` = sum|R_i| / (n * |R|) approximates the post-split
        // cost as a fraction of today's, under uniform input activity.
        if std::env::var("XEZIM_SPLIT_CENSUS").is_ok() {
            let mut comb_always = 0usize;
            let mut multi_stmt = 0usize;
            let mut splittable = 0usize; // >=2 stmts AND some disjointness
            let mut legal_split = 0usize; // ... AND legal to split (see below)
            let mut stmts_total = 0usize;
            let mut ratio_sum = 0.0f64;
            let mut ratio_n = 0usize;
            let mut best: Vec<(f64, usize, usize)> = Vec::new(); // ratio, stmts, |R|
            for ab in self.module.always_blocks.iter() {
                let is_comb = matches!(
                    ab.kind,
                    crate::ast::decl::AlwaysKind::AlwaysComb
                        | crate::ast::decl::AlwaysKind::AlwaysLatch
                        | crate::ast::decl::AlwaysKind::Always
                );
                if !is_comb {
                    continue;
                }
                comb_always += 1;
                let StatementKind::SeqBlock { stmts, .. } = &ab.stmt.kind else {
                    continue;
                };
                if stmts.len() < 2 {
                    continue;
                }
                multi_stmt += 1;
                stmts_total += stmts.len();
                let mut whole: HashSet<String> = HashSet::default();
                let mut w = HashSet::default();
                Self::collect_stmt_reads(&ab.stmt, &self.module, &mut whole, &mut w);
                if whole.is_empty() {
                    continue;
                }
                let mut per_sum = 0usize;
                let mut disjoint = false;
                let mut prev: Vec<HashSet<String>> = Vec::new();
                let mut prev_w: Vec<HashSet<String>> = Vec::new();
                // A split is only LEGAL when the statements are independent:
                // no two write the same signal (else the split creates a
                // multi-driver — the `y = '0; if (c) y = a;` default-
                // assignment idiom is exactly this), and no statement reads
                // what another writes (intra-block dataflow).
                let mut legal = true;
                for st in stmts.iter() {
                    let mut r: HashSet<String> = HashSet::default();
                    let mut w2: HashSet<String> = HashSet::default();
                    Self::collect_stmt_reads(st, &self.module, &mut r, &mut w2);
                    per_sum += r.len();
                    if prev.iter().any(|p| p.is_disjoint(&r)) {
                        disjoint = true;
                    }
                    for pw in prev_w.iter() {
                        if !pw.is_disjoint(&w2) || !pw.is_disjoint(&r) {
                            legal = false;
                        }
                    }
                    for pr in prev.iter() {
                        if !pr.is_disjoint(&w2) {
                            legal = false;
                        }
                    }
                    prev.push(r);
                    prev_w.push(w2);
                }
                if legal {
                    legal_split += 1;
                }
                let ratio = per_sum as f64 / (stmts.len() as f64 * whole.len() as f64);
                ratio_sum += ratio;
                ratio_n += 1;
                if disjoint {
                    splittable += 1;
                }
                best.push((ratio, stmts.len(), whole.len()));
            }
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            eprintln!(
                "[SPLIT-CENSUS] comb always blocks={} | multi-statement={} | disjoint reads={} | LEGALLY splittable={} | total top-level stmts={}",
                comb_always, multi_stmt, splittable, legal_split, stmts_total
            );
            eprintln!(
                "[SPLIT-CENSUS] mean work_ratio after split = {:.3} (1.0 = no gain, lower is better) over {} blocks; best 5: {:?}",
                if ratio_n > 0 {
                    ratio_sum / ratio_n as f64
                } else {
                    1.0
                },
                ratio_n,
                &best[..best.len().min(5)]
            );
        }
        // Constant-propagation census (XEZIM_CONST_CENSUS=1, analysis-only).
        // Constant propagation through continuous assigns is a default pass
        // in the reference simulator, whose own c906 log reports 8,429 values
        // through CAs". Size the same population here: nets whose driving
        // comb entry reads NOTHING (so its output never changes after t0),
        // transitively closed, then count the reader LOAD sites those
        // constants would turn into immediates.
        if std::env::var("XEZIM_CONST_CENSUS").is_ok() {
            use super::bytecode::Insn as CI;
            // Signals any EDGE block writes are not constant. An edge block
            // without a compiled body could write anything, so treat the
            // whole census as unreliable if one exists (report it).
            let mut edge_written: std::collections::HashSet<usize> =
                std::collections::HashSet::new();
            let mut opaque_edge = 0usize;
            for cb in self.compiled_edge_blocks.iter() {
                match cb {
                    None => opaque_edge += 1,
                    Some(cb) if cb.has_fallback => opaque_edge += 1,
                    Some(cb) => {
                        for ins in cb.instructions.iter() {
                            match ins {
                                CI::NbaAssign(sig, ..) => {
                                    edge_written.insert(*sig as usize);
                                }, CI::NbaAssignConst(b_nba_assign_const) => { let (sig, _, _) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width); {
                                    edge_written.insert(*sig as usize);
                                } }, CI::NbaAssignRange(b_nba_assign_range) => { let (sig, _, _, _) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); {
                                    edge_written.insert(*sig as usize);
                                } }, CI::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (sig, _, _, _) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); {
                                    edge_written.insert(*sig as usize);
                                } }, CI::NbaAssignBitDyn(sig, ..) => {
                                    edge_written.insert(*sig as usize);
                                }, CI::NbaAssignArrayRead(b_nba_assign_array_read1) => { let (sig, _, _, _) = (&b_nba_assign_array_read1.dst_sig, &b_nba_assign_array_read1.array, &b_nba_assign_array_read1.idx_sig, &b_nba_assign_array_read1.width); {
                                    edge_written.insert(*sig as usize);
                                } }, CI::BlockingAssign(sig, ..) => {
                                    edge_written.insert(*sig as usize);
                                }, CI::BlockingAssignRange(b_blocking_assign_range) => { let (sig, _, _, _) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg); {
                                    edge_written.insert(*sig as usize);
                                } }, CI::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (sig, _, _, _) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); {
                                    edge_written.insert(*sig as usize);
                                } }, CI::BlockingAssignBitDyn(sig, ..) => {
                                    edge_written.insert(*sig as usize);
                                }, CI::BlockingAssignString(sig, ..) => {
                                    edge_written.insert(*sig as usize);
                                }
                                CI::NbaAssignArray(b_nba_assign_array) => { let (arr, _, _, _) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width); {
                                    if let super::bytecode::ArrayOperand::Dense {
                                        first_id,
                                        lo,
                                        hi,
                                        ..
                                    } = arr.as_ref()
                                    {
                                        let n = (hi - lo).unsigned_abs() as usize + 1;
                                        for k in 0..n {
                                            edge_written.insert(first_id + k);
                                        }
                                    }
                                } }, CI::NbaAssignArrayRange(b_nba_assign_array_range) => { let (arr, _, _, _, _) = (&b_nba_assign_array_range.array, &b_nba_assign_array_range.index_reg, &b_nba_assign_array_range.hi_reg, &b_nba_assign_array_range.lo_reg, &b_nba_assign_array_range.value_reg); {
                                    if let super::bytecode::ArrayOperand::Dense {
                                        first_id,
                                        lo,
                                        hi,
                                        ..
                                    } = arr.as_ref()
                                    {
                                        let n = (hi - lo).unsigned_abs() as usize + 1;
                                        for k in 0..n {
                                            edge_written.insert(first_id + k);
                                        }
                                    }
                                } }, CI::BlockingAssignArray(b_blocking_assign_array) => { let (arr, _, _, _) = (&b_blocking_assign_array.array, &b_blocking_assign_array.index_reg, &b_blocking_assign_array.value_reg, &b_blocking_assign_array.width); {
                                    if let super::bytecode::ArrayOperand::Dense {
                                        first_id,
                                        lo,
                                        hi,
                                        ..
                                    } = arr.as_ref()
                                    {
                                        let n = (hi - lo).unsigned_abs() as usize + 1;
                                        for k in 0..n {
                                            edge_written.insert(first_id + k);
                                        }
                                    }
                                } }, CI::BlockingAssignArrayRange(b_blocking_assign_array_range) => { let (arr, _, _, _, _) = (&b_blocking_assign_array_range.array, &b_blocking_assign_array_range.index_reg, &b_blocking_assign_array_range.hi_reg, &b_blocking_assign_array_range.lo_reg, &b_blocking_assign_array_range.value_reg); {
                                    if let super::bytecode::ArrayOperand::Dense {
                                        first_id,
                                        lo,
                                        hi,
                                        ..
                                    } = arr.as_ref()
                                    {
                                        let n = (hi - lo).unsigned_abs() as usize + 1;
                                        for k in 0..n {
                                            edge_written.insert(first_id + k);
                                        }
                                    }
                                } }
                                _ => {}
                            }
                        }
                    }
                }
            }
            let mut comb_writers: HashMap<usize, u32> = HashMap::default();
            for e in entries.iter() {
                for &w in &e.cold.write_signal_ids {
                    *comb_writers.entry(w as usize).or_insert(0) += 1;
                }
            }
            let single_and_free = |w: usize| -> bool {
                comb_writers.get(&w).copied().unwrap_or(0) == 1 && !edge_written.contains(&w)
            };
            let mut constant: std::collections::HashSet<usize> = std::collections::HashSet::new();
            let mut const_entries = 0usize;
            let mut seeds = 0usize;
            for _round in 0..16 {
                let mut changed = false;
                for e in entries.iter() {
                    if e.has_unresolved_reads || e.cold.write_signal_ids.is_empty() {
                        continue;
                    }
                    if !e.cold.write_signal_ids.iter().all(|&w| single_and_free(w as usize)) {
                        continue;
                    }
                    if e.cold.write_signal_ids.iter().all(|&w| constant.contains(&(w as usize))) {
                        continue;
                    }
                    let all_const_reads =
                        e.cold.read_signal_ids.iter().all(|&r| constant.contains(&(r as usize)));
                    if !all_const_reads {
                        continue;
                    }
                    if e.cold.read_signal_ids.is_empty() {
                        seeds += 1;
                    }
                    for &w in &e.cold.write_signal_ids {
                        constant.insert(w as usize);
                    }
                    const_entries += 1;
                    changed = true;
                }
                if !changed {
                    break;
                }
            }
            // Reader payoff: load sites that would become immediates.
            let mut load_sites = 0usize;
            let mut blocks_touched = 0usize;
            let mut count_loads = |cb: &super::bytecode::CompiledBlock| {
                let mut hit = 0usize;
                for ins in cb.instructions.iter() {
                    let sig = match ins {
                        CI::LoadSignal(_, sig) => Some(*sig as usize), CI::LoadSignalSigned(_, sig) => Some(*sig as usize), CI::LoadSignalBit(_, sig, _) => Some(*sig as usize), CI::LoadSignalRange(b_load_signal_range1) => { let (_, sig, _, _) = (&b_load_signal_range1.dest, &b_load_signal_range1.signal_id, &b_load_signal_range1.left, &b_load_signal_range1.right); Some(*sig as usize) },
                        _ => None,
                    };
                    if let Some(sig) = sig {
                        if constant.contains(&sig) {
                            hit += 1;
                        }
                    }
                }
                if hit > 0 {
                    blocks_touched += 1;
                    load_sites += hit;
                }
            };
            for e in entries.iter() {
                match &e.item {
                    CombItem::CompiledContAssign { compiled }
                    | CombItem::CompiledAlwaysBlock { compiled, .. } => count_loads(compiled),
                    _ => {}
                }
            }
            for cb in self.compiled_edge_blocks.iter().flatten() {
                count_loads(cb);
            }
            eprintln!(
                "[CONST-CENSUS] const_nets={} from {} entries ({} seed, no-read) | opaque_edge_blocks={}",
                constant.len(),
                const_entries,
                seeds,
                opaque_edge
            );
            eprintln!(
                "[CONST-CENSUS] reader payoff: {} load sites in {} blocks would fold to immediates (of {} comb entries)",
                load_sites,
                blocks_touched,
                entries.len()
            );
        }
        // Aligned bit-slice coalescing is deliberately opt-in until the large
        // design census establishes its general payoff. Unlike dependency
        // region fusion, every member has the same parent trigger set and no
        // member feeds another: one vector operation replaces independent
        // one-bit gate entries without widening sensitivity.
        if std::env::var("XEZIM_VEC_COALESCE").ok().as_deref() == Some("1") {
            #[derive(Clone, Copy, Hash, PartialEq, Eq)]
            enum VShape {
                Buf {
                    src: u32,
                    off: i64,
                    invert: bool,
                },
                Bin {
                    a: u32,
                    a_off: i64,
                    b: u32,
                    b_off: i64,
                    op: GateBin,
                    invert: bool,
                },
                Mux {
                    s: u32,
                    s_off: i64,
                    t: u32,
                    t_off: i64,
                    e: u32,
                    e_off: i64,
                },
            }
            #[derive(Clone, Copy, Hash, PartialEq, Eq)]
            struct VKey {
                dst: u32,
                shape: VShape,
            }

            let mut buckets: HashMap<VKey, Vec<(usize, u32)>> = HashMap::default();
            for (idx, entry) in entries.iter().enumerate() {
                let (dst, shape) = match &entry.item {
                    CombItem::FusedGate {
                        op: FusedGate::Buf1 { dst, src, invert },
                    } => {
                        // A primitive buffer maps z to x, while a continuous
                        // assignment passes z through. Retain the single-bit
                        // primitive path for that case.
                        if !*invert
                            && self
                                .signal_gate_driven
                                .get(dst.sig_id as usize)
                                .copied()
                                .unwrap_or(false)
                        {
                            continue;
                        }
                        (
                            *dst,
                            VShape::Buf {
                                src: src.sig_id,
                                off: src.bit as i64 - dst.bit as i64,
                                invert: *invert,
                            },
                        )
                    }
                    CombItem::FusedGate {
                        op:
                            FusedGate::Bin2 {
                                dst,
                                a,
                                b,
                                op,
                                invert,
                            },
                    } => (
                        *dst,
                        VShape::Bin {
                            a: a.sig_id,
                            a_off: a.bit as i64 - dst.bit as i64,
                            b: b.sig_id,
                            b_off: b.bit as i64 - dst.bit as i64,
                            op: *op,
                            invert: *invert,
                        },
                    ),
                    CombItem::FusedGate {
                        op: FusedGate::Mux2 { dst, s, t, e },
                    } => (
                        *dst,
                        VShape::Mux {
                            s: s.sig_id,
                            s_off: s.bit as i64 - dst.bit as i64,
                            t: t.sig_id,
                            t_off: t.bit as i64 - dst.bit as i64,
                            e: e.sig_id,
                            e_off: e.bit as i64 - dst.bit as i64,
                        },
                    ),
                    _ => continue,
                };
                if entry.has_unresolved_reads || entry.defer_at_time0 {
                    continue;
                }
                buckets
                    .entry(VKey {
                        dst: dst.sig_id,
                        shape,
                    })
                    .or_default()
                    .push((idx, dst.bit));
            }

            let mut groups: Vec<(VKey, Vec<(usize, u32)>)> = buckets.into_iter().collect();
            groups.sort_unstable_by_key(|(_, members)| {
                members
                    .iter()
                    .map(|(idx, _)| *idx)
                    .min()
                    .unwrap_or(usize::MAX)
            });
            let mut vectors = 0usize;
            let mut members_removed = 0usize;
            let mut bits = 0usize;
            for (key, mut members) in groups {
                members.sort_unstable_by_key(|&(idx, bit)| (bit, idx));
                let mut start = 0usize;
                while start < members.len() {
                    let mut end = start + 1;
                    while end < members.len()
                        && members[end].1 == members[end - 1].1 + 1
                        && end - start < 64
                    {
                        end += 1;
                    }
                    let run = &members[start..end];
                    start = end;
                    if run.len() < 2 {
                        continue;
                    }
                    let dst_lo = run[0].1;
                    let width = run.len() as u32;
                    let dst_hi = dst_lo + width - 1;
                    if self
                        .signal_widths
                        .get(key.dst as usize)
                        .is_none_or(|&w| w > 64 || dst_hi >= w)
                    {
                        continue;
                    }
                    let overlaps_dst =
                        |sig: u32, lo: u32, hi: u32| sig == key.dst && lo <= dst_hi && dst_lo <= hi;
                    let (read_ids, vector_op) = match key.shape {
                        VShape::Buf { src, off, invert } => {
                            let src_lo_i = dst_lo as i64 + off;
                            if src_lo_i < 0 {
                                continue;
                            }
                            let src_lo = src_lo_i as u32;
                            let src_hi = src_lo + width - 1;
                            if self
                                .signal_widths
                                .get(src as usize)
                                .is_none_or(|&w| src_hi >= w)
                                || overlaps_dst(src, src_lo, src_hi)
                            {
                                continue;
                            }
                            (
                                vec![src as usize],
                                VectorGate::Buf {
                                    dst: VectorRef {
                                        sig_id: key.dst,
                                        lo: dst_lo,
                                    },
                                    src: VectorRef {
                                        sig_id: src,
                                        lo: src_lo,
                                    },
                                    width: width as u8,
                                    invert,
                                },
                            )
                        }
                        VShape::Bin {
                            a,
                            a_off,
                            b,
                            b_off,
                            op,
                            invert,
                        } => {
                            let a_lo_i = dst_lo as i64 + a_off;
                            let b_lo_i = dst_lo as i64 + b_off;
                            if a_lo_i < 0 || b_lo_i < 0 {
                                continue;
                            }
                            let (a_lo, b_lo) = (a_lo_i as u32, b_lo_i as u32);
                            let (a_hi, b_hi) = (a_lo + width - 1, b_lo + width - 1);
                            if self
                                .signal_widths
                                .get(a as usize)
                                .is_none_or(|&w| a_hi >= w)
                                || self
                                    .signal_widths
                                    .get(b as usize)
                                    .is_none_or(|&w| b_hi >= w)
                                || overlaps_dst(a, a_lo, a_hi)
                                || overlaps_dst(b, b_lo, b_hi)
                            {
                                continue;
                            }
                            let mut reads = vec![a as usize];
                            if b != a {
                                reads.push(b as usize);
                            }
                            (
                                reads,
                                VectorGate::Bin {
                                    dst: VectorRef {
                                        sig_id: key.dst,
                                        lo: dst_lo,
                                    },
                                    a: VectorRef {
                                        sig_id: a,
                                        lo: a_lo,
                                    },
                                    b: VectorRef {
                                        sig_id: b,
                                        lo: b_lo,
                                    },
                                    width: width as u8,
                                    op,
                                    invert,
                                },
                            )
                        }
                        VShape::Mux {
                            s,
                            s_off,
                            t,
                            t_off,
                            e,
                            e_off,
                        } => {
                            let s_lo_i = dst_lo as i64 + s_off;
                            let t_lo_i = dst_lo as i64 + t_off;
                            let e_lo_i = dst_lo as i64 + e_off;
                            if s_lo_i < 0 || t_lo_i < 0 || e_lo_i < 0 {
                                continue;
                            }
                            let (s_lo, t_lo, e_lo) = (s_lo_i as u32, t_lo_i as u32, e_lo_i as u32);
                            let (s_hi, t_hi, e_hi) =
                                (s_lo + width - 1, t_lo + width - 1, e_lo + width - 1);
                            if self
                                .signal_widths
                                .get(s as usize)
                                .is_none_or(|&w| s_hi >= w)
                                || self
                                    .signal_widths
                                    .get(t as usize)
                                    .is_none_or(|&w| t_hi >= w)
                                || self
                                    .signal_widths
                                    .get(e as usize)
                                    .is_none_or(|&w| e_hi >= w)
                                || overlaps_dst(s, s_lo, s_hi)
                                || overlaps_dst(t, t_lo, t_hi)
                                || overlaps_dst(e, e_lo, e_hi)
                            {
                                continue;
                            }
                            let mut reads = vec![s as usize];
                            if !reads.contains(&(t as usize)) {
                                reads.push(t as usize);
                            }
                            if !reads.contains(&(e as usize)) {
                                reads.push(e as usize);
                            }
                            (
                                reads,
                                VectorGate::Mux {
                                    dst: VectorRef {
                                        sig_id: key.dst,
                                        lo: dst_lo,
                                    },
                                    s: VectorRef {
                                        sig_id: s,
                                        lo: s_lo,
                                    },
                                    t: VectorRef {
                                        sig_id: t,
                                        lo: t_lo,
                                    },
                                    e: VectorRef {
                                        sig_id: e,
                                        lo: e_lo,
                                    },
                                    width: width as u8,
                                },
                            )
                        }
                    };
                    let head = run.iter().map(|&(idx, _)| idx).min().unwrap();
                    entries[head].item = CombItem::VectorGate { op: vector_op };
                    entries[head].cold.read_signal_ids = read_ids.into_iter().map(signal_id_u32).collect();
                    entries[head].cold.write_signal_ids.clear();
                    entries[head].cold.write_signal_ids.push(key.dst);
                    entries[head].has_unresolved_reads = false;
                    entries[head].defer_at_time0 = false;
                    for &(idx, _) in run {
                        if idx == head {
                            continue;
                        }
                        entries[idx].item = CombItem::Noop;
                        entries[idx].cold.read_signal_ids.clear();
                        entries[idx].cold.write_signal_ids.clear();
                        entries[idx].has_unresolved_reads = false;
                        entries[idx].defer_at_time0 = false;
                    }
                    vectors += 1;
                    members_removed += run.len() - 1;
                    bits += run.len();
                }
            }

            #[derive(Clone, Copy, Hash, PartialEq, Eq)]
            enum SShape {
                Buf {
                    src: u32,
                    invert: bool,
                },
                Bin {
                    a: u32,
                    b: u32,
                    delta: i64,
                    op: GateBin,
                    invert: bool,
                },
            }
            let scatter_enabled = std::env::var("XEZIM_VEC_SCATTER").ok().as_deref() == Some("1");
            let min_scatter_width = std::env::var("XEZIM_VEC_SCATTER_MIN")
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|&width| (2..=64).contains(&width))
                .unwrap_or(64);
            let mut scatter_widths = [0usize; 65];
            let mut scatter_layout_groups = [0usize; 4];
            let mut scatter_layout_lanes = [0usize; 4];
            let mut scatter_kind_groups = [0usize; 4];
            let mut scatter_kind_lanes = [0usize; 4];
            let mut scalar_buckets: HashMap<SShape, Vec<(usize, u32, BitRef)>> = HashMap::default();
            for (idx, entry) in entries.iter().enumerate() {
                if !scatter_enabled {
                    break;
                }
                if entry.has_unresolved_reads || entry.defer_at_time0 {
                    continue;
                }
                let (dst, coord, shape) = match &entry.item {
                    CombItem::FusedGate {
                        op: FusedGate::Buf1 { dst, src, invert },
                    } if self.signal_widths.get(dst.sig_id as usize).copied() == Some(1)
                        && self
                            .signal_widths
                            .get(src.sig_id as usize)
                            .copied()
                            .unwrap_or(1)
                            > 1
                        && (*invert
                            || !self
                                .signal_gate_driven
                                .get(dst.sig_id as usize)
                                .copied()
                                .unwrap_or(false)) =>
                    {
                        (
                            *dst,
                            src.bit,
                            SShape::Buf {
                                src: src.sig_id,
                                invert: *invert,
                            },
                        )
                    }
                    CombItem::FusedGate {
                        op:
                            FusedGate::Bin2 {
                                dst,
                                a,
                                b,
                                op,
                                invert,
                            },
                    } if self.signal_widths.get(dst.sig_id as usize).copied() == Some(1) => {
                        let aw = self
                            .signal_widths
                            .get(a.sig_id as usize)
                            .copied()
                            .unwrap_or(1);
                        let bw = self
                            .signal_widths
                            .get(b.sig_id as usize)
                            .copied()
                            .unwrap_or(1);
                        let (a, b) = if aw <= 1 && bw > 1 {
                            (*b, *a)
                        } else {
                            (*a, *b)
                        };
                        if self
                            .signal_widths
                            .get(a.sig_id as usize)
                            .copied()
                            .unwrap_or(1)
                            <= 1
                        {
                            continue;
                        }
                        (
                            *dst,
                            a.bit,
                            SShape::Bin {
                                a: a.sig_id,
                                b: b.sig_id,
                                delta: b.bit as i64 - a.bit as i64,
                                op: *op,
                                invert: *invert,
                            },
                        )
                    }
                    _ => continue,
                };
                scalar_buckets
                    .entry(shape)
                    .or_default()
                    .push((idx, coord, dst));
            }
            let mut scalar_groups: Vec<_> = scalar_buckets.into_iter().collect();
            scalar_groups.sort_unstable_by_key(|(_, members)| {
                members
                    .iter()
                    .map(|(idx, _, _)| *idx)
                    .min()
                    .unwrap_or(usize::MAX)
            });
            for (shape, mut members) in scalar_groups {
                members.sort_unstable_by_key(|&(idx, bit, _)| (bit, idx));
                let mut start = 0usize;
                while start < members.len() {
                    let mut end = start + 1;
                    while end < members.len()
                        && members[end].1 == members[end - 1].1 + 1
                        && end - start < 64
                    {
                        end += 1;
                    }
                    let run = &members[start..end];
                    start = end;
                    if run.len() < 2 {
                        continue;
                    }
                    scatter_widths[run.len()] += 1;
                    if run.len() < min_scatter_width {
                        continue;
                    }
                    let lo = run[0].1;
                    let width = run.len() as u32;
                    let dsts: Vec<u32> = run.iter().map(|(_, _, dst)| dst.sig_id).collect();
                    let mut dst_ids: HashSet<u32> = HashSet::default();
                    if dsts.iter().any(|&dst| !dst_ids.insert(dst)) {
                        continue;
                    }
                    let stride = i64::from(dsts[1]) - i64::from(dsts[0]);
                    let fixed_stride = dsts
                        .windows(2)
                        .all(|pair| i64::from(pair[1]) - i64::from(pair[0]) == stride);
                    let layout = if stride == 1 && fixed_stride {
                        0
                    } else if stride == -1 && fixed_stride {
                        1
                    } else if fixed_stride {
                        2
                    } else {
                        3
                    };
                    let (reads, op, kind) = match shape {
                        SShape::Buf { src, invert } => {
                            if dst_ids.contains(&src)
                                || self
                                    .signal_widths
                                    .get(src as usize)
                                    .is_none_or(|&w| lo + width > w)
                            {
                                continue;
                            }
                            let op = ScatterGate::Buf {
                                dsts: dsts.into_boxed_slice(),
                                src: VectorRef { sig_id: src, lo },
                                width: width as u8,
                                invert,
                            };
                            (vec![src as usize], op, 0)
                        }
                        SShape::Bin {
                            a,
                            b,
                            delta,
                            op,
                            invert,
                        } => {
                            let b_lo_i = lo as i64 + delta;
                            if b_lo_i < 0 {
                                continue;
                            }
                            let b_lo = b_lo_i as u32;
                            if dst_ids.contains(&a)
                                || dst_ids.contains(&b)
                                || self
                                    .signal_widths
                                    .get(a as usize)
                                    .is_none_or(|&w| lo + width > w)
                                || self
                                    .signal_widths
                                    .get(b as usize)
                                    .is_none_or(|&w| b_lo + width > w)
                            {
                                continue;
                            }
                            let mut reads = vec![a as usize];
                            if b != a {
                                reads.push(b as usize);
                            }
                            (
                                reads,
                                ScatterGate::Bin {
                                    dsts: dsts.into_boxed_slice(),
                                    a: VectorRef { sig_id: a, lo },
                                    b: VectorRef {
                                        sig_id: b,
                                        lo: b_lo,
                                    },
                                    width: width as u8,
                                    op,
                                    invert,
                                },
                                match op {
                                    GateBin::And => 1,
                                    GateBin::Or => 2,
                                    GateBin::Xor => 3,
                                },
                            )
                        }
                    };
                    scatter_layout_groups[layout] += 1;
                    scatter_layout_lanes[layout] += run.len();
                    scatter_kind_groups[kind] += 1;
                    scatter_kind_lanes[kind] += run.len();
                    let head = run.iter().map(|(idx, _, _)| *idx).min().unwrap();
                    entries[head].item = CombItem::ScatterGate { op };
                    entries[head].cold.read_signal_ids = reads.into_iter().map(signal_id_u32).collect();
                    entries[head].cold.write_signal_ids =
                        dst_ids.iter().copied().collect();
                    entries[head].has_unresolved_reads = false;
                    entries[head].defer_at_time0 = false;
                    for &(idx, _, _) in run {
                        if idx != head {
                            entries[idx].item = CombItem::Noop;
                            entries[idx].cold.read_signal_ids.clear();
                            entries[idx].cold.write_signal_ids.clear();
                            entries[idx].has_unresolved_reads = false;
                            entries[idx].defer_at_time0 = false;
                        }
                    }
                    vectors += 1;
                    members_removed += run.len() - 1;
                    bits += run.len();
                }
            }
            if std::env::var_os("XEZIM_VEC_STATS").is_some() {
                eprintln!(
                    "[VEC] vectors={} bits={} entries_removed={}",
                    vectors, bits, members_removed
                );
                let widths = scatter_widths
                    .iter()
                    .enumerate()
                    .filter(|&(_, &count)| count != 0)
                    .map(|(width, count)| format!("{}:{}", width, count))
                    .collect::<Vec<_>>()
                    .join(",");
                if !widths.is_empty() {
                    eprintln!("[VEC] scatter_widths={}", widths);
                    eprintln!(
                        "[VEC] scatter_layout groups=forward:{},reverse:{},strided:{},irregular:{} lanes=forward:{},reverse:{},strided:{},irregular:{}",
                        scatter_layout_groups[0],
                        scatter_layout_groups[1],
                        scatter_layout_groups[2],
                        scatter_layout_groups[3],
                        scatter_layout_lanes[0],
                        scatter_layout_lanes[1],
                        scatter_layout_lanes[2],
                        scatter_layout_lanes[3]
                    );
                    eprintln!(
                        "[VEC] scatter_kind groups=buf:{},and:{},or:{},xor:{} lanes=buf:{},and:{},or:{},xor:{}",
                        scatter_kind_groups[0],
                        scatter_kind_groups[1],
                        scatter_kind_groups[2],
                        scatter_kind_groups[3],
                        scatter_kind_lanes[0],
                        scatter_kind_lanes[1],
                        scatter_kind_lanes[2],
                        scatter_kind_lanes[3]
                    );
                }
            }
        }

        // R1 census (XEZIM_VEC_CENSUS=1, analysis-only): size the population
        // of per-bit comb entries that could re-coalesce into vector ops —
        // groups doing the SAME operation on same-offset bit slices of the
        // same parent vectors. Census-first per project discipline.
        if std::env::var("XEZIM_VEC_CENSUS").is_ok() {
            use super::bytecode::Insn as VI;
            #[derive(Hash, PartialEq, Eq)]
            struct VKey {
                dst: u32,
                shape: String,
                srcs: Vec<u32>,
                offs: Vec<i64>,
            }
            let mut buckets: std::collections::HashMap<VKey, Vec<u32>> =
                std::collections::HashMap::new();
            let mut n_entries = 0usize;
            let mut n_gate_vecdst = 0usize;
            let mut n_gate_scalar = 0usize;
            let mut n_bitca = 0usize;
            let mut n_small_unmatched = 0usize;
            let gate_dst = |b: &BitRef| (b.sig_id, b.bit);
            for e in entries.iter() {
                n_entries += 1;
                match &e.item {
                    CombItem::FusedGate { op } => {
                        let (dst, dbit, shape, srcs): (u32, u32, String, Vec<(u32, u32)>) = match op
                        {
                            FusedGate::Buf1 { dst, src, invert } => (
                                gate_dst(dst).0,
                                gate_dst(dst).1,
                                format!("buf{}", if *invert { "~" } else { "" }),
                                vec![(src.sig_id, src.bit)],
                            ),
                            FusedGate::Bin2 {
                                dst,
                                a,
                                b,
                                op,
                                invert,
                            } => (
                                gate_dst(dst).0,
                                gate_dst(dst).1,
                                format!("{:?}{}", op, if *invert { "~" } else { "" }),
                                vec![(a.sig_id, a.bit), (b.sig_id, b.bit)],
                            ),
                            FusedGate::Mux2 { dst, s, t, e } => (
                                gate_dst(dst).0,
                                gate_dst(dst).1,
                                "mux2".to_string(),
                                vec![(s.sig_id, s.bit), (t.sig_id, t.bit), (e.sig_id, e.bit)],
                            ),
                            FusedGate::UdpLut3 { dst, .. } => (
                                gate_dst(dst).0,
                                gate_dst(dst).1,
                                "udp3".to_string(),
                                Vec::new(),
                            ),
                            FusedGate::UdpCombLut { dst, inputs, .. } => (
                                gate_dst(dst).0,
                                gate_dst(dst).1,
                                "udpComb".to_string(),
                                inputs
                                    .iter()
                                    .map(|i| (i.sig_id, i.bit))
                                    .collect(),
                            ),
                        };
                        let dw = self.signal_widths.get(dst as usize).copied().unwrap_or(1);
                        if dw <= 1 {
                            n_gate_scalar += 1;
                            continue;
                        }
                        n_gate_vecdst += 1;
                        let key = VKey {
                            dst,
                            shape,
                            srcs: srcs.iter().map(|(s, _)| *s).collect(),
                            offs: srcs.iter().map(|(_, b)| *b as i64 - dbit as i64).collect(),
                        };
                        buckets.entry(key).or_default().push(dbit);
                    }
                    CombItem::CompiledContAssign { compiled }
                        if compiled.instructions.len() <= 10 =>
                    {
                        // Linear extract: reg -> (parent, bit) loads, opcode
                        // trail, final single-bit store.
                        let mut loads: Vec<(u32, u32)> = Vec::new();
                        let mut shape = String::new();
                        let mut store: Option<(u32, u32)> = None;
                        let mut ok = true;
                        for ins in compiled.instructions.iter() {
                            match ins {
                                VI::LoadSignalBit(_, id, b) => loads.push((*id, *b)),
                                VI::LoadSignalRange(b_load_signal_range2) if b_load_signal_range2.left == b_load_signal_range2.right => { let (_, id, l, _r) = (&b_load_signal_range2.dest, &b_load_signal_range2.signal_id, &b_load_signal_range2.left, &b_load_signal_range2.right); loads.push((*id, *l))},
                                VI::LoadSignal(_, id)
                                    if self
                                        .signal_widths
                                        .get(*id as usize)
                                        .is_some_and(|&w| w == 1) =>
                                {
                                    loads.push((*id, 0))
                                }
                                VI::BitAnd(..) => shape.push('&'),
                                VI::BitOr(..) => shape.push('|'),
                                VI::BitXor(..) => shape.push('^'),
                                VI::BitNot(..) => shape.push('~'),
                                VI::Move(..) | VI::MoveResize(..) | VI::Resize(..) => {}
                                VI::BlockingAssignRange(b_blocking_assign_range1) if b_blocking_assign_range1.hi == b_blocking_assign_range1.lo => {let (id, hi, _lo, _) = (&b_blocking_assign_range1.signal_id, &b_blocking_assign_range1.hi, &b_blocking_assign_range1.lo, &b_blocking_assign_range1.value_reg);
                                    store = Some((*id, *hi));
                                }
                                VI::BlockingAssign(id, _, w)
                                    if *w == 1
                                        && self
                                            .signal_widths
                                            .get(*id as usize)
                                            .is_some_and(|&sw| sw == 1) =>
                                {
                                    store = Some((*id, 0));
                                }
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        let Some((dst, dbit)) = store else {
                            n_small_unmatched += 1;
                            continue;
                        };
                        if !ok || loads.is_empty() {
                            n_small_unmatched += 1;
                            continue;
                        }
                        let dw = self.signal_widths.get(dst as usize).copied().unwrap_or(1);
                        if dw <= 1 {
                            n_gate_scalar += 1;
                            continue;
                        }
                        n_bitca += 1;
                        if shape.is_empty() {
                            shape.push('=');
                        }
                        let key = VKey {
                            dst,
                            shape,
                            srcs: loads.iter().map(|(s, _)| *s).collect(),
                            offs: loads.iter().map(|(_, b)| *b as i64 - dbit as i64).collect(),
                        };
                        buckets.entry(key).or_default().push(dbit);
                    }
                    _ => {}
                }
            }
            let mut sizes: Vec<(usize, &VKey)> =
                buckets.iter().map(|(k, v)| (v.len(), k)).collect();
            sizes.sort_unstable_by(|a, b| b.0.cmp(&a.0));
            let coalescable: usize = sizes.iter().filter(|(n, _)| *n >= 2).map(|(n, _)| n).sum();
            let groups = sizes.iter().filter(|(n, _)| *n >= 2).count();
            eprintln!(
                "[VEC-CENSUS] entries={} bit-entries: gate_vecdst={} bitca={} gate_scalar={} small_unmatched={}",
                n_entries, n_gate_vecdst, n_bitca, n_gate_scalar, n_small_unmatched
            );
            eprintln!(
                "[VEC-CENSUS] coalescable={} in {} groups (>=2 members) -> ratio {:.1}x on that set",
                coalescable,
                groups,
                coalescable as f64 / groups.max(1) as f64
            );
            for (n, k) in sizes.iter().take(12) {
                let name = self.name_opt(k.dst as usize).unwrap_or("?");
                eprintln!(
                    "[VEC-CENSUS]   members={:5} dst={} shape={} srcs={} offs={:?}",
                    n,
                    name,
                    k.shape,
                    k.srcs.len(),
                    k.offs
                );
            }
        }
        // Cluster census (XEZIM_CLUSTER_CENSUS=1, analysis-only) — the go/no-go
        // gate for native clustering (see the gap analysis). Forms clusters the
        // way the region pass does (dependency-connected, size-capped) and then
        // answers the question that decides the payoff: of the nets a cluster
        // writes, how many are read ONLY inside that cluster and could
        // therefore live in a local instead of being published to the signal
        // table? Every interior net that stays local also deletes its write
        // bridge, its dirty marking and its worklist re-trigger.
        //
        // Readers counted here are comb entries and edge blocks. Processes,
        // dumps and VPI can read anything by name, so the interior figure is
        // an UPPER BOUND that a visibility contract would have to license —
        // exactly the gap that made the dead-cone prune unsound.
        if std::env::var("XEZIM_CLUSTER_CENSUS").is_ok() {
            use super::bytecode::Insn as KI;
            let cap: usize = std::env::var("XEZIM_REGION_MAX")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(16);
            let n = entries.len();
            // Producer map over comb entries.
            let mut producer: HashMap<usize, usize> = HashMap::default();
            for (i, e) in entries.iter().enumerate() {
                for &w in &e.cold.write_signal_ids {
                    producer.insert(w as usize, i);
                }
            }
            // Optional co-activation gate: when XEZIM_COACT_FILE names an edge
            // file from a census run of the SAME design, grow only along edges
            // whose measured same-slot ratio clears XEZIM_COACT_MIN. Gating is
            // required for the real transform anyway — ungated merging brings
            // back the recompute waste that made bytecode fusion negative — so
            // the interior share has to be measured under it, not without it.
            let coact_min: f64 = std::env::var("XEZIM_COACT_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.9);
            let coact: Option<std::collections::HashSet<(u32, u32)>> =
                std::env::var("XEZIM_COACT_FILE").ok().and_then(|path| {
                    let text = std::fs::read_to_string(&path).ok()?;
                    let mut lines = text.lines();
                    let file_n: usize =
                        lines.next()?.strip_prefix("entries ")?.parse().ok()?;
                    if file_n != n {
                        eprintln!(
                            "[CLUSTER-CENSUS] coact file has {file_n} entries, this run has {n}; ignoring"
                        );
                        return None;
                    }
                    let mut set = std::collections::HashSet::new();
                    for l in lines {
                        let mut it = l.split_whitespace();
                        let (Some(a), Some(b), Some(r)) = (it.next(), it.next(), it.next())
                        else {
                            continue;
                        };
                        if let (Ok(a), Ok(b), Ok(r)) =
                            (a.parse::<u32>(), b.parse::<u32>(), r.parse::<f64>())
                        {
                            if r >= coact_min {
                                set.insert((a, b));
                            }
                        }
                    }
                    eprintln!(
                        "[CLUSTER-CENSUS] coact-gated growth: {} edges at ratio >= {}",
                        set.len(),
                        coact_min
                    );
                    Some(set)
                });
            let edge_ok = |consumer: usize, producer: usize| -> bool {
                match &coact {
                    None => true,
                    Some(set) => set.contains(&(consumer as u32, producer as u32)),
                }
            };
            // Consumers of each entry, so growth can follow dataflow in both
            // directions.
            let mut consumers: Vec<Vec<usize>> = vec![Vec::new(); n];
            for (i, e) in entries.iter().enumerate() {
                for &r in &e.cold.read_signal_ids {
                    if let Some(&p) = producer.get(&(r as usize)) {
                        if p != i {
                            consumers[p].push(i);
                        }
                    }
                }
            }
            // Signals read by EDGE blocks (a cluster can never keep those local).
            let mut edge_reads: std::collections::HashSet<usize> = std::collections::HashSet::new();
            for (bi, cb) in self.compiled_edge_blocks.iter().enumerate() {
                if let Some(b) = self.edge_blocks.get(bi) {
                    for t in &b.resolved_sensitivities {
                        edge_reads.insert(t.signal_id);
                    }
                }
                let Some(cb) = cb else { continue };
                for ins in cb.instructions.iter() {
                    match ins {
                        KI::LoadSignal(_, sg) => {
                            edge_reads.insert(*sg as usize);
                        }, KI::LoadSignalSigned(_, sg) => {
                            edge_reads.insert(*sg as usize);
                        }, KI::LoadSignalBit(_, sg, _) => {
                            edge_reads.insert(*sg as usize);
                        }, KI::LoadSignalRange(b_load_signal_range3) => { let (_, sg, _, _) = (&b_load_signal_range3.dest, &b_load_signal_range3.signal_id, &b_load_signal_range3.left, &b_load_signal_range3.right); {
                            edge_reads.insert(*sg as usize);
                        } }, KI::BranchIfSignalFalse(sg, _, _) => {
                            edge_reads.insert(*sg as usize);
                        }
                        _ => {}
                    }
                }
            }
            // GREEDY LOCALITY-PRESERVING GROWTH: seed at an unassigned entry
            // and pull in its producers and consumers breadth-first up to the
            // cap. Measured against the naive alternative (chunking a
            // dependency component in index order) this barely moves the
            // interior share — 8.3% -> 8.4% at cap 8 — which is itself the
            // finding: on a gate-level netlist the fanout is so wide that a
            // net escapes almost any cluster boundary, however it is cut.
            let mut cluster_of: HashMap<usize, usize> = HashMap::default();
            let mut sizes: Vec<usize> = Vec::new();
            let mut cid = 0usize;
            for seed in 0..n {
                if cluster_of.contains_key(&seed) {
                    continue;
                }
                let mut queue = std::collections::VecDeque::new();
                queue.push_back(seed);
                let mut members = 0usize;
                while let Some(m) = queue.pop_front() {
                    if members >= cap || cluster_of.contains_key(&m) {
                        continue;
                    }
                    cluster_of.insert(m, cid);
                    members += 1;
                    for &r in &entries[m].cold.read_signal_ids {
                        if let Some(&p) = producer.get(&(r as usize)) {
                            if !cluster_of.contains_key(&p) && edge_ok(m, p) {
                                queue.push_back(p);
                            }
                        }
                    }
                    for &c in &consumers[m] {
                        if !cluster_of.contains_key(&c) && edge_ok(c, m) {
                            queue.push_back(c);
                        }
                    }
                }
                sizes.push(members);
                cid += 1;
            }
            // Reader sets per signal, restricted to comb entries.
            let mut interior = 0usize;
            let mut boundary = 0usize;
            let mut boundary_edge = 0usize;
            let mut unread = 0usize;
            let mut readers: HashMap<usize, Vec<usize>> = HashMap::default();
            for (i, e) in entries.iter().enumerate() {
                for &r in &e.cold.read_signal_ids {
                    readers.entry(r as usize).or_default().push(i);
                }
            }
            for (i, e) in entries.iter().enumerate() {
                let Some(&my) = cluster_of.get(&i) else {
                    continue;
                };
                for &w in &e.cold.write_signal_ids {
                    let w = w as usize;
                    if edge_reads.contains(&w) {
                        boundary += 1;
                        boundary_edge += 1;
                        continue;
                    }
                    match readers.get(&w) {
                        None => unread += 1,
                        Some(rs) => {
                            if rs.iter().all(|r| cluster_of.get(r) == Some(&my)) {
                                interior += 1;
                            } else {
                                boundary += 1;
                            }
                        }
                    }
                }
            }
            sizes.sort_unstable_by(|a, b| b.cmp(a));
            let clustered: usize = sizes.iter().filter(|&&s| s >= 2).sum();
            let nclusters = sizes.iter().filter(|&&s| s >= 2).count();
            eprintln!(
                "[CLUSTER-CENSUS] cap={} entries={} clustered={} ({:.1}%) in {} clusters (mean {:.1}, largest {:?})",
                cap,
                n,
                clustered,
                100.0 * clustered as f64 / n.max(1) as f64,
                nclusters,
                clustered as f64 / nclusters.max(1) as f64,
                &sizes[..sizes.len().min(6)]
            );
            eprintln!(
                "[CLUSTER-CENSUS] written nets: interior(could stay LOCAL)={} boundary={} (of which read by EDGE blocks/flops {}) unread={} -> interior share {:.1}%",
                interior,
                boundary,
                boundary_edge,
                unread,
                100.0 * interior as f64 / (interior + boundary).max(1) as f64
            );
        }

        // Step 9 (comb-region fusion, opt-in XEZIM_REGIONS=1): fuse
        // dependency-connected COMPILED comb entries into one larger
        // compiled block, so a value hop between members skips the whole
        // dispatch round trip (write -> trigger -> worklist -> re-dispatch)
        // and the two-state / JIT / AOT backends see one bigger body.
        // Rules:
        //  - members are COMB entries only — edge (flop) blocks are never
        //    candidates; a flop-driven signal enters a region strictly as an
        //    external input;
        //  - classes never mix: cont-assign entries defer during a process's
        //    post-write settle (#35) while always bodies stay eager, so a
        //    region is all-cont-assign or all-always_comb;
        //  - the fused read set is the FULL union of member reads (internal
        //    link signals included), so the settle fixpoint semantics are
        //    bit-identical — an internal value change re-triggers the region
        //    for one extra converging pass instead of being assumed settled;
        //  - member programs are self-contained register-wise (every reg is
        //    written before read; vm_regs are never cleared between entries
        //    today), so concatenation needs no register renumbering — but
        //    BRANCH TARGETS are block-relative and DO get offset;
        //  - members whose body contains fallback/NBA/process-local/jump-
        //    table insns stay out (targets or side effects we can't carry).
        // Preserve the established shared-read batches. The selective pass
        // only groups eligible entries still scheduled individually.
        let region_mode = std::env::var("XEZIM_REGIONS").unwrap_or_default();
        let shared_inputs = region_mode == "shared"
            && self.bit_sens_on
            && self.sdf_delays.is_empty()
            && self.module.timing_checks.is_empty()
            && self.code_cov.is_none()
            && self.vcd_file.is_none()
            && self.fst_file.is_none()
            && self.xtrace_file.is_none()
            && !foreign_libraries_configured();
        if region_mode == "1" || shared_inputs {
            use super::bytecode::Insn as RIns;
            let max_members: usize = std::env::var("XEZIM_REGION_MAX")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|&v| v >= 2)
                .unwrap_or(8);
            let n = entries.len();
            let insn_ok = |c: &super::bytecode::CompiledBlock| -> bool {
                c.instructions.iter().all(|ins| {
                    !matches!(
                        ins,
                        RIns::StmtFallback(..)
                            | RIns::CovHit(..)
                            | RIns::AssertImm(..)
                            | RIns::QualViolation(..)
                            | RIns::QualCheck(..)
                            | RIns::EvalExprFallback(..)
                            | RIns::TimeRead(..)
                            | RIns::RealMath(..)
                            | RIns::NbaAssignDelayedReg(..)
                            | RIns::FormatWrite(..)
                            | RIns::LoadDynElem(..)
                            | RIns::QueuePop(..)
                            | RIns::StoreDynElem(..)
                            | RIns::LoadProcessLocal(..)
                            | RIns::Format(..)
                            | RIns::CaseJump(..)
                            | RIns::CaseMaskJump(..)
                            | RIns::NbaAssign(..)
                            | RIns::BlockingAssignDelayed(..)
                            | RIns::BlockingAssignDelayedReg(..)
                            | RIns::BlockingAssignDelayedSliceReg(..)
                            | RIns::NbaAssignConst(..)
                            | RIns::NbaAssignRange(..)
                            | RIns::NbaAssignRangeDyn(..)
                            | RIns::NbaAssignBitDyn(..)
                            | RIns::NbaAssignArray(..)
                            | RIns::NbaAssignArrayRange(..)
                            | RIns::NbaAssignArrayRead(..)
                    )
                })
            };
            let mut writer_count: HashMap<usize, u32> = HashMap::default();
            for e in entries.iter() {
                for &w in &e.cold.write_signal_ids {
                    *writer_count.entry(w as usize).or_insert(0) += 1;
                }
            }
            // Class per entry: 0 = cont-assign, 1 = always_comb,
            // 2 = plain `always @(...)` (t0-deferred). Members fuse only
            // within a class so the #35 defer split AND the §9.2.2.1 t0
            // deferral stay uniform across the fused entry — a region of
            // plain-always members keeps defer_at_time0 = true.
            let mut class: Vec<Option<u8>> = Vec::with_capacity(n);
            // The selective mode groups adjacent continuous assigns only when their
            // complete activation predicates match. A change outside the shared
            // read mask leaves the entire group asleep. No internal signal writes
            // are removed, and a consumer between producers breaks the group.
            let mut shared_masks = Vec::new();
            for e in entries.iter() {
                if shared_inputs {
                    let mask = (|| {
                        let CombItem::CompiledContAssign { compiled } = &e.item else {
                            return None;
                        };
                        let &[source] = e.cold.read_signal_ids.as_slice() else {
                            return None;
                        };
                        let &[dest] = e.cold.write_signal_ids.as_slice() else {
                            return None;
                        };
                        if source == dest
                            || writer_count.get(&(dest as usize)) != Some(&1)
                            || e.has_unresolved_reads
                            || e.defer_at_time0
                            || e.cold.time0_effects
                            || compiled.has_fallback
                            || !insn_ok(compiled)
                            || !self.block_signals_fit_u64(compiled)
                        {
                            return None;
                        }
                        let lowered = super::bytecode::lower_two_state(
                            compiled,
                            &self.signal_widths,
                            &self.signal_signed,
                            &self.signal_real,
                            &self.array_first_id,
                        )?;
                        let (reads, writes) =
                            super::bytecode::ts_read_masks(&lowered.insns, &self.signal_widths)?;
                        let &[(sig, mask)] = reads.as_slice() else {
                            return None;
                        };
                        (sig == source && writes.as_slice() == [dest])
                            .then_some((sig, mask))
                    })();
                    shared_masks.push(mask);
                    class.push(mask.map(|_| 0u8));
                    continue;
                }
                // A member that is not individually width-safe would poison
                // its WHOLE fused region out of native compilation (the
                // fused block inherits every member's signals, and the
                // width gate is all-or-nothing). Measured on c906: without
                // this check, fusing 6,285 members DEMOTED 4,563 entries
                // from native to interpreted and cost 24% wall. Keep such
                // members unfused — they stay native individually.
                // Members must ALSO two-state-lower individually: fusing a
                // ts-lowered member into a non-lowerable block moves it off
                // the cheapest execution tier. Measured on c906: ts evals
                // collapsed 158.9M -> 71.6M under fusion without this check,
                // cancelling the eval-count win.
                let ts_ok = |cb: &super::bytecode::CompiledBlock| -> bool {
                    super::bytecode::lower_two_state(
                        cb,
                        &self.signal_widths,
                        &self.signal_signed,
                        &self.signal_real,
                        &self.array_first_id,
                    )
                    .is_some()
                };
                let c = match &e.item {
                    CombItem::CompiledContAssign { compiled }
                        if !compiled.has_fallback
                            && insn_ok(compiled)
                            && self.block_signals_fit_u64(compiled)
                            && ts_ok(compiled) =>
                    {
                        Some(0u8)
                    }
                    CombItem::CompiledAlwaysBlock {
                        compiled,
                        is_always_comb,
                    } if !compiled.has_fallback
                        && insn_ok(compiled)
                        && self.block_signals_fit_u64(compiled)
                        && ts_ok(compiled) =>
                    {
                        Some(if *is_always_comb { 1 } else { 2 })
                    }
                    // 3 = fused 1-bit gate primitive. Needs none of the
                    // compiled-block gates (insn/width/ts) — a GateRegion
                    // executes via fused_gate_eval, never via bytecode.
                    // Opt-in: measured net-NEGATIVE on c906 (+4-9s settle).
                    // Gate clusters there are clock/ICG trees whose mid-chain
                    // outputs feed external consumers at every slot position,
                    // so any single region slot delays some consumers by one
                    // settle pass (iters +13-50%), outweighing the dispatch
                    // saving (gate dispatch is already the cheapest arm).
                    CombItem::FusedGate { .. }
                        if std::env::var("XEZIM_REGION_GATES").is_ok_and(|v| v == "1") =>
                    {
                        Some(3u8)
                    }
                    _ => None,
                };
                let ok = c.is_some()
                    && !e.has_unresolved_reads
                    && e.cold.self_latch.is_none()
                    && !e.cold.read_signal_ids.is_empty()
                    && e.cold
                        .write_signal_ids
                        .iter()
                        .all(|&w| writer_count.get(&(w as usize)).copied().unwrap_or(0) == 1);
                class.push(if ok { c } else { None });
            }
            // PGO: when XEZIM_COACT_FILE names an edge file from a census
            // run of the SAME design/binary (entry count must match), only
            // merge along edges whose measured same-slot co-activation ratio
            // clears XEZIM_COACT_MIN (default 0.9). This bounds the fused
            // region's recompute waste — the defect that made blind fusion
            // net-negative twice.
            let coact_min: f64 = std::env::var("XEZIM_COACT_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.9);
            let coact_edges: Option<std::collections::HashSet<(u32, u32)>> =
                std::env::var("XEZIM_COACT_FILE").ok().and_then(|path| {
                    let text = std::fs::read_to_string(&path).ok()?;
                    let mut lines = text.lines();
                    let head = lines.next()?;
                    let file_n: usize = head.strip_prefix("entries ")?.parse().ok()?;
                    if file_n != n {
                        eprintln!(
                            "[REGIONS] coact file entry count {file_n} != {n}; ignoring file"
                        );
                        return None;
                    }
                    let mut set = std::collections::HashSet::new();
                    for l in lines {
                        let mut it = l.split_whitespace();
                        let (Some(e), Some(p), Some(r)) = (it.next(), it.next(), it.next()) else {
                            continue;
                        };
                        let (Ok(e), Ok(p), Ok(r)) =
                            (e.parse::<u32>(), p.parse::<u32>(), r.parse::<f64>())
                        else {
                            continue;
                        };
                        if r >= coact_min {
                            set.insert((e, p));
                        }
                    }
                    eprintln!(
                        "[REGIONS] coact-gated fusion: {} qualifying edges (min ratio {})",
                        set.len(),
                        coact_min
                    );
                    Some(set)
                });
            let mut producer: HashMap<usize, usize> = HashMap::default();
            for (i, e) in entries.iter().enumerate() {
                if class[i].is_some() {
                    for &w in &e.cold.write_signal_ids {
                        producer.insert(w as usize, i);
                    }
                }
            }
            let mut uf: Vec<usize> = (0..n).collect();
            fn rfind(uf: &mut [usize], mut x: usize) -> usize {
                while uf[x] != x {
                    uf[x] = uf[uf[x]];
                    x = uf[x];
                }
                x
            }
            for i in 0..n {
                if class[i].is_none() {
                    continue;
                }
                if shared_inputs {
                    if i > 0 && shared_masks[i] == shared_masks[i - 1] {
                        uf[i] = uf[i - 1];
                    }
                    continue;
                }
                // Borrow dance: collect the producer links first.
                let links: Vec<usize> = entries[i]
                    .cold
                    .read_signal_ids
                    .iter()
                    .filter_map(|&r| producer.get(&(r as usize)).copied())
                    .filter(|&p| p != i && class[p] == class[i])
                    .filter(|&p| {
                        coact_edges
                            .as_ref()
                            .map(|set| set.contains(&(i as u32, p as u32)))
                            .unwrap_or(true)
                    })
                    .collect();
                for p in links {
                    let (a, b) = (rfind(&mut uf, i), rfind(&mut uf, p));
                    if a != b {
                        uf[a] = b;
                    }
                }
            }
            let mut comps: HashMap<usize, Vec<usize>> = HashMap::default();
            for i in 0..n {
                if class[i].is_some() {
                    let root = rfind(&mut uf, i);
                    comps.entry(root).or_default().push(i);
                }
            }
            let mut fused_regions = 0usize;
            let mut fused_members = 0usize;
            for (_, mut members) in comps {
                if members.len() < 2 {
                    continue;
                }
                members.sort_unstable();
                // Entry-index order is NOT topo order (entries are built in
                // declaration order): a consumer that precedes its producer
                // inside a region reads a stale value on every evaluation and
                // costs one extra converging settle pass per firing — chained
                // across regions this measured ~33 passes/settle on ibex.
                // Kahn-sort the component's members over the internal
                // producer→consumer edges (idx as the deterministic
                // tie-break); a cycle falls back to idx order for its
                // remainder, which the kept feedback reads still converge.
                let order: Vec<usize> = if shared_inputs {
                    members
                } else {
                    let pos: HashMap<usize, usize> =
                        members.iter().enumerate().map(|(k, &m)| (m, k)).collect();
                    let mut indeg = vec![0usize; members.len()];
                    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); members.len()];
                    for (k, &m) in members.iter().enumerate() {
                        for &r in &entries[m].cold.read_signal_ids {
                            if let Some(&p) = producer.get(&(r as usize)) {
                                if let Some(&pk) = pos.get(&p) {
                                    if pk != k {
                                        succ[pk].push(k);
                                        indeg[k] += 1;
                                    }
                                }
                            }
                        }
                    }
                    let mut ready: Vec<usize> =
                        (0..members.len()).filter(|&k| indeg[k] == 0).collect();
                    ready.sort_unstable_by_key(|&k| members[k]);
                    let mut out: Vec<usize> = Vec::with_capacity(members.len());
                    let mut done = vec![false; members.len()];
                    while let Some(k) = ready.first().copied() {
                        ready.remove(0);
                        if done[k] {
                            continue;
                        }
                        done[k] = true;
                        out.push(members[k]);
                        for &n in &succ[k] {
                            indeg[n] = indeg[n].saturating_sub(1);
                            if indeg[n] == 0 && !done[n] {
                                let key = members[n];
                                let at = ready
                                    .binary_search_by_key(&key, |&x| members[x])
                                    .unwrap_or_else(|e| e);
                                ready.insert(at, n);
                            }
                        }
                    }
                    // Cycle remainder: append in idx order.
                    for (k, &m) in members.iter().enumerate() {
                        if !done[k] {
                            out.push(m);
                        }
                    }
                    out
                };
                for chunk in order.chunks(max_members) {
                    if chunk.len() < 2 {
                        continue;
                    }
                    // The fused entry lives at the LOWEST member slot so its
                    // scheduling position (same-pass cascade is idx-ordered)
                    // is never later than any member's was; the BODY executes
                    // members in topo order regardless of slot choice.
                    // (Max-slot was tried: it delays every external consumer
                    // sitting between min and max member by one settle pass —
                    // measured settle 168.1s vs 165.0s on c906 it1.)
                    let head = chunk.iter().copied().min().unwrap();
                    // RegId is u16: renumbering offsets member registers by a
                    // running base, so the fused total must stay in range.
                    let total_regs: u64 = chunk
                        .iter()
                        .map(|&m| match &entries[m].item {
                            CombItem::CompiledContAssign { compiled }
                            | CombItem::CompiledAlwaysBlock { compiled, .. } => {
                                compiled.num_regs as u64
                            }
                            _ => 0,
                        })
                        .sum();
                    if total_regs > u16::MAX as u64 {
                        continue;
                    }
                    // Sensitivity: a link signal whose producer member runs
                    // BEFORE every member that reads it is satisfied by the
                    // region's own execution order and is DROPPED from the
                    // fused read set — keeping it made each firing re-trigger
                    // the region across settle passes (the historical 11x
                    // over-trigger trap: a chain of L members cost ~L extra
                    // full-region passes). Feedback reads (producer at or
                    // after the consumer) stay, preserving the fixpoint.
                    // Dropping is sound: candidates are the SINGLE comb
                    // writer of their outputs, and a comb-driven variable has
                    // no legal procedural co-driver (§10.3.2) — a flop can
                    // only feed a region as an external input, never rewrite
                    // an internal link.
                    let mpos: HashMap<usize, usize> =
                        chunk.iter().enumerate().map(|(pos, &m)| (m, pos)).collect();
                    let mut region_reads: Vec<u32> = Vec::new();
                    let mut region_writes: Vec<u32> = Vec::new();
                    for (pos, &m) in chunk.iter().enumerate() {
                        for &r in &entries[m].cold.read_signal_ids {
                            let satisfied = producer
                                .get(&(r as usize))
                                .and_then(|pm| mpos.get(pm))
                                .is_some_and(|&ppos| ppos < pos);
                            if !satisfied && !region_reads.contains(&r) {
                                region_reads.push(r);
                            }
                        }
                        for &w in &entries[m].cold.write_signal_ids {
                            if !region_writes.contains(&w) {
                                region_writes.push(w);
                            }
                        }
                    }
                    if class[chunk[0]] == Some(3) {
                        // Gate cluster: one worklist entry executing the
                        // member gates in topo (chunk) order via the same
                        // per-gate evaluator. Same head/Noop slot layout and
                        // link-dropped sensitivity as compiled regions.
                        let gates: Vec<FusedGate> = chunk
                            .iter()
                            .map(|&m| match &entries[m].item {
                                CombItem::FusedGate { op } => op.clone(),
                                _ => unreachable!("class 3 admits only FusedGate"),
                            })
                            .collect();
                        entries[head].item = CombItem::GateRegion {
                            gates: gates.into_boxed_slice(),
                        };
                        entries[head].cold.read_signal_ids = region_reads;
                        entries[head].cold.write_signal_ids = region_writes;
                        for &m in chunk {
                            if m == head {
                                continue;
                            }
                            entries[m].item = CombItem::Noop;
                            entries[m].cold.read_signal_ids.clear();
                            entries[m].cold.write_signal_ids.clear();
                        }
                        fused_regions += 1;
                        fused_members += chunk.len();
                        continue;
                    }
                    let mut fused = super::bytecode::CompiledBlock {
                        instructions: Vec::new(),
                        num_regs: 0,
                        has_fallback: false,
                        nba_dup_targets: false,
                        foreach_slots: 0,
                        static_locals: Box::new([]),
                    };
                    for &m in chunk {
                        let mb = match &entries[m].item {
                            CombItem::CompiledContAssign { compiled }
                            | CombItem::CompiledAlwaysBlock { compiled, .. } => compiled,
                            _ => unreachable!("class gate admits only compiled items"),
                        };
                        let off = fused.instructions.len() as u32;
                        let reg_base = fused.num_regs as u16;
                        for ins in mb.instructions.iter() {
                            let mut ins = ins.clone();
                            let ok = ins.offset_regs_and_targets(reg_base, off);
                            debug_assert!(ok, "insn_ok admitted an un-offsettable insn");
                            fused.instructions.push(ins);
                        }
                        fused.num_regs += mb.num_regs;
                        fused.nba_dup_targets |= mb.nba_dup_targets;
                    }
                    let is_ab = matches!(entries[head].item, CombItem::CompiledAlwaysBlock { .. });
                    let always_comb = chunk.iter().any(|&m| {
                        matches!(
                            entries[m].item,
                            CombItem::CompiledAlwaysBlock {
                                is_always_comb: true,
                                ..
                            }
                        )
                    });
                    entries[head].item = if is_ab {
                        CombItem::CompiledAlwaysBlock {
                            compiled: fused,
                            is_always_comb: always_comb,
                        }
                    } else {
                        CombItem::CompiledContAssign { compiled: fused }
                    };
                    entries[head].cold.read_signal_ids = region_reads;
                    entries[head].cold.write_signal_ids = region_writes;
                    for &m in chunk {
                        if m == head {
                            continue;
                        }
                        entries[m].item = CombItem::Noop;
                        entries[m].cold.read_signal_ids.clear();
                        entries[m].cold.write_signal_ids.clear();
                    }
                    fused_regions += 1;
                    fused_members += chunk.len();
                }
            }
            if std::env::var("XEZIM_REGION_STATS").is_ok() {
                eprintln!(
                    "[REGION] fused {} members into {} regions (cap {}) of {} entries",
                    fused_members, fused_regions, max_members, n
                );
            }
        }

        // Build reverse dependency index by signal ID using final entry
        // order. CSR layout: counts → prefix-sum → fill, all in flat
        // u32 Vecs. Avoids 585K × 24 B of empty Vec headers and 585K
        // separate small allocations.
        let mut counts: Vec<u32> = vec![0u32; num_signals + 1];
        for entry in entries.iter() {
            for &sig_id in &entry.cold.read_signal_ids {
                let sig_id = sig_id as usize;
                if sig_id < num_signals {
                    counts[sig_id + 1] += 1;
                }
            }
        }
        // In-place prefix sum: counts[i] becomes start-offset for signal i.
        let mut dep_offsets = counts;
        for i in 1..dep_offsets.len() {
            dep_offsets[i] += dep_offsets[i - 1];
        }
        let total = dep_offsets[num_signals] as usize;
        let mut dep_entries: Vec<u32> = vec![0u32; total];
        // `cursor[id]` tracks the next write position for signal `id`;
        // initialized to the start-offset and bumped per insert.
        let mut cursor: Vec<u32> = dep_offsets[..num_signals].to_vec();
        for (idx, entry) in entries.iter().enumerate() {
            for &sig_id in &entry.cold.read_signal_ids {
                let sig_id = sig_id as usize;
                if sig_id < num_signals {
                    let pos = cursor[sig_id] as usize;
                    dep_entries[pos] = idx as u32;
                    cursor[sig_id] += 1;
                }
            }
        }
        self.comb_dep_offsets = dep_offsets;
        self.comb_dep_entries = dep_entries;
        self.comb_dep_edges.clear();
        self.gate_lane_valid = false;
        // Co-activation census setup: predecessor CSR (entry -> writer
        // entries of its read signals, capped at 16 preds/entry). Built here
        // so it reflects the FINAL entry order, learning from the topo-
        // reorder dep-index bug.
        self.coact_enabled = std::env::var("XEZIM_COACT_CENSUS")
            .map(|v| v == "1")
            .unwrap_or(false);
        if self.coact_enabled {
            let n = entries.len();
            let mut writer_of: HashMap<usize, Vec<u32>> = HashMap::default();
            for (e, ent) in entries.iter().enumerate() {
                for &w in &ent.cold.write_signal_ids {
                    let v = writer_of.entry(w as usize).or_default();
                    if v.len() < 4 {
                        v.push(e as u32);
                    }
                }
            }
            let mut off: Vec<u32> = Vec::with_capacity(n + 1);
            let mut ents: Vec<u32> = Vec::new();
            off.push(0);
            for (e, ent) in entries.iter().enumerate() {
                let start = ents.len();
                'reads: for &r in &ent.cold.read_signal_ids {
                    if let Some(ws) = writer_of.get(&(r as usize)) {
                        for &w in ws {
                            if w as usize != e && !ents[start..].contains(&w) {
                                ents.push(w);
                                if ents.len() - start >= 16 {
                                    break 'reads;
                                }
                            }
                        }
                    }
                }
                off.push(ents.len() as u32);
            }
            self.coact_edge_count = vec![0; ents.len()];
            self.coact_pred_off = off;
            self.coact_pred_ent = ents;
            self.coact_epoch = vec![u64::MAX; n];
        }
        if std::env::var("XEZIM_DEP_STATS").is_ok() {
            let mut nonzero = 0usize;
            let mut max_fanout = 0usize;
            let mut max_id = 0usize;
            for id in 0..num_signals {
                let fanout =
                    self.comb_dep_offsets[id + 1] as usize - self.comb_dep_offsets[id] as usize;
                if fanout > 0 {
                    nonzero += 1;
                    if fanout > max_fanout {
                        max_fanout = fanout;
                        max_id = id;
                    }
                }
            }
            eprintln!(
                "[DEP_STATS] dep_edges={} dep_signals={} avg_dep_fanout={:.2} max_dep_fanout={} max_signal={}",
                total,
                nonzero,
                if nonzero > 0 {
                    total as f64 / nonzero as f64
                } else {
                    0.0
                },
                max_fanout,
                self.name_for_id(max_id)
            );
        }
        let dc_count = entries
            .iter()
            .filter(|e| {
                matches!(
                    &e.item,
                    CombItem::DirectCopy { .. } | CombItem::FastDirectCopy { .. }
                )
            })
            .count();
        let cca_count = entries
            .iter()
            .filter(|e| matches!(&e.item, CombItem::CompiledContAssign { .. }))
            .count();
        let ca_count = entries
            .iter()
            .filter(|e| matches!(&e.item, CombItem::ContAssign { .. }))
            .count();
        let noop_count = entries
            .iter()
            .filter(|e| matches!(&e.item, CombItem::Noop))
            .count();
        let ab_count = entries
            .iter()
            .filter(|e| matches!(&e.item, CombItem::AlwaysBlock { .. }))
            .count();
        let fg_count = entries
            .iter()
            .filter(|e| matches!(&e.item, CombItem::FusedGate { .. }))
            .count();
        if std::env::var("XEZIM_DEP_STATS").is_ok() {
            eprintln!(
                "[COMB_STATS] direct_copy={} compiled_ca={} ast_ca={} noop={} always_block={} fused_gate={}",
                dc_count, cca_count, ca_count, noop_count, ab_count, fg_count
            );
        }
        if std::env::var("XEZIM_COMPILE_FAIL_STATS").is_ok() && !ca_compile_fail.is_empty() {
            let mut items: Vec<_> = ca_compile_fail.into_iter().collect();
            items.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            eprintln!("[COMPILE_FAIL_STATS] continuous assign bytecode failures:");
            for (reason, count) in items.into_iter().take(20) {
                eprintln!("[COMPILE_FAIL_STATS] {:>8} {}", count, reason);
            }
        }
        if dc_count > 0 || fg_count > 0 {
            sim_dbg_eprintln!(
                "[OPT] comb entries: {} direct-copy, {} compiled-ca, {} ast-ca, {} noop, {} always-block, {} fused-gate",
                dc_count,
                cca_count,
                ca_count,
                noop_count,
                ab_count,
                fg_count
            );
            sim_dbg_eprintln!(
                "[OPT] edge blocks: {}, event_waiters: {}",
                self.edge_blocks.len(),
                self.event_waiters.len()
            );
        }
        self.comb_unresolved_idx = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                if e.has_unresolved_reads {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        // Unresolved entries re-evaluate on EVERY settle call, so a single
        // AST-interpreted one can dominate a run (measured: 6.2s of 37.4s
        // settle time on Ibex CoreMark, one eval per settle call). Name them
        // so the cost is attributable instead of anonymous.
        if std::env::var("XEZIM_UNRESOLVED_DUMP").is_ok() {
            eprintln!(
                "[UNRESOLVED] {} entries re-evaluate every settle call:",
                self.comb_unresolved_idx.len()
            );
            for &i in self.comb_unresolved_idx.iter() {
                let e = &entries[i];
                let kind = match &e.item {
                    CombItem::CompiledContAssign { .. } => "compiled-cont-assign",
                    CombItem::ContAssign { .. } => "AST-cont-assign",
                    CombItem::DirectCopy { .. } => "direct-copy",
                    CombItem::FastDirectCopy { .. } => "fast-direct-copy",
                    CombItem::CompiledAlwaysBlock { .. } => "compiled-always",
                    CombItem::AlwaysBlock { .. } => "AST-always",
                    _ => "other",
                };
                let wn: Vec<&str> = e
                    .cold
                    .write_signal_ids
                    .iter()
                    .filter_map(|&w| self.name_opt(w as usize))
                    .take(4)
                    .collect();
                eprintln!("[UNRESOLVED]   #{i} {kind} writes={wn:?}");
            }
        }
        self.comb_time0_idx = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let always_comb = matches!(
                    &e.item,
                    CombItem::AlwaysBlock {
                        is_always_comb: true,
                        ..
                    } | CombItem::CompiledAlwaysBlock {
                        is_always_comb: true,
                        ..
                    }
                );
                // §9.2.2.2: an always_comb with an EMPTY inferred sensitivity
                // list (no inputs) is held out of the pre-initial settle and
                // fired at the end of the time-0 active region instead (see
                // `comb_time0_deferred`). always_comb blocks WITH inputs still
                // settle at time 0 via normal dirty propagation, so excluding
                // the empty ones here changes nothing for them.
                if always_comb && !e.has_read_deps() {
                    return None;
                }
                if !e.defer_at_time0 && (!e.has_read_deps() || always_comb) {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        // Clone the empty-sensitivity always_comb entries into the deferred
        // list; they fire once at the end of time-0's active region.
        self.comb_time0_deferred = entries
            .iter()
            .filter(|e| {
                let always_comb = matches!(
                    &e.item,
                    CombItem::AlwaysBlock {
                        is_always_comb: true,
                        ..
                    } | CombItem::CompiledAlwaysBlock {
                        is_always_comb: true,
                        ..
                    }
                );
                always_comb && !e.has_read_deps()
            })
            .cloned()
            .collect();
        // Cone-merge OPPORTUNITY analysis (diagnostic only; XEZIM_CONE=1).
        //
        // A compiled-code simulator evaluates whole fanin cones as one
        // function; xezim dispatches each tiny entry separately, paying the
        // per-eval constant every hop. The candidate for merging is a CHAIN:
        // entry A writes signal s, and B is the ONLY reader of s, and s has no
        // other writer — then A+B can become one entry with A's inputs and
        // B's outputs. This pass counts how much of the graph is chain-shaped
        // so the merge transform is built (or rejected) on numbers.
        if std::env::var("XEZIM_CONE").is_ok() {
            use xezim_core::hasher::HashMap;
            let n = entries.len();
            // signal -> reader entries / writer entries
            let mut readers: HashMap<usize, Vec<usize>> = HashMap::default();
            let mut writers: HashMap<usize, Vec<usize>> = HashMap::default();
            for (eidx, e) in entries.iter().enumerate() {
                for &r in e.cold.read_signal_ids.iter() {
                    readers.entry(r as usize).or_default().push(eidx);
                }
                for &w in e.cold.write_signal_ids.iter() {
                    writers.entry(w as usize).or_default().push(eidx);
                }
            }
            // A -> B edge when A writes s, B is s's sole reader, A its sole
            // writer, and B reads nothing else written by a third entry that
            // would break ordering (kept simple: just the sole-reader /
            // sole-writer test — an upper bound on mergeable pairs).
            let mut chain_next: Vec<Option<usize>> = vec![None; n];
            let mut chain_prev_cnt: Vec<u32> = vec![0; n];
            for (eidx, e) in entries.iter().enumerate() {
                let mut nexts: Vec<usize> = Vec::new();
                for &w in e.cold.write_signal_ids.iter() {
                    let w = w as usize;
                    if writers.get(&w).map(|v| v.len()) != Some(1) {
                        nexts.clear();
                        break;
                    }
                    if let Some(rd) = readers.get(&w) {
                        for &b in rd.iter() {
                            if b != eidx {
                                nexts.push(b);
                            }
                        }
                    }
                }
                nexts.sort_unstable();
                nexts.dedup();
                if nexts.len() == 1 && nexts[0] != eidx {
                    chain_next[eidx] = Some(nexts[0]);
                    chain_prev_cnt[nexts[0]] += 1;
                }
            }
            // Walk maximal chains: start where prev_cnt == 0.
            let mut in_chain = 0usize;
            let mut chains = 0usize;
            let mut longest = 0usize;
            let mut len_hist: HashMap<usize, usize> = HashMap::default();
            for start in 0..n {
                if chain_prev_cnt[start] != 0 || chain_next[start].is_none() {
                    continue;
                }
                let mut len = 1usize;
                let mut cur = start;
                let mut guard = 0usize;
                let mut members: Vec<u32> = vec![start as u32];
                while let Some(nx) = chain_next[cur] {
                    // A node with multiple predecessors ends the chain.
                    if chain_prev_cnt[nx] != 1 {
                        break;
                    }
                    len += 1;
                    members.push(nx as u32);
                    cur = nx;
                    guard += 1;
                    if guard > n {
                        break;
                    }
                }
                if len >= 2 {
                    chains += 1;
                    in_chain += len;
                    longest = longest.max(len);
                    *len_hist.entry(len.min(10)).or_insert(0) += 1;
                    self.cone_chains.push(members);
                }
            }
            let mut hist: Vec<(usize, usize)> = len_hist.into_iter().collect();
            hist.sort();
            eprintln!(
                "[CONE] entries={} chain-members={} ({:.1}%) chains={} longest={} len-hist(capped@10)={:?}",
                n,
                in_chain,
                in_chain as f64 * 100.0 / n.max(1) as f64,
                chains,
                longest,
                hist
            );
            eprintln!(
                "[CONE] merging chains would remove {} dispatches ({:.1}% of entries) — upper bound, ordering unchecked",
                in_chain.saturating_sub(chains),
                (in_chain.saturating_sub(chains)) as f64 * 100.0 / n.max(1) as f64
            );
            // Eval-weighted share (needs XEZIM_PROFILE_TIMING=1 and is printed
            // at end-of-run instead when counts exist): static entry share
            // overstates the win if the HOT entries are not chain-shaped.
            self.cone_chain_member = {
                let mut v = vec![false; n];
                for (i, nx) in chain_next.iter().enumerate() {
                    if nx.is_some() || chain_prev_cnt[i] > 0 {
                        v[i] = true;
                    }
                }
                v
            };
        }
        if std::env::var("XEZIM_LAYOUT").is_ok() {
            eprintln!(
                "[LAYOUT] CombEntry={}B CombItem={}B Value={}B entries={} SensitivityId={}B Expression={}B EdgeSensitiveBlock={}B edge_blocks={} sens_terms={}",
                std::mem::size_of::<CombEntry>(),
                std::mem::size_of::<CombItem>(),
                std::mem::size_of::<Value>(),
                entries.len(),
                std::mem::size_of::<SensitivityId>(),
                std::mem::size_of::<Expression>(),
                std::mem::size_of::<EdgeSensitiveBlock>(),
                self.edge_blocks.len(),
                self.edge_blocks
                    .iter()
                    .map(|b| b.resolved_sensitivities.capacity())
                    .sum::<usize>()
            );
        }
        self.comb_writer_index = None;
        self.fuse_vector_net_delays(&mut entries);
        self.comb_entries = entries;
        self.rebuild_packed_seg_deps();
        self.rebuild_sig_range_deps();
        if !dynamic_static_proxy_added {
            self.write_prepared_comb_cache();
        }
        self.apply_negative_timing();
        // Drop AST storage for items we've consumed into comb_entries.
        // continuous_assigns live on in CombItem::ContAssign (fallback) or
        // as DirectCopy / FusedGate / CompiledContAssign; the source Vec in
        // the module is no longer read. Same for combinational always blocks
        // — edge-sensitive ones were moved into self.edge_blocks earlier.
        self.drop_comb_source_ast();
    }

    /// §10.3, §10.9.1, §7.6: `assign c[0] = '{a, b};` on a multi-dimensional
    /// unpacked array drives each element of the row. A row has no signal of
    /// its own, so as one assignment it drove nothing and every element read
    /// x. The pattern is split over the dimensions left below the row's
    /// constant indices, as for a whole-array pattern assign, and each element
    /// assignment keeps the row's own selects.
    fn row_pattern_assign_parts(
        module: &ElaboratedModule,
        ca: &crate::compiler::elaborate::ContinuousAssignment,
        decl_dims: &xezim_core::shared_names::SharedSliceMap<(i64, i64)>,
        params: &HashMap<String, Value>,
    ) -> Option<Vec<crate::compiler::elaborate::ContinuousAssignment>> {
        let f = ca.as_full()?;
        // #1865, §10.7: a row may be driven by a whole fixed-size unpacked
        // array as well as by an assignment pattern (`assign rs[1] = src;`).
        let rhs_is_pattern = matches!(f.rhs.kind, ExprKind::AssignmentPattern(_));
        let rhs_array_len = match &f.rhs.kind {
            ExprKind::Ident(rh) if rh.path.iter().all(|s| s.selects.is_empty()) => {
                let rn = Self::resolve_hier_name_static(rh, module);
                module
                    .arrays
                    .get(rn.as_str())
                    .map(|&(lo, hi, _)| (hi - lo).abs() + 1)
            }
            _ => None,
        };
        // §7.6: a multi-dimensional source (`assign d[1] = src;` with a 2-D
        // `src` and a 3-D `d`) is paired with the row element by element.
        let rhs_nd_dims = match &f.rhs.kind {
            ExprKind::Ident(rh) => match rh.path.as_slice() {
                [rs] if rs.selects.is_empty() => {
                    decl_dims.get(&rs.name.name).filter(|d| d.len() >= 2)
                }
                _ => None,
            },
            _ => None,
        };
        if !rhs_is_pattern && rhs_array_len.is_none() && rhs_nd_dims.is_none() {
            return None;
        }
        let mut idx_exprs: Vec<&Expression> = Vec::new();
        let mut cur = &f.lhs;
        while let ExprKind::Index { expr, index } = &cur.kind {
            idx_exprs.push(index);
            cur = expr;
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        let [seg] = h.path.as_slice() else {
            return None;
        };
        if idx_exprs.is_empty() || !seg.selects.is_empty() {
            return None;
        }
        idx_exprs.reverse();
        let name = &seg.name.name;
        let dims = decl_dims.get(name)?;
        let k = idx_exprs.len();
        if k >= dims.len() {
            return None;
        }
        if let Some(sdims) = rhs_nd_dims {
            return Self::row_from_nd_array_parts(f, &idx_exprs, dims, sdims, params);
        }
        if let Some(rl) = rhs_array_len {
            // §7.6: the source is a 1-D array, so the row must have one
            // unpacked dimension of the same size; a deeper row (`d[1]` of a
            // 3-D `d`) is laid out below by its first dimension only.
            if dims.len() - k != 1 {
                return None;
            }
            let row_len = dims[k..]
                .iter()
                .fold(1i64, |acc, &(l, r)| acc.saturating_mul((r - l).abs() + 1));
            if rl != row_len {
                return None;
            }
        }
        for (ie, &(l, r)) in idx_exprs.iter().zip(dims) {
            let i = crate::compiler::elaborate::const_eval_i64_with_params(ie, Some(params))?;
            if i < l.min(r) || i > l.max(r) {
                return None;
            }
        }
        // The row's remaining dimensions, under the array's own name: the
        // parts come back as `name[j]...`, and only their indices are kept.
        let mut row_dims = xezim_core::shared_names::SharedSliceMap::default();
        row_dims.insert(name.clone(), dims[k..].to_vec());
        let parts = if rhs_is_pattern {
            module.whole_array_driver_parts(cur, &f.rhs, f.delay, &row_dims)?
        } else {
            // #1865: the row's base is a 2-D/N-D array, so it is absent from
            // `module.arrays` and the whole-array pairing rejects it. Present
            // the row under its own name with the row's own extent, alongside
            // the source array's real entry.
            let ExprKind::Ident(rh) = &f.rhs.kind else {
                return None;
            };
            let rn = Self::resolve_hier_name_static(rh, module);
            let elem_w = module
                .arrays_2d
                .get(name)
                .map(|t| t.2)
                .or_else(|| module.arrays_nd.get(name).map(|t| t.1))
                .unwrap_or(0);
            let (rl, rr) = dims[k];
            let mut row_arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
            row_arrays.insert(name.clone(), (rl.min(rr), rl.max(rr), elem_w));
            let &(slo, shi, sw) = module.arrays.get(rn.as_str())?;
            row_arrays.insert(rn.clone(), (slo.min(shi), slo.max(shi), sw));
            let mut row_desc = module.descending_arrays.clone();
            if rl > rr {
                row_desc.insert(name.clone());
            } else {
                row_desc.remove(name);
            }
            crate::compiler::elaborate::whole_array_assign_parts_dir_with_params(
                cur,
                &f.rhs,
                f.delay,
                &row_arrays,
                Some(&row_desc),
                Some(&row_dims),
                Some(params),
            )?
        };
        Some(
            parts
                .into_iter()
                .map(|p| {
                    let p_full = p.into_full();
                    let mut elem_idx: Vec<Expression> = Vec::new();
                    let mut e = p_full.lhs;
                    while let ExprKind::Index { expr, index } = e.kind {
                        elem_idx.push(*index);
                        e = *expr;
                    }
                    let lhs = elem_idx.into_iter().rev().fold(f.lhs.clone(), |acc, ix| {
                        Expression::new(
                            ExprKind::Index {
                                expr: Box::new(acc),
                                index: Box::new(ix),
                            },
                            f.lhs.span,
                        )
                    });
                    crate::compiler::elaborate::ContinuousAssignment::Full(Box::new(
                        crate::compiler::elaborate::FullContinuousAssignment {
                            lhs,
                            rhs: p_full.rhs,
                            ..f.clone()
                        },
                    ))
                })
                .collect(),
        )
    }

    /// §7.6, §10.3: `assign d[i] = src;` where `src` has the same unpacked
    /// shape as the row below `d[i]` (same number of dimensions, same size in
    /// each): one element assignment per position, the left bound of each
    /// dimension pairing with the left bound of the other side.
    fn row_from_nd_array_parts(
        f: &crate::compiler::elaborate::FullContinuousAssignment,
        idx_exprs: &[&Expression],
        dims: &[(i64, i64)],
        sdims: &[(i64, i64)],
        params: &HashMap<String, Value>,
    ) -> Option<Vec<crate::compiler::elaborate::ContinuousAssignment>> {
        let row = &dims[idx_exprs.len()..];
        let ext = |&(l, r): &(i64, i64)| (r - l).abs() + 1;
        if row.len() != sdims.len() || row.iter().map(ext).ne(sdims.iter().map(ext)) {
            return None;
        }
        for (ie, &(l, r)) in idx_exprs.iter().zip(dims) {
            let i = crate::compiler::elaborate::const_eval_i64_with_params(ie, Some(params))?;
            if i < l.min(r) || i > l.max(r) {
                return None;
            }
        }
        let total = row.iter().map(ext).product::<i64>();
        if total > 1 << 16 {
            return None;
        }
        let at = |(l, r): (i64, i64), j: i64| if l <= r { l + j } else { l - j };
        let mut parts = Vec::with_capacity(total as usize);
        for flat in 0..total {
            let mut pos = Vec::with_capacity(row.len());
            let mut rem = flat;
            for d in row.iter().rev() {
                pos.push(rem % ext(d));
                rem /= ext(d);
            }
            pos.reverse();
            let mut lhs = f.lhs.clone();
            let mut rhs = f.rhs.clone();
            for (k, &j) in pos.iter().enumerate() {
                lhs = Self::index_expr(&lhs, at(row[k], j));
                rhs = Self::index_expr(&rhs, at(sdims[k], j));
            }
            parts.push(crate::compiler::elaborate::ContinuousAssignment::Full(Box::new(
                crate::compiler::elaborate::FullContinuousAssignment {
                    lhs,
                    rhs,
                    ..f.clone()
                },
            )));
        }
        Some(parts)
    }

    /// Lower a continuous whole/slice/row unpacked-array assignment into
    /// [`CombItem::BulkArrayCopy`] runs, preserving declared ascending /
    /// descending element correspondence without expanding per-element AST nodes.
    /// The operand shapes `try_build_bulk_array_copy` can lower: a whole
    /// array, a slice on either side, or a row (§7.6, §10.3). Checked before
    /// the scope inference, so an ordinary continuous assignment (most of a
    /// netlist's) pays one match, not a name build.
    fn bulk_array_copy_shape(lhs: &Expression, rhs: &Expression) -> bool {
        matches!(
            (&lhs.kind, &rhs.kind),
            (ExprKind::Ident(_), ExprKind::Ident(_))
                | (ExprKind::Ident(_), ExprKind::Index { .. })
                | (ExprKind::RangeSelect(_), _)
                | (_, ExprKind::RangeSelect(_))
        )
    }

    fn try_build_bulk_array_copy(
        &self,
        lhs: &Expression,
        rhs: &Expression,
        scope_hint: Option<&str>,
    ) -> Option<(Vec<super::comb_network::BulkCopyRun>, Vec<usize>, Vec<usize>)> {
        use super::comb_network::BulkCopyRun;
        use crate::ast::expr::RangeKind;
        use crate::compiler::elaborate::{const_eval_i64_with_params, eval_const_expr_val_env};

        enum ArraySpec {
            OneD {
                first: usize,
                lo: i64,
                hi: i64,
                desc: bool,
            },
            Nd {
                first: usize,
                shape: Vec<(i64, i64)>,
                descs: Vec<bool>,
            },
        }

        let dotted_ok = |h: &crate::ast::expr::HierarchicalIdentifier| -> bool {
            h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) && !h.path.is_empty()
        };
        let top_prefix = format!("{}.", self.module.name);
        let resolve_array_spec = |h: &crate::ast::expr::HierarchicalIdentifier| -> Option<ArraySpec> {
            if !dotted_ok(h) {
                return None;
            }
            let raw = Self::resolve_hier_name_static(h, &self.module);
            let mut cands: Vec<String> = Vec::with_capacity(3);
            if h.path.len() == 1
                && let Some(sc) = scope_hint
            {
                cands.push(format!("{sc}.{raw}"));
            }
            cands.push(raw.clone());
            if let Some(stripped) = raw.strip_prefix(&top_prefix) {
                cands.push(stripped.to_string());
            }
            let cand = cands.into_iter().find(|n| {
                self.array_first_id.contains_key(n.as_str())
                    || self.array_nd_first_id.contains_key(n.as_str())
            })?;
            let n = cand.as_str();
            if self.has_dynamic_array(n)
                || self.has_queue_var(n)
                || self.has_assoc_entry(n)
                || self.module.resolved_net_kinds.contains_key(n)
            {
                return None;
            }
            if let Some(dt) = self.module.var_decl_types.get(n) {
                let r = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
                if matches!(r, DataType::Struct(su) if !su.packed)
                    || super::elaborate::is_type_real_resolved(dt, &self.module.typedef_types)
                {
                    return None;
                }
            }
            if let Some(&(first, lo, hi)) = self.array_first_id.get(n) {
                if hi < lo {
                    return None;
                }
                if !is_packed_id(first)
                    && (self.signal_real.get(first).copied().unwrap_or(false)
                        || self.sdf_delays.get(first).copied().unwrap_or(0) != 0
                        || self
                            .module_paths
                            .as_ref()
                            .is_some_and(|p| (first..first + (hi - lo + 1) as usize).any(|id| p.is_path_net(id))))
                {
                    return None;
                }
                let desc = self.module.descending_arrays.contains(n);
                return Some(ArraySpec::OneD {
                    first,
                    lo,
                    hi,
                    desc,
                });
            }
            if let Some((first, shape)) = self.array_nd_first_id.get(n) {
                if shape.iter().any(|&(lo, hi)| hi < lo) {
                    return None;
                }
                let total = shape.iter().fold(1usize, |acc, &(lo, hi)| {
                    acc.saturating_mul((hi - lo + 1) as usize)
                });
                if !is_packed_id(*first)
                    && (self.signal_real.get(*first).copied().unwrap_or(false)
                        || self.sdf_delays.get(*first).copied().unwrap_or(0) != 0
                        || self
                            .module_paths
                            .as_ref()
                            .is_some_and(|p| (*first..*first + total).any(|id| p.is_path_net(id))))
                {
                    return None;
                }
                let descs = match self.module.unpacked_decl_dims.get(n) {
                    Some(dd) if dd.len() == shape.len() => {
                        dd.iter().map(|&(l, r)| l > r).collect()
                    }
                    _ => vec![false; shape.len()],
                };
                return Some(ArraySpec::Nd {
                    first: *first,
                    shape: shape.clone(),
                    descs,
                });
            }
            None
        };

        let mut runs: Vec<BulkCopyRun> = Vec::new();
        let params = &self.module.parameters;

        match (&lhs.kind, &rhs.kind) {
            // Case 1: whole-array `assign dst = src;` (1-D, 2-D, or N-D).
            (ExprKind::Ident(lh), ExprKind::Ident(rh)) => {
                match (resolve_array_spec(lh)?, resolve_array_spec(rh)?) {
                    (
                        ArraySpec::OneD {
                            first: df,
                            lo: dlo,
                            hi: dhi,
                            desc: ddesc,
                        },
                        ArraySpec::OneD {
                            first: sf,
                            lo: slo,
                            hi: shi,
                            desc: sdesc,
                        },
                    ) => {
                        let dlen = (dhi - dlo + 1) as usize;
                        let slen = (shi - slo + 1) as usize;
                        if dlen != slen || dlen == 0 {
                            return None;
                        }
                        runs.push(BulkCopyRun {
                            dst_first: if ddesc { df + dlen - 1 } else { df },
                            src_first: if sdesc { sf + slen - 1 } else { sf },
                            len: dlen,
                            dst_step: if ddesc { -1 } else { 1 },
                            src_step: if sdesc { -1 } else { 1 },
                        });
                    }
                    (
                        ArraySpec::Nd {
                            first: df,
                            shape: dshape,
                            descs: ddescs,
                        },
                        ArraySpec::Nd {
                            first: sf,
                            shape: sshape,
                            descs: sdescs,
                        },
                    ) => {
                        if dshape.len() != sshape.len() || dshape.is_empty() {
                            return None;
                        }
                        let dlens: Vec<usize> =
                            dshape.iter().map(|&(lo, hi)| (hi - lo + 1) as usize).collect();
                        let slens: Vec<usize> =
                            sshape.iter().map(|&(lo, hi)| (hi - lo + 1) as usize).collect();
                        if dlens != slens {
                            return None;
                        }
                        let total: usize = dlens.iter().product();
                        if total == 0 {
                            return None;
                        }
                        if ddescs == sdescs && !ddescs.iter().any(|&d| d) {
                            runs.push(BulkCopyRun {
                                dst_first: df,
                                src_first: sf,
                                len: total,
                                dst_step: 1,
                                src_step: 1,
                            });
                        } else {
                            let ndim = dlens.len();
                            let inner_len = dlens[ndim - 1];
                            let d_step = if ddescs[ndim - 1] { -1isize } else { 1isize };
                            let s_step = if sdescs[ndim - 1] { -1isize } else { 1isize };
                            let d_inner_start = if ddescs[ndim - 1] { inner_len - 1 } else { 0 };
                            let s_inner_start = if sdescs[ndim - 1] { inner_len - 1 } else { 0 };
                            let mut dst_strides = vec![1usize; ndim];
                            let mut src_strides = vec![1usize; ndim];
                            for k in (0..ndim - 1).rev() {
                                dst_strides[k] = dst_strides[k + 1] * dlens[k + 1];
                                src_strides[k] = src_strides[k + 1] * slens[k + 1];
                            }
                            fn emit_rows(
                                dim: usize,
                                d_off: usize,
                                s_off: usize,
                                dlens: &[usize],
                                ddescs: &[bool],
                                sdescs: &[bool],
                                d_strides: &[usize],
                                s_strides: &[usize],
                                df: usize,
                                sf: usize,
                                d_inner_start: usize,
                                s_inner_start: usize,
                                d_step: isize,
                                s_step: isize,
                                out: &mut Vec<BulkCopyRun>,
                            ) {
                                if dim + 1 == dlens.len() {
                                    out.push(BulkCopyRun {
                                        dst_first: df + d_off + d_inner_start,
                                        src_first: sf + s_off + s_inner_start,
                                        len: dlens[dim],
                                        dst_step: d_step,
                                        src_step: s_step,
                                    });
                                    return;
                                }
                                let n = dlens[dim];
                                for pos in 0..n {
                                    let dp = if ddescs[dim] { n - 1 - pos } else { pos };
                                    let sp = if sdescs[dim] { n - 1 - pos } else { pos };
                                    emit_rows(
                                        dim + 1,
                                        d_off + dp * d_strides[dim],
                                        s_off + sp * s_strides[dim],
                                        dlens,
                                        ddescs,
                                        sdescs,
                                        d_strides,
                                        s_strides,
                                        df,
                                        sf,
                                        d_inner_start,
                                        s_inner_start,
                                        d_step,
                                        s_step,
                                        out,
                                    );
                                }
                            }
                            emit_rows(
                                0,
                                0,
                                0,
                                &dlens,
                                &ddescs,
                                &sdescs,
                                &dst_strides,
                                &src_strides,
                                df,
                                sf,
                                d_inner_start,
                                s_inner_start,
                                d_step,
                                s_step,
                                &mut runs,
                            );
                        }
                    }
                    _ => return None,
                }
            }
            // Case 2: constant 1-D slice `assign dst[a:b] = src[c:d];` (or whole 1-D side).
            _ if matches!(lhs.kind, ExprKind::RangeSelect(_))
                || matches!(rhs.kind, ExprKind::RangeSelect(_)) =>
            {
                let resolve_1d_slice = |e: &Expression| -> Option<(usize, usize, isize)> {
                    match &e.kind {
                        ExprKind::Ident(h) => {
                            let ArraySpec::OneD { first, lo, hi, desc } = resolve_array_spec(h)?
                            else {
                                return None;
                            };
                            let len = (hi - lo + 1) as usize;
                            let start = if desc { first + len - 1 } else { first };
                            Some((start, len, if desc { -1 } else { 1 }))
                        }
                        ExprKind::RangeSelect(bx_range_select5) => {let (base, kind, left, right) = (&bx_range_select5.expr, &bx_range_select5.kind, &bx_range_select5.left, &bx_range_select5.right);
                            let ExprKind::Ident(h) = &base.kind else {
                                return None;
                            };
                            let ArraySpec::OneD { first, lo, hi, desc } = resolve_array_spec(h)?
                            else {
                                return None;
                            };
                            if eval_const_expr_val_env(left, params).has_xz()
                                || eval_const_expr_val_env(right, params).has_xz()
                            {
                                return None;
                            }
                            let lv = const_eval_i64_with_params(left, Some(params))?;
                            let rv = const_eval_i64_with_params(right, Some(params))?;
                            match kind {
                                RangeKind::Constant => {
                                    if lv.min(rv) < lo || lv.max(rv) > hi {
                                        return None;
                                    }
                                    let len = (lv.abs_diff(rv) + 1) as usize;
                                    let start = first + (lv - lo) as usize;
                                    let step = if lv <= rv { 1 } else { -1 };
                                    Some((start, len, step))
                                }
                                RangeKind::IndexedUp | RangeKind::IndexedDown => {
                                    if rv <= 0 {
                                        return None;
                                    }
                                    let (slo, shi) = if matches!(kind, RangeKind::IndexedUp) {
                                        (lv, lv + rv - 1)
                                    } else {
                                        (lv - rv + 1, lv)
                                    };
                                    if slo < lo || shi > hi {
                                        return None;
                                    }
                                    let (start_idx, step) = if desc { (shi, -1) } else { (slo, 1) };
                                    let start = first + (start_idx - lo) as usize;
                                    Some((start, rv as usize, step))
                                }
                            }
                        }
                        _ => None,
                    }
                };
                let (d_start, d_len, d_step) = resolve_1d_slice(lhs)?;
                let (s_start, s_len, s_step) = resolve_1d_slice(rhs)?;
                if d_len != s_len || d_len == 0 {
                    return None;
                }
                runs.push(BulkCopyRun {
                    dst_first: d_start,
                    src_first: s_start,
                    len: d_len,
                    dst_step: d_step,
                    src_step: s_step,
                });
            }
            // Case 3: constant row `assign dst = src[row];`.
            (ExprKind::Ident(lh), ExprKind::Index { expr, index }) => {
                let ExprKind::Ident(rh) = &expr.kind else {
                    return None;
                };
                let ArraySpec::OneD {
                    first: df,
                    lo: dlo,
                    hi: dhi,
                    desc: ddesc,
                } = resolve_array_spec(lh)?
                else {
                    return None;
                };
                let ArraySpec::Nd {
                    first: sf,
                    shape: sshape,
                    descs: sdescs,
                } = resolve_array_spec(rh)?
                else {
                    return None;
                };
                if sshape.len() != 2 {
                    return None;
                }
                if eval_const_expr_val_env(index, params).has_xz() {
                    return None;
                }
                let row = const_eval_i64_with_params(index, Some(params))?;
                let (rlo, rhi) = sshape[0];
                if row < rlo || row > rhi {
                    return None;
                }
                let (ilo, ihi) = sshape[1];
                let dlen = (dhi - dlo + 1) as usize;
                let ilen = (ihi - ilo + 1) as usize;
                if dlen != ilen || dlen == 0 {
                    return None;
                }
                let s_row_first = sf + ((row - rlo) as usize) * ilen;
                let sdesc = sdescs[1];
                runs.push(BulkCopyRun {
                    dst_first: if ddesc { df + dlen - 1 } else { df },
                    src_first: if sdesc { s_row_first + ilen - 1 } else { s_row_first },
                    len: dlen,
                    dst_step: if ddesc { -1 } else { 1 },
                    src_step: if sdesc { -1 } else { 1 },
                });
            }
            _ => return None,
        }

        // Drop trivial self-copies.
        runs.retain(|r| !(r.dst_first == r.src_first && r.dst_step == r.src_step));
        let mut rids = Vec::new();
        let mut wids = Vec::new();
        for r in &runs {
            if !is_packed_id(r.src_first) {
                rids.reserve(r.len);
                let mut s = r.src_first as isize;
                for _ in 0..r.len {
                    rids.push(s as usize);
                    s += r.src_step;
                }
            }
            if !is_packed_id(r.dst_first) {
                wids.reserve(r.len);
                let mut d = r.dst_first as isize;
                for _ in 0..r.len {
                    wids.push(d as usize);
                    d += r.dst_step;
                }
            }
        }
        Some((runs, rids, wids))
    }

    /// Record a resolved whole unpacked-array read without allocating O(N) strings
    /// or large edge tables (#1716).
    fn record_whole_array_read(
        war: WholeArrayRead,
        rids: &mut Vec<usize>,
        read_packed_segs: &mut Vec<usize>,
        read_sig_ranges: &mut Vec<(usize, usize)>,
    ) {
        const SMALL_ARRAY_INLINE_LIMIT: usize = 256;
        match war {
            WholeArrayRead::PackedSeg(seg) => {
                if !read_packed_segs.contains(&seg) {
                    read_packed_segs.push(seg);
                }
            }
            WholeArrayRead::Signals { first_id, count } => {
                if count <= SMALL_ARRAY_INLINE_LIMIT {
                    Self::extend_new_ids(rids, (first_id..first_id + count).collect());
                } else {
                    let range = (first_id, first_id + count);
                    if !read_sig_ranges.contains(&range) {
                        read_sig_ranges.push(range);
                    }
                }
            }
        }
    }

    /// Build `packed_seg_deps`: for every [`CombItem::BulkArrayCopy`] entry
    /// or combinational reader of a [`PackedMem`] source segment, record that
    /// entry in `packed_seg_deps[seg]` so writes to that packed segment wake it.
    pub(super) fn rebuild_packed_seg_deps(&mut self) {
        let n_segs = self.packed.num_segs();
        self.packed_seg_deps = vec![Vec::new(); n_segs];
        self.packed_seg_dirty = vec![false; n_segs];
        self.dirty_packed_segs.clear();
        if n_segs == 0 {
            return;
        }
        let mut add_seg = |seg: usize, eidx: u32| {
            if seg < self.packed_seg_deps.len() {
                let deps = &mut self.packed_seg_deps[seg];
                if deps.last() != Some(&eidx) && !deps.contains(&eidx) {
                    deps.push(eidx);
                }
            }
        };
        for (eidx, entry) in self.comb_entries.iter().enumerate() {
            if let CombItem::BulkArrayCopy { runs } = &entry.item {
                for run in runs.iter() {
                    if is_packed_id(run.src_first) {
                        add_seg(packed_mem::packed_seg_idx(run.src_first), eidx as u32);
                    }
                }
            }
            for &seg in &entry.cold.read_packed_segs {
                add_seg(seg, eidx as u32);
            }
        }
    }

    /// Build `sig_range_deps`: sorted disjoint `(first_id, end_id, entries)`
    /// for large non-packed unpacked arrays read whole or dynamically indexed.
    pub(super) fn rebuild_sig_range_deps(&mut self) {
        let mut pairs: Vec<((usize, usize), u32)> = Vec::new();
        for (eidx, entry) in self.comb_entries.iter().enumerate() {
            for &(lo, hi) in &entry.cold.read_sig_ranges {
                if lo < hi {
                    pairs.push(((lo, hi), eidx as u32));
                }
            }
        }
        pairs.sort_unstable();
        self.sig_range_deps.clear();
        for ((lo, hi), eidx) in pairs {
            if let Some((last_lo, last_hi, deps)) = self.sig_range_deps.last_mut()
                && *last_lo == lo
                && *last_hi == hi
            {
                if deps.last() != Some(&eidx) {
                    deps.push(eidx);
                }
            } else {
                self.sig_range_deps.push((lo, hi, vec![eidx]));
            }
        }
    }
}

/// Where the combinational topological sort breaks a cycle (§4.4, §4.7).
///
/// Kahn's sort stalls when every unplaced entry waits for another one, and
/// it must then place an entry ahead of a writer it reads. Built at the
/// first stall from the strongly connected components of the unplaced
/// graph, this picks that entry only from a component every outside writer
/// of which is placed, so an entry downstream of a cycle is never run ahead
/// of the cycle; within the component it picks an entry a change can enter
/// through and after which most of the component's entries become ready,
/// so the cycle's driver runs before its readers rather than a reader on
/// the driver's previous value (see the ranking in `new`). The remaining
/// tie-break is the highest entry index, as before.
pub(super) struct CombCycleCutter {
    /// Component of every node (entries and join nodes).
    comp: Vec<u32>,
    /// Edges into a component from unplaced nodes outside it.
    outside_in: Vec<u32>,
    /// Candidates of each cyclic component, best first (CSR over `comp`).
    cand_offsets: Vec<u32>,
    cand: Vec<u32>,
    /// Next candidate to try in each cyclic component.
    cursor: Vec<u32>,
    /// Cyclic components with no unplaced outside writer, most recent last.
    ready: Vec<u32>,
}

impl CombCycleCutter {
    /// `n` real entries (nodes `0..n`) and join nodes after them, the
    /// successor lists in CSR form, and the nodes placed so far.
    #[inline(never)]
    pub(super) fn new(
        n: usize,
        succ_offsets: &[u32],
        succ_entries: &[u32],
        placed: &[bool],
        outside_reads: &[u32],
    ) -> Self {
        let n_nodes = placed.len();
        let succ = |v: usize| &succ_entries[succ_offsets[v] as usize..succ_offsets[v + 1] as usize];
        // Tarjan's algorithm over the unplaced nodes, iterative so a long
        // chain cannot overflow the stack.
        const NONE: u32 = u32::MAX;
        let mut index = vec![NONE; n_nodes];
        let mut low = vec![0u32; n_nodes];
        let mut on_stack = vec![false; n_nodes];
        let mut stack: Vec<u32> = Vec::new();
        let mut call: Vec<(u32, u32)> = Vec::new();
        let mut comp = vec![NONE; n_nodes];
        let mut comp_size: Vec<u32> = Vec::new();
        let mut next = 0u32;
        for root in 0..n_nodes {
            if placed[root] {
                comp[root] = comp_size.len() as u32;
                comp_size.push(1);
                continue;
            }
            if index[root] != NONE {
                continue;
            }
            index[root] = next;
            low[root] = next;
            next += 1;
            stack.push(root as u32);
            on_stack[root] = true;
            call.push((root as u32, succ_offsets[root]));
            while let Some(&mut (v, ref mut pos)) = call.last_mut() {
                let v = v as usize;
                if *pos < succ_offsets[v + 1] {
                    let w = succ_entries[*pos as usize] as usize;
                    *pos += 1;
                    if placed[w] {
                        continue;
                    }
                    if index[w] == NONE {
                        index[w] = next;
                        low[w] = next;
                        next += 1;
                        stack.push(w as u32);
                        on_stack[w] = true;
                        call.push((w as u32, succ_offsets[w]));
                    } else if on_stack[w] && index[w] < low[v] {
                        low[v] = index[w];
                    }
                    continue;
                }
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    let p = p as usize;
                    if low[v] < low[p] {
                        low[p] = low[v];
                    }
                }
                if low[v] == index[v] {
                    let c = comp_size.len() as u32;
                    let mut size = 0u32;
                    while let Some(w) = stack.pop() {
                        on_stack[w as usize] = false;
                        comp[w as usize] = c;
                        size += 1;
                        if w as usize == v {
                            break;
                        }
                    }
                    comp_size.push(size);
                }
            }
        }
        drop((index, low, on_stack, stack, call));
        let n_comp = comp_size.len();
        let mut outside_in = vec![0u32; n_comp];
        for a in (0..n_nodes).filter(|&a| !placed[a]) {
            for &b in succ(a) {
                let b = b as usize;
                if !placed[b] && comp[b] != comp[a] {
                    outside_in[comp[b] as usize] += 1;
                }
            }
        }
        // Candidates: the real entries of each cyclic component. First those
        // with an input from outside the component (a signal no
        // combinational entry writes, or an edge from another component):
        // a change can enter the cycle only through one of them, while an
        // entry that reads only the cycle would pass a stale value on.
        // Then by how many of the component's entries become ready, without
        // another cut, once the candidate is placed (the readers that then
        // run on its new value), then by the edges it sends to its own
        // component (an edge into a join node counts once per reader of the
        // join in the component), then by the fewest edges it takes from it,
        // then by the highest index.
        let mut cand_offsets = vec![0u32; n_comp + 1];
        for a in 0..n {
            if comp_size[comp[a] as usize] > 1 {
                cand_offsets[comp[a] as usize + 1] += 1;
            }
        }
        for c in 0..n_comp {
            cand_offsets[c + 1] += cand_offsets[c];
        }
        let mut fill = cand_offsets[..n_comp].to_vec();
        let mut cand = vec![0u32; cand_offsets[n_comp] as usize];
        // In-component indegree of every node of a cyclic component, and
        // whether an entry has an input from outside its component.
        let mut inner_in = vec![0u32; n_nodes];
        let mut outside_input: Vec<bool> = (0..n).map(|a| outside_reads[a] > 0).collect();
        for a in 0..n_nodes {
            let c = comp[a];
            for &b in succ(a) {
                let b = b as usize;
                if comp[b] == c {
                    inner_in[b] += 1;
                } else if b < n {
                    outside_input[b] = true;
                }
            }
        }
        // (outside input, ready entries, edges out, edges in) per entry.
        let mut rank: Vec<(bool, u32, u32, u32)> = vec![(false, 0, 0, 0); n];
        let mut left = vec![0u32; n_nodes];
        let mut stamp = vec![u32::MAX; n_nodes];
        let mut work: Vec<u32> = Vec::new();
        for a in 0..n {
            let c = comp[a];
            if comp_size[c as usize] <= 1 {
                continue;
            }
            cand[fill[c as usize] as usize] = a as u32;
            fill[c as usize] += 1;
            let mut out = 0u32;
            for &s in succ(a) {
                let s = s as usize;
                if comp[s] != c {
                    continue;
                }
                if s < n {
                    out += 1;
                } else {
                    out += succ(s).iter().filter(|&&r| comp[r as usize] == c).count() as u32;
                }
            }
            // The cascade is cut off after a budget of edges, so a large
            // component costs at most about a million edge visits in all.
            let cands = (cand_offsets[c as usize + 1] - cand_offsets[c as usize]) as usize;
            let mut budget = ((1usize << 20) / cands).max(64);
            let mut ready = 0u32;
            stamp[a] = a as u32;
            left[a] = 0;
            work.clear();
            work.push(a as u32);
            'cascade: while let Some(v) = work.pop() {
                for &w in succ(v as usize) {
                    let w = w as usize;
                    if comp[w] != c || stamp[w] == a as u32 && left[w] == 0 {
                        continue;
                    }
                    if budget == 0 {
                        break 'cascade;
                    }
                    budget -= 1;
                    if stamp[w] != a as u32 {
                        stamp[w] = a as u32;
                        left[w] = inner_in[w];
                    }
                    left[w] -= 1;
                    if left[w] == 0 {
                        if w < n {
                            ready += 1;
                        }
                        work.push(w as u32);
                    }
                }
            }
            rank[a] = (outside_input[a], ready, out, inner_in[a]);
        }
        drop((left, stamp, work, inner_in, outside_input));
        for c in 0..n_comp {
            let (lo, hi) = (cand_offsets[c] as usize, cand_offsets[c + 1] as usize);
            if hi - lo > 1 {
                cand[lo..hi].sort_unstable_by(|&x, &y| {
                    let (rx, ry) = (rank[x as usize], rank[y as usize]);
                    ry.0.cmp(&rx.0)
                        .then(ry.1.cmp(&rx.1))
                        .then(ry.2.cmp(&rx.2))
                        .then(rx.3.cmp(&ry.3))
                        .then(y.cmp(&x))
                });
            }
        }
        let cursor = cand_offsets[..n_comp].to_vec();
        let ready = (0..n_comp as u32)
            .filter(|&c| comp_size[c as usize] > 1 && outside_in[c as usize] == 0)
            .collect();
        Self {
            comp,
            outside_in,
            cand_offsets,
            cand,
            cursor,
            ready,
        }
    }

    /// The entry to place ahead of its writers at a stall, if any.
    pub(super) fn pick(&mut self, placed: &[bool]) -> Option<usize> {
        while let Some(&c) = self.ready.last() {
            let c = c as usize;
            let end = self.cand_offsets[c + 1];
            while self.cursor[c] < end {
                let a = self.cand[self.cursor[c] as usize] as usize;
                if !placed[a] {
                    return Some(a);
                }
                self.cursor[c] += 1;
            }
            self.ready.pop();
        }
        None
    }

    /// Note that node `a` was placed: the components it feeds lose an
    /// outside writer.
    #[inline]
    pub(super) fn placed(&mut self, a: usize, succ: &[u32]) {
        let ca = self.comp[a];
        for &b in succ {
            let cb = self.comp[b as usize];
            if cb != ca {
                let left = &mut self.outside_in[cb as usize];
                if *left == 0 {
                    continue;
                }
                *left -= 1;
                if *left == 0 && self.cand_offsets[cb as usize] < self.cand_offsets[cb as usize + 1]
                {
                    self.ready.push(cb);
                }
            }
        }
    }
}
