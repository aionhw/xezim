//! Scheduler state: NBA entries, waiters, edge-sensitive blocks, sensitivity and edge kinds.

use super::*;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SimOutput {
    pub time: u64,
    pub message: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct NbaEntry {
    pub(super) value: Value,
    pub(super) resolved_id: Option<usize>,
    /// §10.4.2 / §6.21 / §8.14 / §7.8.6 / §10.10: cold context for a
    /// partial / selected / collection / class-property or whole-unpacked
    /// NBA. Boxed so the common whole-signal NBA (only `value` +
    /// `resolved_id`) stays ~64–80 B instead of ~350 B inline. A fast NBA
    /// (see `NbaEntry::value`/`resolved_id`) leaves this `None`.
    pub(super) slow: Option<Box<NbaSlow>>,
}

/// The cold, rarely-simultaneously-set fields of an `NbaEntry`, boxed behind
/// it so a hot whole-signal NBA does not carry ~280 B of `Option`s inline.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct NbaSlow {
    /// §8.25, §10.4.2: static properties belong to the scheduling specialization.
    pub(super) specialization: Option<(String, String)>,
    /// §10.10: captured elements of a whole unpacked-array assignment.
    pub(super) elements: Option<Vec<Value>>,
    /// §7.2.1, §10.4.2: the captured value of an unpacked struct with queue,
    /// dynamic or associative members, as a pattern, and the statement that
    /// frees it after the store.
    pub(super) struct_pattern: Option<Box<(Expression, Option<Statement>)>>,
    pub(super) lhs: Option<Expression>,
    /// §6.21: persistent-store key when the target is a `static` subroutine
    /// local, resolved AT SCHEDULE TIME.
    ///
    /// `assign_value` resolves such a target through `static_local_key_for`,
    /// which reads the CURRENT call frame — correct while the statement is
    /// executing, wrong in the NBA region, where the declaring frame is no
    /// longer on top. With two instances of the same interface each running a
    /// task that does `count <= count + 1`, the two applies raced over whichever
    /// frame happened to be current: one instance's counter never advanced at
    /// all while the other advanced at double rate, so its `forever` divider
    /// never reached its threshold and the clock it drove never toggled.
    pub(super) static_key: Option<String>,
    /// §10.4.2: frozen destination/source bit offsets and length for a
    /// selected persistent local. Merge at commit to preserve source order.
    pub(super) static_slice: Option<(u32, u32, u32)>,
    /// §8.3 + §4.9.4: the `this` handle in scope when the NBA was SCHEDULED.
    ///
    /// The slow path commits through `assign_value` in the NBA region, AFTER
    /// the process context has been restored to the event-loop caller — so
    /// `this_stack` is empty there and a CLASS PROPERTY target resolved to
    /// nothing. Every `prop <= val` inside a class method was silently
    /// DROPPED: scalars, vectors, static arrays, queues and dynamic arrays
    /// alike, while a blocking write in the same method worked. Captured here
    /// and re-pushed for the apply, exactly as `static_key` pins the declaring
    /// frame.
    pub(super) this_handle: Option<usize>,
    /// §8.14 / §8.23 / §4.9.4: the lexical class scope (`class_context_stack`
    /// top) when the NBA was SCHEDULED. Re-pushed alongside `this_handle` in
    /// `apply_nba` so shadowed-property rewrites (`this.x <= v` in a base
    /// method) and class-property collection element lookups (`q[$].flags <= v`)
    /// resolve in the scheduling method's lexical class even after that process
    /// suspends and its context is taken (#944, #1719).
    pub(super) class_context: Option<String>,
    /// §10.4.2 / §4.9.4 (#569): the ROOT of a member or element target that
    /// is a subroutine formal or local holding an object handle (`tr.data[3]
    /// <= v` inside a task), captured when the NBA was SCHEDULED. Resolving
    /// the name in the NBA region would consult whichever frame the event
    /// loop still holds, which with two concurrent tasks is the wrong one.
    /// With the root's declared class, which selects a property a derived
    /// class redeclares (§8.14), when one is known.
    pub(super) root_frame: Option<(String, Value, Option<String>)>,
    /// §7.8.6 / §10.4: the storage name a COLLECTION local's bare name had in
    /// the frame that scheduled the NBA (`bagel` → `@bagel#7`).
    ///
    /// The commit runs `assign_value` after that frame's `local_dyn` entry is
    /// gone, so `bagel[32][15:8] <= 8'h11` inside a task resolved `bagel` to
    /// nothing (or to a same-named module variable) and the write was dropped,
    /// while the blocking form in the same task worked. Re-pushing the binding
    /// for the apply resolves the associative store, exactly as `root_frame`
    /// pins an object-handle root.
    pub(super) local_rename: Option<(String, String)>,
    /// §25.9: `lhs` is a virtual interface, bound at the commit to this
    /// interface instance, or to none.
    pub(super) virtual_iface: Option<Option<String>>,
}

/// A future-time (§4.9.4) delayed NBA stored in the single
/// `Simulator::delayed_nba_map`, keyed by `(due_time, nba_seq_counter)`.
/// Whole-signal writes (`v <= #d x` of a resolved signal) commit directly
/// through `signal_table`; partial / selected / collection / class-property
/// / unpacked writes carry a full slow `NbaEntry`. Unifying both streams into
/// ONE ordered map restores §4.6/§10.4.2 FIFO-of-scheduling order across them
/// (the key's `seq` is monotonic across every NBA, whole or partial) and
/// makes `next_delayed_time`/`delayed_nba_due` O(1) rather than linear scans
/// of two disjoint `Vec`s omitted for byte-for-byte equivalence (#1872 P2
/// item 2).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) enum DelayedNba {
    /// A whole-signal NBA (`v <= #d x`) of a resolved signal:
    /// `(signal_id, value)`.
    Whole { id: usize, val: Value },
    /// A partial / selected / collection / class-property / unpacked NBA
    /// whose commit needs its captured declaration context.
    Partial(NbaEntry),
}

/// The future-time NBAs (`Simulator::delayed_nba_map`), ordered by
/// `(due_time, seq)` as one `BTreeMap` would order them.
///
/// Most designs schedule them in key order (one delay, or delays that never
/// undercut a pending update), so an update whose key follows the last one
/// queued goes on the back of a FIFO; only one that would land before it
/// goes to the ordered map. Each part is sorted, and every read merges the
/// two by key, so the order seen is exactly the single map's.
#[derive(Debug, Clone, Default)]
pub(super) struct DelayedNbaQueue {
    fifo: std::collections::VecDeque<((u64, u64), DelayedNba)>,
    map: std::collections::BTreeMap<(u64, u64), DelayedNba>,
}

impl DelayedNbaQueue {
    /// Queue `nba` under `key` (`seq` is unique, so a key is never queued
    /// twice).
    #[inline]
    pub(super) fn insert(&mut self, key: (u64, u64), nba: DelayedNba) {
        if self.fifo.back().is_none_or(|(last, _)| *last < key) {
            self.fifo.push_back((key, nba));
        } else {
            self.map.insert(key, nba);
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.fifo.is_empty() && self.map.is_empty()
    }

    pub(super) fn len(&self) -> usize {
        self.fifo.len() + self.map.len()
    }

    /// The smallest key queued.
    #[inline]
    pub(super) fn first_key(&self) -> Option<(u64, u64)> {
        let f = self.fifo.front().map(|(k, _)| *k);
        let m = self.map.first_key_value().map(|(k, _)| *k);
        match (f, m) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Remove and return the update with the smallest key when it is due at
    /// or before `now`.
    #[inline]
    pub(super) fn pop_due(&mut self, now: u64) -> Option<DelayedNba> {
        let f = self.fifo.front().map(|(k, _)| *k);
        let m = self.map.first_key_value().map(|(k, _)| *k);
        let from_fifo = match (f, m) {
            (Some(a), Some(b)) => a < b,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return None,
        };
        if from_fifo {
            if f?.0 > now {
                return None;
            }
            self.fifo.pop_front().map(|(_, nba)| nba)
        } else {
            let entry = self.map.first_entry()?;
            (entry.key().0 <= now).then(|| entry.remove())
        }
    }

    pub(super) fn get(&self, key: &(u64, u64)) -> Option<&DelayedNba> {
        match self.fifo.binary_search_by_key(key, |(k, _)| *k) {
            Ok(i) => Some(&self.fifo[i].1),
            Err(_) => self.map.get(key),
        }
    }

    pub(super) fn get_mut(&mut self, key: &(u64, u64)) -> Option<&mut DelayedNba> {
        match self.fifo.binary_search_by_key(key, |(k, _)| *k) {
            Ok(i) => Some(&mut self.fifo[i].1),
            Err(_) => self.map.get_mut(key),
        }
    }

    /// Every update in key order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&(u64, u64), &DelayedNba)> {
        let mut fifo = self.fifo.iter().map(|(k, v)| (k, v)).peekable();
        let mut map = self.map.iter().peekable();
        std::iter::from_fn(move || match (fifo.peek(), map.peek()) {
            (Some((a, _)), Some((b, _))) if a < b => fifo.next(),
            (Some(_), Some(_)) | (None, Some(_)) => map.next(),
            (Some(_), None) => fifo.next(),
            (None, None) => None,
        })
    }
}

/// Encoded as the `BTreeMap` it stands for, so checkpoints and heap traces
/// see the same bytes.
impl serde::Serialize for DelayedNbaQueue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = serializer.serialize_map(Some(self.len()))?;
        for (k, v) in self.iter() {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

impl<'de> serde::Deserialize<'de> for DelayedNbaQueue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = std::collections::BTreeMap::deserialize(deserializer)?;
        Ok(Self {
            fifo: std::collections::VecDeque::new(),
            map,
        })
    }
}

#[cfg(test)]
mod delayed_nba_queue_tests {
    use super::*;

    fn whole(id: usize) -> DelayedNba {
        DelayedNba::Whole {
            id,
            val: Value::zero(1),
        }
    }

    fn id_of(nba: &DelayedNba) -> usize {
        match nba {
            DelayedNba::Whole { id, .. } => *id,
            DelayedNba::Partial(_) => usize::MAX,
        }
    }

    /// Any insertion order reads back, and pops, in the order one ordered
    /// map gives.
    #[test]
    fn matches_an_ordered_map() {
        let mut q = DelayedNbaQueue::default();
        let mut reference = std::collections::BTreeMap::new();
        let mut seq = 0u64;
        let mut now = 0u64;
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        for step in 0..4000 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            // Mostly one delay, sometimes a shorter or longer one.
            let delay = match rng % 8 {
                0 => 1,
                1 => 1 + (rng >> 8) % 50,
                _ => 10,
            };
            let key = (now + delay, seq);
            seq += 1;
            q.insert(key, whole(step));
            reference.insert(key, step);
            if rng % 3 == 0 {
                now += 1 + (rng >> 16) % 4;
                let mut got = Vec::new();
                while let Some(nba) = q.pop_due(now) {
                    got.push(id_of(&nba));
                }
                let mut want = Vec::new();
                while let Some(e) = reference.first_entry() {
                    if e.key().0 > now {
                        break;
                    }
                    want.push(e.remove());
                }
                assert_eq!(got, want);
            }
            assert_eq!(q.len(), reference.len());
            assert_eq!(q.first_key(), reference.keys().next().copied());
            let order: Vec<_> = q.iter().map(|(k, _)| *k).collect();
            let want: Vec<_> = reference.keys().copied().collect();
            assert_eq!(order, want);
        }
        for (k, &v) in &reference {
            assert_eq!(q.get(k).map(id_of), Some(v));
        }
    }

    #[test]
    fn encodes_as_the_map() {
        let mut q = DelayedNbaQueue::default();
        let mut reference = std::collections::BTreeMap::new();
        for (i, key) in [(5, 0), (3, 1), (5, 2), (9, 3), (4, 4)].into_iter().enumerate() {
            q.insert(key, whole(i));
            reference.insert(key, whole(i));
        }
        let a = enc(&q);
        let b = enc(&reference);
        assert_eq!(a, b);
        let (back, _): (DelayedNbaQueue, _) =
            bincode::serde::decode_from_slice(&a, xezim_core::xez_bincode_decode_config())
                .unwrap();
        assert_eq!(enc(&back), b);
    }

    fn enc<T: serde::Serialize>(v: &T) -> Vec<u8> {
        bincode::serde::encode_to_vec(v, xezim_core::xez_bincode_config()).unwrap()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct JoinWaiter {
    pub(super) parent_pid: usize,
    pub(super) child_pids: HashSet<usize>,
    pub(super) join_type: JoinType,
    pub(super) continuation: ProcCont,
    pub(super) finished_children: HashSet<usize>,
    /// `true` for a `wait fork` waiter. Unlike a plain `join`, its wake
    /// condition is re-evaluated against the *live* descendant tree on every
    /// child completion (LRM §9.6.1): it wakes only when the parent has zero
    /// remaining descendants, so it also waits for grandchildren spawned
    /// *after* the `wait fork` executed.
    pub(super) wait_fork: bool,
}

/// Fast-path NBA entry: compact (signal_id, value) pair for pre-resolved targets.
/// 99%+ of NBA entries use this path. Smaller struct = better cache utilization.

/// IEEE 1800-2023 §9.7: info stored when a process is explicitly suspended
/// via `process::suspend()`. The process is removed from whatever queue it
/// was parked in; `resume()` uses this to re-schedule it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SuspendedProc {
    /// Continuation statements to run when the process resumes.
    pub(super) continuation: ProcCont,
    /// Original scheduled expiry time if suspended while blocked on a `#delay`.
    /// `None` if blocked on an event/condition/join/mailbox. On resume, if the
    /// original delay has transpired (original_time <= self.time), the process
    /// continues immediately (LRM §9.7).
    pub(super) original_delay_expiry: Option<u64>,
    /// §9.7: the event control the process was waiting on when suspended.
    /// `resume()` re-arms it (with baselines refreshed to the values at
    /// resume, so a trigger during suspension is lost) instead of running
    /// the continuation past the wait.
    pub(super) event_waiter: Option<Box<EventWaiter>>,
}

/// §9.7 `process::await()`: a process blocked waiting for another's termination.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct AwaitWaiter {
    pub(super) target_pid: usize,
    pub(super) waiter_pid: usize,
    pub(super) continuation: ProcCont,
}

/// Header of a two-state stream in `Simulator::ts_arena`.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct TsHdr {
    pub(super) off: u32,
    /// Stream length (12 bits) | executor kind (4 bits, `TS_HDR_KIND_SHIFT`);
    /// kind 0 = no arena stream. Eight bytes per entry keeps twice as many
    /// headers per cache line as the unpacked form did — the header load is
    /// the first touch of every settle evaluation.
    pub(super) len_kind: u16,
    pub(super) num_regs: u16,
}

pub(super) const TS_HDR_KIND_SHIFT: u32 = 12;

pub(super) const TS_HDR_LEN_MAX: usize = (1 << TS_HDR_KIND_SHIFT) - 1;

impl TsHdr {
    #[inline(always)]
    pub(super) fn kind(&self) -> u8 {
        (self.len_kind >> TS_HDR_KIND_SHIFT) as u8
    }
    #[inline(always)]
    pub(super) fn len(&self) -> usize {
        (self.len_kind & (TS_HDR_LEN_MAX as u16)) as usize
    }
}

/// `edge_block_armed` state bits. A gateable block skips its clock edge in
/// the scan prefilter iff its byte is ZERO: no input written since its last
/// execution (`EDGE_ARMED` clear) and nothing forcing a visit (`EDGE_HOLD`
/// clear — set while the block is not gateable, or has no valid value
/// snapshot and no wide read that lets it gate on arming alone). One byte
/// load per block visit instead of four flag arrays.
pub(super) const EDGE_ARMED: u8 = 1;

pub(super) const EDGE_HOLD: u8 = 2;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct NbaFast {
    pub(super) signal_id: usize,
    pub(super) value: Value,
    /// Bit mask of the affected bits, for a PARTIAL (bit/range select) NBA.
    /// `None` means the whole vector is written (§10.4.2: the value
    /// snapshot is authoritative). A partial NBA commits only the masked
    /// bits, merged against the LIVE vector in the NBA region, so a same-
    /// region blocking write to the vector's other bits survives (#1872 P1
    /// item 5): without a mask a partial write snapshotted the whole
    /// pre-edge vector and wiped unrelated bits on commit.
    pub(super) mask: Option<Value>,
    /// Source block index. Used by the parallel-dispatch merge to
    /// recover sequential block-evaluation order before applying NBAs;
    /// without it the partition path could re-order writes across
    /// blocks and pick the wrong "last writer" for shared signals
    /// (see c910 cmark hang). Sequential / non-partition pushes leave
    /// this 0 — those paths already preserve insertion order.
    pub(super) block_index: u32,
}

#[derive(Clone, Copy)]
pub(super) struct ParallelBlockSlice {
    pub(super) ptr: *const super::bytecode::Insn,
    pub(super) len: usize,
    pub(super) num_regs: usize,
    /// CompiledBlock::nba_dup_targets, carried across the thread boundary
    /// because the raw slice loses the owning block.
    pub(super) nba_dup: bool,
}

// SAFETY: edge dispatch makes these views only for compiled blocks it keeps
// alive and immutable until its scoped worker threads have joined. Workers
// read pure bytecode from the shared instruction stream and own their registers.
unsafe impl Send for ParallelBlockSlice {}

// SAFETY: sharing this descriptor grants only the same scoped read access.
unsafe impl Sync for ParallelBlockSlice {}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct EdgeSensitiveBlock {
    /// Pre-resolved signal IDs for O(1) edge checking. The unresolved
    /// `Vec<Sensitivity>` (with String name) used to live here too —
    /// dropped, since the only consumer (the init pass collecting
    /// edge_signal_ids/names) was rewritten to use this resolved
    /// list + id_to_name.
    pub(super) resolved_sensitivities: Vec<SensitivityId>,
    /// The block body. Between classification and `compile_edge_blocks` a
    /// block built from a lazy child always block holds an empty statement
    /// with the body's span here and its source in `lazy`; compilation
    /// rebuilds the body and keeps it only where a later reader needs it
    /// (see `drop_compiled_edge_block_asts`).
    pub(super) stmt: Statement,
    #[serde(skip)]
    pub(super) lazy: Option<Box<LazyAlways>>,
    pub(super) kind: AlwaysKind,
    /// Instance scope the block was inlined under, empty for top-level.
    /// Preferred over sensitivity-derived scopes (a port-connected clock's
    /// sensitivity collapses to the PARENT's signal and yields none).
    pub(super) scope: String,
    /// Unique §9.7 process id assigned to this `always` block.
    pub(super) pid: usize,
}

/// A child-module always block of the `@(...) body` shape, kept as its
/// un-rewritten source (shared by every instance) plus this instance's
/// rewrite context instead of a per-instance statement tree: on a 64k-cell
/// DRAM array the 65k materialized trees were a third of the peak memory.
/// `patches` replace header event-term expressions exactly as the passes in
/// `Simulator::new` (edge-select aliases, computed edge terms) rewrote them;
/// nothing else in such a block is rewritten after elaboration.
#[derive(Debug, Clone)]
pub(super) struct LazyAlways {
    pub(super) src: super::elaborate::PendingAlways,
    pub(super) patches: Vec<(usize, Expression)>,
}

impl LazyAlways {
    /// The always block exactly as the eager pipeline would have held it.
    pub(super) fn materialize(&self) -> AlwaysBlock {
        let mut ab = Simulator::materialize_pending_always(self.src.clone());
        if !self.patches.is_empty() {
            if let StatementKind::TimingControl {
                control: TimingControl::Event(EventControl::EventExpr(exprs)),
                ..
            } = &mut ab.stmt.kind
            {
                for (i, e) in &self.patches {
                    exprs[*i].expr = e.clone();
                }
            }
        }
        ab
    }

    /// The body `classify_one_always_block` keeps for an edge block (the
    /// statement under the `@(...)` header).
    pub(super) fn materialize_body(&self) -> Statement {
        match self.materialize().stmt.kind {
            StatementKind::TimingControl { stmt, .. } => *stmt,
            _ => unreachable!("lazy always blocks have an event-control header"),
        }
    }
}

/// An always block taken out of `module.pending_always` by
/// `rewrite_edge_select_sensitivities`, in its original order: eagerly
/// materialized, or lazy (see `LazyAlways`). While `Simulator::new` runs a
/// lazy one also carries its rewritten header, which the passes there edit;
/// `patched` lists the header terms they replaced.
#[derive(Debug)]
pub(super) enum DeferredAlways {
    Eager(AlwaysBlock),
    Lazy {
        lazy: LazyAlways,
        header: Option<Box<Statement>>,
        patched: Vec<usize>,
    },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SensitivityId {
    pub(super) signal_id: usize,
    pub(super) edge: EdgeKind,
    /// LRM §9.4.2.3 `iff` guard for this event term: the edge only counts
    /// when this expression is true at edge time. `None` for an unguarded
    /// term. Consulted by the procedural `@`-event wake path; the always-
    /// block edge paths carry it but do not yet evaluate it. Shared with
    /// the other operands of this event expression. An inline
    /// `Option<Expression>` made each term hundreds of bytes (68 MB of edge
    /// sensitivity lists on a 64k-cell DRAM).
    pub(super) iff: Option<Rc<Expression>>,
    /// §9.4.2: for a NON-TRIVIAL event expression (`@(a + b)`), the term's
    /// full expression. Operand-signal edges only COUNT when this
    /// expression's value differs from its value at arm time (stored in
    /// `EventWaiter::guard_prev`) — `a=2;b=1` leaving `a+b` at 3 must not
    /// fire. `None` for plain signal/edge terms.
    pub(super) value_of: Option<Rc<Expression>>,
    /// Scheduling depth of the NAME this term was written with (see
    /// `Simulator::sig_wake_rank`); orders same-pass waiter wakeups.
    pub(super) wake_rank: u8,
    /// §9.4.2: an unpacked-array CELL that `value_of` selects through a
    /// runtime index (`@(mem[i])`), found by evaluating the index when the
    /// waiter armed. Re-resolved whenever an operand moves without firing,
    /// so the wait follows the index to the element it selects now.
    pub(super) cell: bool,
    /// §23.3.3, §10.3.3: how the NAME this term was written with starts at
    /// time 0 when it is a port formal or an identity net (`assign y = x`)
    /// collapsed onto its source's id: 0 for a name that is no such alias,
    /// 1 for a 4-state alias (from x), 2 for a 2-state one (from 0). The
    /// alias takes the source's time-0 value as an update from that start,
    /// one the source's own readers never see (§6.8: an initializer is no
    /// event). See `Simulator::alias_t0_kind`.
    pub(super) alias_t0: u8,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Sensitivity {
    pub(super) signal_name: String,
    pub(super) edge: EdgeKind,
    /// See `SensitivityId::iff` — carried through name→id resolution.
    pub(super) iff: Option<Rc<Expression>>,
    /// See `SensitivityId::value_of` — carried through name→id resolution.
    pub(super) value_of: Option<Rc<Expression>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct EdgeFanout {
    pub(super) posedge: Box<[u32]>,
    pub(super) negedge: Box<[u32]>,
    #[serde(skip)]
    pub(super) posedge_batches: Box<[edges::EdgeBatch]>,
    #[serde(skip)]
    pub(super) negedge_batches: Box<[edges::EdgeBatch]>,
    pub(super) anyedge: Box<[u32]>,
    /// `@(edge x)` blocks — §9.4.2 LSB edge (posedge OR negedge of bit 0),
    /// NOT the whole-vector change that `anyedge` (`@(x)` level) fires on.
    pub(super) lsbedge: Box<[u32]>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum EdgeKind {
    Posedge,
    Negedge,
    /// `@(x)` / `always @(x)` — level sensitivity: fires on ANY change of the
    /// whole vector (§9.2 implicit event control).
    AnyEdge,
    /// `@(edge x)` — §9.4.2 explicit any-edge: a posedge OR negedge of the
    /// LSB only (like posedge/negedge, a multi-bit vector's edge is its bit 0),
    /// NOT a whole-vector change. Distinct from AnyEdge so `@(edge wide)`
    /// doesn't fire on a change that leaves bit 0 unchanged.
    LsbEdge,
}

impl EdgeKind {
    /// Prefix used when printing a sensitivity in diagnostics
    /// (`posedge clk`, `edge bus`, …). Centralised so adding an `EdgeKind`
    /// variant touches one place, not the ~6 hang-report format sites.
    pub(super) const fn print_str(&self) -> &'static str {
        match self {
            EdgeKind::Posedge => "posedge ",
            EdgeKind::Negedge => "negedge ",
            EdgeKind::AnyEdge => "",
            EdgeKind::LsbEdge => "edge ",
        }
    }
}

/// LRM §15.4.2: a process blocked inside `mailbox.get(var)` on an empty
/// mailbox. The next `put` drains this waiter, assigns its value into
/// `lvalue`, and reschedules `cont` under `pid` at the current time.
#[derive(Debug, Clone)]
/// A process blocked in `semaphore.get(n)` because the count was below `n`
/// (IEEE 1800-2017 §15.3.3). Woken by a `put` that raises the count enough.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct SemGetWaiter {
    pub(super) pid: usize,
    /// Keys still required.
    pub(super) n: i64,
    pub(super) cont: ProcCont,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct MailboxGetWaiter {
    pub(super) pid: usize,
    pub(super) lvalue: Expression,
    pub(super) cont: ProcCont,
    /// `peek` (not `get`): the waiter reads the front WITHOUT removing it, so
    /// a `put` that wakes it must also leave the item in the mailbox for the
    /// subsequent `get`/`try_get`.
    pub(super) is_peek: bool,
}

/// §15.4.1 — a process blocked on `mailbox.put(v)` because a BOUNDED mailbox is
/// full. The value is captured at the (blocking) call; when a `get`/`try_get`
/// frees a slot the value is stored and `cont` is rescheduled.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct MailboxPutWaiter {
    pub(super) pid: usize,
    pub(super) value: Value,
    pub(super) kind: mailbox_types::MbxMsgKind,
    pub(super) cont: ProcCont,
}

/// See `Simulator::event_list_shape`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EventListShape {
    /// `@*`, `always_comb`, a named event, or no leading event control.
    Implicit,
    /// An explicit list whose every term is a plain identifier.
    Plain,
    /// An explicit list with a select, concatenation or expression term.
    NonPlain,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct EventWaiter {
    pub(super) pid: usize,
    /// Simulation time when this waiter parked. Drives the hang report:
    /// waiters sorted oldest-first expose "who has been stuck longest",
    /// and `arm_bits` tells whether the awaited signals ever moved since.
    pub(super) parked_time: u64,
    /// Pre-resolved signal IDs for O(1) edge checking. The unresolved
    /// `Vec<Sensitivity>` mirror was set at construction but never
    /// consulted afterwards — dropped.
    pub(super) resolved_sensitivities: Vec<SensitivityId>,
    /// Value (raw v,x low-64) of each `resolved_sensitivities` signal at the
    /// moment this waiter armed. Parallel to `resolved_sensitivities`. Used to
    /// detect a change made AFTER arming within the same snapshot generation.
    pub(super) arm_bits: Vec<(u64, u64)>,
    pub(super) continuation: ProcCont,
    /// Each sensitivity signal's value captured AT registration time
    /// (`raw_bits()` for the ≤64-bit fast path). The waiter fires when the
    /// signal changes relative to this captured baseline — NOT the global
    /// per-tick `prev_val` snapshot. This ensures NBA updates that commit
    /// after registration in the same tick wake the waiter. It also
    /// subsumes the old `snap_gen` guard: a `forever @(posedge clk)`
    /// re-registered just after consuming a posedge captures clk's now-high value,
    /// so the consumed edge cannot re-fire (IEEE 1800-2023 §9.4.2.3).
    pub(super) captured_prev: Vec<(u64, u64)>,
    /// Full captured value for >64-bit sensitivity signals (parallel to
    /// `captured_prev`); `None` for ≤64-bit signals.
    pub(super) captured_prev_wide: Vec<Option<Value>>,
    /// §9.4.2 value guard for non-trivial event expressions — parallel to
    /// `resolved_sensitivities`. `Some(v)` holds the term expression's value
    /// at ARM time; an operand edge only counts when the expression now
    /// evaluates differently (see `SensitivityId::value_of`).
    pub(super) guard_prev: Vec<Option<Value>>,
    /// Number of qualifying events still required before the continuation
    /// resumes. This collapses action-free `repeat (N) @(event);` loops into
    /// one parked waiter instead of rebuilding their AST continuation after
    /// every edge.
    pub(super) remaining_events: u64,
    /// LRM §14.13: this waiter is parked on a CLOCKING event (`@(cb)` / `##N`),
    /// not a raw `@(posedge clk)`. Its continuation must resume in the Reactive
    /// region — AFTER the same-edge NBA updates commit and the clocking input
    /// snapshot refreshes — so it reads post-edge design state and this cycle's
    /// `cb.<in>` samples. Raw edge waiters resume in the active region right
    /// after the same edge's blocks (reference-verified default; see
    /// `waiters_first` in check_edges_inner); only clocking waiters are
    /// deferred past the NBA commit.
    pub(super) is_clocking: bool,
    /// Set only for a waiter with expression terms (`SensitivityId::value_of`).
    pub(super) value_ctx: Option<Box<WaiterValueCtx>>,
}

/// §9.4.2: how a waiter re-evaluates its expression terms after it armed.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct WaiterValueCtx {
    /// The name-resolution scope the waiting process armed in. The drain runs
    /// outside that process, and a bare `mem[i]` in a sub-module instance
    /// must still read that instance's `mem` and `i`.
    pub(super) scope: Option<String>,
    /// Some term selects an unpacked-array cell (`@(mem[i])`): the cells are
    /// looked up again whenever an operand moves (see `SensitivityId::cell`).
    pub(super) cells: bool,
}

/// The name-keyed metadata a frame-local's declaration registers: its
/// typedef, class, declared type, struct members, packed layout and widths,
/// under the bare name and its `name.member` keys. Two concurrent processes
/// whose same-named locals differ in type share these tables, so the one
/// that declared last displaced the other's; `capture_local_meta` keeps a
/// displaced declaration's entries in `local_meta_cache` and
/// `reapply_local_meta` installs them again when a process whose frames
/// claim that declaration runs.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::compiler) struct LocalMeta {
    /// A struct's: `name.member` entries belong to it.
    pub(super) members: bool,
    pub(super) typedef: Option<String>,
    pub(super) class: Option<String>,
    pub(super) container: Option<String>,
    pub(super) type_args: Option<Vec<Expression>>,
    pub(super) decl_types: Vec<(String, Rc<DataType>)>,
    pub(super) struct_members: Vec<(String, Vec<String>)>,
    pub(super) packed_fields: Vec<(String, Vec<(String, u32, u32)>)>,
    pub(super) elem_widths: Vec<(String, u32)>,
    pub(super) full_dims: Vec<(String, Vec<(i64, i64)>)>,
    pub(super) width: Option<u32>,
    pub(super) signed: bool,
    pub(super) real: bool,
    pub(super) string: bool,
}

/// Where a frame-local's declaration came from: its statement, and the class
/// and specialization it ran in. Frames running the same declaration register
/// the same metadata, so the cache of displaced metadata is keyed by it.
#[derive(Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::compiler) struct MetaOrigin {
    pub(super) span: (usize, usize),
    pub(super) class: Option<String>,
    pub(super) spec: Option<(String, String)>,
}

/// A frame-local declaration a process has executed: the frame it declared
/// into, the local's name and its declaration (an index into
/// `local_meta_origins`). The list rides the process context, not the frame
/// generation: a fork child shares its parent's frames (§9.3.2), and its
/// block's `T x;` hides the parent's `U x;` from the child only.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::compiler) struct MetaClaim {
    pub(super) frame: u64,
    pub(super) name: String,
    pub(super) origin: u32,
}

/// A process parked on a CLASS-FIELD named event (`event m_event` inside a
/// class, awaited/triggered as `@m_event` / `->m_event` from a method on
/// `this`). Unlike a module-scope named event, a class `event` field has no
/// backing signal in `signal_table`, so it cannot flow through the edge-
/// sensitive `event_waiters` path. Each (owning instance handle, field name)
/// pair is a distinct synchronization object (IEEE 1800-2023 §15.5). The key is the
/// raw `(this_handle, field_name)`; `->`/`@` inside a method both resolve to
/// the same `this`, so a trigger and a wait on the same object match.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) enum InstanceEventKeys {
    One((usize, String)),
    /// The class events of a list with several terms (§9.4.2). The process
    /// can also be parked for the list's other terms; whichever wakes first
    /// ends the others (`end_linked_wait`). Empty for a list whose events all
    /// have signals.
    Linked(Vec<(usize, String)>),
}

/// The terms of an event list, by what each is waited for with
/// (`Simulator::event_list_plan`).
#[derive(Default)]
pub(super) struct EventListPlan {
    /// Events without a signal.
    pub(super) keys: Vec<(usize, String)>,
    /// The same with an `iff` guard.
    pub(super) guarded: Vec<((usize, String), Expression)>,
    /// Signals, and events that have one.
    pub(super) sens: Vec<Sensitivity>,
    /// Changes of values that have no signal.
    pub(super) conds: Vec<Expression>,
    /// That the null handles whose events the list names refer to an object.
    pub(super) receivers: Vec<Expression>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct InstanceEventWaiter {
    pub(super) key: InstanceEventKeys,
    pub(super) pid: usize,
    pub(super) continuation: ProcCont,
    /// §9.4.2.3: the `iff` condition of the event control. A trigger while it
    /// is false leaves the process parked.
    pub(super) guard: Option<Expression>,
}

/// The parked `@ev` waiters on class-member events, indexed by event and by
/// pid. A process parked forever on a rarely-fired event (a reset watcher
/// left behind by `fork ... join_any`) costs nothing per trigger of another
/// event or per suspension query; entries keep their arrival order, so a
/// trigger still wakes its waiters in the order they parked.
#[derive(Default)]
pub(super) struct InstanceEventWaiters {
    pub(super) entries: BTreeMap<u64, InstanceEventWaiter>,
    by_key: HashMap<(usize, String), std::collections::BTreeSet<u64>>,
    by_pid: HashMap<usize, Vec<u64>>,
    /// The processes parked with `InstanceEventKeys::Linked`.
    linked: HashSet<usize>,
    next: u64,
}

impl InstanceEventWaiters {
    fn keys_of(w: &InstanceEventWaiter) -> &[(usize, String)] {
        match &w.key {
            InstanceEventKeys::One(k) => std::slice::from_ref(k),
            InstanceEventKeys::Linked(ks) => ks,
        }
    }

    pub(super) fn push(&mut self, w: InstanceEventWaiter) {
        let seq = self.next;
        self.next += 1;
        for k in Self::keys_of(&w) {
            self.by_key.entry(k.clone()).or_default().insert(seq);
        }
        let linked = matches!(w.key, InstanceEventKeys::Linked(_));
        if linked {
            self.linked.insert(w.pid);
        }
        if linked || !is_intra_nba_pid(w.pid) {
            self.by_pid.entry(w.pid).or_default().push(seq);
        }
        self.entries.insert(seq, w);
    }

    pub(super) fn contains_pid(&self, pid: usize) -> bool {
        self.by_pid.contains_key(&pid)
    }

    /// Is `pid` parked for a list of events with several terms?
    #[inline]
    pub(super) fn is_linked(&self, pid: usize) -> bool {
        !self.linked.is_empty() && self.linked.contains(&pid)
    }

    /// The continuation `pid` runs once its event list occurs, the one that
    /// `park_event_list` parks last.
    pub(super) fn linked_continuation(&self, pid: usize) -> Option<ProcCont> {
        if !self.is_linked(pid) {
            return None;
        }
        let seq = self.by_pid.get(&pid)?.last()?;
        self.entries.get(seq).map(|w| w.continuation.clone())
    }

    #[inline]
    pub(super) fn any_linked(&self) -> bool {
        !self.linked.is_empty()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    fn unlink(&mut self, seq: u64, w: &InstanceEventWaiter) {
        for k in Self::keys_of(w) {
            if let Some(set) = self.by_key.get_mut(k) {
                set.remove(&seq);
                if set.is_empty() {
                    self.by_key.remove(k);
                }
            }
        }
        if let Some(seqs) = self.by_pid.get_mut(&w.pid)
        {
            seqs.retain(|&s| s != seq);
            if seqs.is_empty() {
                self.by_pid.remove(&w.pid);
            }
        }
    }

    /// Drop every waiter of `pid` (the process was killed or disabled).
    pub(super) fn remove_pid(&mut self, pid: usize) {
        self.linked.remove(&pid);
        let Some(seqs) = self.by_pid.remove(&pid) else {
            return;
        };
        for seq in seqs {
            if let Some(w) = self.entries.remove(&seq) {
                for k in Self::keys_of(&w) {
                    if let Some(set) = self.by_key.get_mut(k) {
                        set.remove(&seq);
                        if set.is_empty() {
                            self.by_key.remove(k);
                        }
                    }
                }
            }
        }
    }

    pub(super) fn remove_pids<'a>(&mut self, pids: impl IntoIterator<Item = &'a usize>) {
        for &pid in pids {
            self.remove_pid(pid);
        }
    }

    /// Park every waiter on `from` on `to` instead.
    pub(super) fn rekey(&mut self, from: &(usize, String), to: &(usize, String)) {
        let Some(seqs) = self.by_key.remove(from) else {
            return;
        };
        for seq in &seqs {
            if let Some(w) = self.entries.get_mut(seq) {
                match &mut w.key {
                    InstanceEventKeys::One(k) => *k = to.clone(),
                    InstanceEventKeys::Linked(ks) => {
                        for k in ks.iter_mut().filter(|k| *k == from) {
                            *k = to.clone();
                        }
                    }
                }
            }
        }
        self.by_key.entry(to.clone()).or_default().extend(seqs);
    }

    /// The waiters on `key` that have an `iff` condition: their number, the
    /// process and the condition.
    pub(super) fn guards(&self, key: &(usize, String)) -> Vec<(u64, usize, Expression)> {
        let Some(seqs) = self.by_key.get(key) else {
            return Vec::new();
        };
        seqs.iter()
            .filter_map(|&seq| {
                let w = self.entries.get(&seq)?;
                Some((seq, w.pid, w.guard.clone()?))
            })
            .collect()
    }

    /// Remove and return, in parking order, every waiter on `key` whose
    /// number is not in `held`.
    pub(super) fn take_key(
        &mut self,
        key: &(usize, String),
        held: &[u64],
    ) -> Vec<(usize, ProcCont)> {
        let Some(mut seqs) = self.by_key.remove(key) else {
            return Vec::new();
        };
        if !held.is_empty() {
            let (kept, woken) = seqs.into_iter().partition(|seq| held.contains(seq));
            seqs = woken;
            self.by_key.insert(key.clone(), kept);
        }
        let mut woken = Vec::with_capacity(seqs.len());
        for seq in seqs {
            if let Some(w) = self.entries.remove(&seq) {
                self.unlink(seq, &w);
                woken.push((w.pid, w.continuation));
            }
        }
        woken
    }
}

impl serde::Serialize for InstanceEventWaiters {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.entries.values())
    }
}

impl<'de> serde::Deserialize<'de> for InstanceEventWaiters {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut waiters = Self::default();
        for w in Vec::<InstanceEventWaiter>::deserialize(d)? {
            waiters.push(w);
        }
        Ok(waiters)
    }
}

/// Timing wheel for O(1) near-future event scheduling.
/// Events within WHEEL_SIZE ticks of current time use a circular array.
/// Events further out fall back to a BTreeMap.
pub(super) const WHEEL_SIZE: usize = 4096;

/// Prefix of the hidden per-clocking-input sample mirror signals (§14.13).
/// Not expressible in SV source, so it can never collide with a user name.
pub(in crate::compiler) const CB_SAMPLE_PREFIX: &str = "__xz_cbsample.";

/// §14.5: the hidden clocking names of the operand samples of a clockvar
/// bound to an expression (`__xz_cbop.sum.0`), and the unresolvable net name
/// the clockvar itself is registered under. Unreachable from SV source.
pub(super) const CB_OPERAND_PREFIX: &str = "__xz_cbop.";

/// Hidden per-class-static proxy signals so combinational and event readers
/// of `Class::static_prop` (or static methods reading statics) re-trigger on
/// writes to that static cell.
pub(super) const STATIC_PROXY_PREFIX: &str = "__xz_static.";

/// IEEE 1800-2023 §14.4: `#1step` in the clocking skew maps. An input with no
/// declared skew samples with 1step too (§14.3 default), so the default-input
/// map holds only explicit non-1step skews.
pub(super) const CB_SKEW_1STEP: u64 = u64::MAX;

/// §14.4 explicit input skew `#N` (N > 0): a net's values over the last N
/// ticks. `changes` holds `(slot, value at the end of that slot)` in time
/// order, `init` the value before the first recorded slot.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ClockingHist {
    pub(super) init: Option<Value>,
    pub(super) changes: VecDeque<(u64, Value)>,
    pub(super) span: u64,
}

/// Number of u64 words needed for the occupancy bitmap (256 / 64 = 4).
pub(super) const BITMAP_WORDS: usize = WHEEL_SIZE / 64;

pub(super) type EventList = VecDeque<(usize, ProcCont)>;

/// One clock-tree group's edge answer for the current detect pass.
///
/// Members of a group are exact copies of one driver, so both the fire decision
/// AND the raw value pair are shared: `fired_snap` (which re-baselines `prev`)
/// and the §9.4.2 bit-select re-test both need the values, and taking them from
/// the leader is what removes the scattered reads. `XEZIM_CLKTREE_PROBE=1`
/// verifies that equality holds rather than assuming it.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct EdgeGroupMemo {
    pub(super) generation: u64,
    pub(super) fires_pos: bool,
    pub(super) fires_neg: bool,
    pub(super) fires_any: bool,
    pub(super) cur_v: u64,
    pub(super) cur_x: u64,
    pub(super) prev_v: u64,
    pub(super) prev_x: u64,
}

/// Built-in clock generator: replaces `always #N clk = ~clk` with O(1) toggle.
/// Eliminates AST cloning and traversal for the most common simulation pattern.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ClockGen {
    pub(super) signal_id: usize,
    pub(super) half_period: u64,
    pub(super) next_toggle_time: u64,
    /// Position of `signal_id` inside `Simulator::edge_signal_ids`, or
    /// `usize::MAX` if this clock isn't in any edge sensitivity list (e.g.
    /// a `forever` generator driving only level-sensitive logic). Populated
    /// once at the end of elaboration via `seal_edge_signal_ids`; lets
    /// `fire_clock_generators` fill `toggled_clock_positions` in O(1).
    pub(super) edge_signal_position: usize,
    /// §4.4.2 FIFO rank of the next toggle among the wheel events due at the
    /// same time: how many were already queued when the generator process
    /// would have scheduled it (at its previous toggle). Those resume before
    /// the toggle, later ones after it. `None` until the time-0 drain
    /// reaches the generator's source position (`t0_rank`).
    pub(super) ahead: Option<u32>,
    /// The generator's slot in the time-0 activation order: the number of
    /// time-0 processes that run before it (see `order_time0_processes`).
    /// `usize::MAX` until that order is known.
    pub(super) t0_rank: usize,
}

/// Reusable scheduler state for `always #(expr) lhs = rhs` when the delay is
/// dynamic. The generic Forever continuation rebuilds and clones its AST on
/// every wakeup; PLL models can execute that path millions of times. Keeping
/// one owned delay/body pair preserves per-iteration delay evaluation without
/// allocating a new continuation for every clock edge.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct FastDelayAlways {
    pub(super) delay: Expression,
    pub(super) body: Statement,
    /// Pre-resolved bytecode for the retained assignment body. Unsupported
    /// constructs keep using `body` through the AST interpreter.
    pub(super) compiled_body: Option<super::bytecode::CompiledBlock>,
    /// Pre-resolved delay expression and its result register.
    pub(super) compiled_delay: Option<(super::bytecode::CompiledBlock, u16)>,
    /// Module precision relative to the global tick, cached on first arm.
    pub(super) delay_precision_diff: Option<i32>,
    /// False for the initial activation, which only arms the first delay.
    /// True once a delayed activation should execute `body` before re-arming.
    pub(super) execute_body: bool,
}

/// JIT Stage 4 Tier C Path C1 (JIT-REDESIGN-NOTES.md): one entry of
/// the side queue that JIT-generated NBA writes go into.  Layout
/// must be stable — JIT codegen writes signal_id at offset 0 (u32)
/// and val_bits at offset 8 (u64), with 4 bytes of padding between
/// (the natural alignment for u64).
///
/// `#[repr(C)]` to lock down field order across builds.  Total
/// size: 16 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct JitNbaSideEntry {
    pub(crate) signal_id: u32,
    pub(crate) _pad: u32,
    pub(crate) val_bits: u64,
}

/// Maps a signal id to its in-flight NBA queue entry index.
///
/// Named signals occupy a dense `u32` prefix, preserving the O(1), cache-local
/// path that replaced the original per-NBA HashMap lookup. Unnamed high-ID
/// array elements use a sparse retained map: memory-heavy designs can contain
/// tens of millions of elements while scheduling only a few array NBAs in any
/// one delta cycle, so a full `4 * num_signals` index is mostly cold metadata.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct NbaFastIndex {
    /// `dense_entries[id]` holds the NBA queue index for a named signal, or
    /// `u32::MAX` if no in-flight entry exists this iter.
    dense_entries: Vec<u32>,
    /// High-ID unnamed array elements touched in the current NBA window.
    sparse_entries: HashMap<usize, u32>,
    /// Dense ids set this iter. Walked by `clear()` instead of clearing the
    /// whole prefix.
    dirty_dense: Vec<usize>,
    /// `get` hides the entries below this queue index (see `split_at`). A
    /// checkpoint is taken with nothing queued, where it is 0.
    #[serde(skip)]
    floor: u32,
}

impl NbaFastIndex {
    pub(super) fn with_dense_prefix(dense_len: usize) -> Self {
        Self {
            dense_entries: vec![u32::MAX; dense_len],
            sparse_entries: HashMap::default(),
            dirty_dense: Vec::new(),
            floor: 0,
        }
    }

    /// The entry a new update of signal `id` merges into.
    #[inline(always)]
    pub(super) fn get(&self, id: usize) -> Option<usize> {
        self.latest(id).filter(|&i| i >= self.floor as usize)
    }

    /// §10.4.2: later updates queue behind an update that is not in
    /// `nba_fast`, so they do not merge into its first `len` entries.
    pub(super) fn split_at(&mut self, len: usize) {
        self.floor = len as u32;
    }

    /// The last queued entry of signal `id`, whatever was queued since.
    #[inline(always)]
    pub(super) fn latest(&self, id: usize) -> Option<usize> {
        let e = if id < self.dense_entries.len() {
            self.dense_entries[id]
        } else if self.sparse_entries.is_empty() {
            return None;
        } else {
            *self.sparse_entries.get(&id)?
        };
        if e == u32::MAX {
            None
        } else {
            Some(e as usize)
        }
    }

    #[inline]
    pub(super) fn insert(&mut self, id: usize, idx: usize) {
        let idx = idx as u32;
        if id < self.dense_entries.len() {
            if self.dense_entries[id] == u32::MAX {
                self.dirty_dense.push(id);
            }
            self.dense_entries[id] = idx;
        } else {
            self.sparse_entries.insert(id, idx);
        }
    }

    pub(super) fn clear(&mut self) {
        for &id in &self.dirty_dense {
            self.dense_entries[id] = u32::MAX;
        }
        self.dirty_dense.clear();
        self.sparse_entries.clear();
        self.floor = 0;
    }

    /// Widen the dense prefix to cover `total` signal ids. Called once the
    /// final signal-table size is known so unnamed array elements (memories)
    /// hit the O(1) dense path instead of hashing into `sparse_entries` on
    /// every NBA — on c906 memcpy the sparse hash was a measurable slice of
    /// the sim loop. 4 B/signal; freed sparse map becomes vestigial.
    pub(super) fn extend_dense(&mut self, total: usize) {
        if total > self.dense_entries.len() {
            self.dense_entries.resize(total, u32::MAX);
        }
    }
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.dirty_dense.is_empty() && self.sparse_entries.is_empty()
    }
}

#[cfg(test)]
mod nba_fast_index_tests {
    use super::{CombEntry, CombItem, Expression, NbaFastIndex, ProcCont, Statement, TimingWheel};

    #[test]
    fn dense_prefix_and_sparse_tail_track_and_clear_entries() {
        let mut index = NbaFastIndex::with_dense_prefix(4);
        index.insert(2, 7);
        index.insert(1_000_000, 9);
        assert_eq!(index.get(2), Some(7));
        assert_eq!(index.get(1_000_000), Some(9));
        assert_eq!(index.dense_entries.len(), 4);
        assert_eq!(index.sparse_entries.len(), 1);

        index.insert(2, 11);
        index.insert(1_000_000, 13);
        assert_eq!(index.get(2), Some(11));
        assert_eq!(index.get(1_000_000), Some(13));

        // Entries queued before the split stay queued but take no merges.
        index.split_at(12);
        assert_eq!(index.get(2), None);
        assert_eq!(index.latest(2), Some(11));
        assert_eq!(index.get(1_000_000), Some(13));

        index.clear();
        assert!(index.is_empty());
        assert_eq!(index.get(2), None);
        assert_eq!(index.get(1_000_000), None);
    }

    #[test]
    fn comb_entry_layout_stays_cache_compact() {
        // The interpreted Statement payload used to inflate every entry to
        // 480 bytes. Keep cold AST payloads boxed so the random-access settle
        // worklist can fit several entries per cache line/page.
        assert!(std::mem::size_of::<CombItem>() <= 64);
        assert!(std::mem::size_of::<CombEntry>() <= 160);
        assert!(std::mem::size_of::<Expression>() > std::mem::size_of::<Box<Expression>>());
        assert!(std::mem::size_of::<Statement>() > std::mem::size_of::<Box<Statement>>());
    }

    #[test]
    fn timing_wheel_pop_front_preserves_fifo_and_pending_pids() {
        let mut wheel = TimingWheel::new();
        wheel.schedule(10, 1, ProcCont::empty());
        wheel.schedule(10, 2, ProcCont::empty());
        wheel.schedule(10, 1, ProcCont::empty());

        assert_eq!(wheel.pop_front(10).map(|event| event.0), Some(1));
        assert!(wheel.has_pid(1));
        wheel.schedule(10, 3, ProcCont::empty());

        assert_eq!(wheel.pop_front(10).map(|event| event.0), Some(2));
        assert_eq!(wheel.pop_front(10).map(|event| event.0), Some(1));
        assert!(!wheel.has_pid(1));
        assert_eq!(wheel.pop_front(10).map(|event| event.0), Some(3));
        assert_eq!(wheel.next_time(), None);
    }

    /// The per-pid index (event count and locations in one record): a pid
    /// that pops and re-queues itself, a pid queued twice, `remove_pid`
    /// (§9.7), an overflow-time event moving into the wheel, and the sweep
    /// of records whose pid has nothing queued.
    #[test]
    fn timing_wheel_pid_index_tracks_counts_locations_and_sweeps() {
        let mut wheel = TimingWheel::new();
        // A delay loop: pop, then re-queue at a later time.
        wheel.schedule(1, 7, ProcCont::empty());
        for t in 1..1000u64 {
            assert_eq!(wheel.pop_front(t).map(|e| e.0), Some(7));
            assert!(!wheel.has_pid(7));
            assert!(wheel.pending_stmts_for(7).is_none());
            assert!(wheel.remove_pid(7).is_none());
            wheel.schedule(t + 1, 7, ProcCont::empty());
            assert!(wheel.has_pid(7));
            assert!(wheel.pending_stmts_for(7).is_some());
        }
        // Two events for one pid, one far beyond the wheel (overflow).
        wheel.schedule(1_000_000, 7, ProcCont::empty());
        assert!(wheel.remove_pid(7).is_some());
        assert!(!wheel.has_pid(7));
        assert!(wheel.pending_stmts_for(7).is_none());
        assert_eq!(wheel.next_time(), None);
        // An overflow event migrates into the wheel and pops.
        wheel.schedule(1000 + 100_000, 8, ProcCont::empty());
        assert!(wheel.has_pid(8));
        assert_eq!(wheel.next_time(), Some(101_000));
        assert_eq!(wheel.pop_front(101_000).map(|e| e.0), Some(8));
        assert!(!wheel.has_pid(8));
        // Many pids that each run once: their idle records are swept.
        for pid in 100..1100usize {
            wheel.schedule(101_001, pid, ProcCont::empty());
        }
        for pid in 100..1100usize {
            assert_eq!(wheel.pop_front(101_001).map(|e| e.0), Some(pid));
        }
        assert!(wheel.pid_index_len() <= 2 * 64 + 2);
        for pid in 100..1100usize {
            assert!(!wheel.has_pid(pid));
        }
        // A swept pid is scheduled again from scratch.
        wheel.schedule(101_002, 100, ProcCont::empty());
        assert!(wheel.has_pid(100));
        assert_eq!(wheel.pop_front(101_002).map(|e| e.0), Some(100));
        assert!(!wheel.has_pid(100));
    }
}

/// §9.4.2 Table 9-2 edge test on the LSB of a raw (v, x) pair — the same
/// rule `Simulator::edge_fires_prev` applies to a signal; `AnyEdge` is any
/// change of the low 64 bits.
#[inline]
pub(super) fn lsb_edge_fires(edge: EdgeKind, pv: u64, px: u64, cv: u64, cx: u64) -> bool {
    let cb_one = (cv & 1) == 1 && (cx & 1) == 0;
    let cb_zero = (cv & 1) == 0 && (cx & 1) == 0;
    let pb_one = (pv & 1) == 1 && (px & 1) == 0;
    let pb_zero = (pv & 1) == 0 && (px & 1) == 0;
    match edge {
        EdgeKind::Posedge => (pb_zero && !cb_zero) || (!pb_one && cb_one),
        EdgeKind::Negedge => (pb_one && !cb_one) || (!pb_zero && cb_zero),
        EdgeKind::AnyEdge => cv != pv || cx != px,
        EdgeKind::LsbEdge => {
            (pb_zero && !cb_zero)
                || (!pb_one && cb_one)
                || (pb_one && !cb_one)
                || (!pb_zero && cb_zero)
        }
    }
}

/// §9.4.2: did an event expression's VALUE produce `edge` going from `prev`
/// to `cur`? A level event is any change; an edge is judged on the LSB.
pub(super) fn value_event_fires(edge: EdgeKind, prev: &Value, cur: &Value) -> bool {
    if edge == EdgeKind::AnyEdge {
        return cur != prev;
    }
    let (pv, px) = prev.raw_bits();
    let (cv, cx) = cur.raw_bits();
    lsb_edge_fires(edge, pv, px, cv, cx)
}
