//! Checkpoints: `$save`, `$incsave` and `$restart`, and `--save-at` and
//! `--restore` on the command line.
//!
//! A checkpoint holds the state a run changes after setup (the fields listed
//! in `checkpoint_state!` below). Restoring builds the simulator from the same
//! design as usual, which recreates everything derived from it (compiled code,
//! signal tables, loaded libraries), and then replaces that state with the
//! checkpoint's. A checkpoint is taken at the end of a time slot, when every
//! process is parked in the scheduler's queues, the same point at which class
//! objects are reclaimed.
//!
//! Statement lists are shared between continuations through `Arc`. Within one
//! save or restore a session numbers each list, so a list shared by many
//! suspended processes is written once and shared again after a restore. A
//! few tables are keyed by a statement's address; the session also records
//! the address of every statement in each list it writes, in the order the
//! list serializes, and walks the restored list the same way, so those keys
//! are carried over to the new addresses.
//!
//! Not part of a checkpoint: waveform dumps (they do not continue after a
//! restore), the memory of DPI and VPI libraries, and a DPI task suspended in
//! C (a save waits until none is).

use super::*;
use serde::de::{Deserialize, Deserializer};
use serde::ser::{SerializeSeq, Serializer};

/// File magic and format version; bump the last byte with any change to a
/// state field's type.
// §10.3.3 / §28.16: CombItem::ContAssign retains its original delay target.
// §10.3.3 / §28.16: and the fall and turn-off delays of a select target.
// Annex D.9 / §8.3: rebuild property-owner indexes from restored classes.
// §16.12.14: abort properties in SvaNode/SvaState, settled attempts per site.
// §16.12.8: SvaNode::Implies.
// §13.5.2: TaskCleanup::struct_formal_meta, Simulator::ref_park_flags.
// §10.3.3: delayed updates retain the mask of bits owned by their driver.
// Whole-array NBA entries carry captured element values.
// §7.10: SignalMap holds queue and dynamic-array elements in runs; two profile counters.
// §8.23 / §25.9: ClassMemberNames::vif_typedef_leaves.
// §13.5.1: MethodAdmission::coll_formal_positions.
// §14.16.2: Simulator::clocking_select_due, the pending clocking select drives.
// §9.4.2 / §9.3.2: Simulator::prev_wide holds a wide signal only once it is sampled; the
// frame cache of a synchronous fork child is rebuilt, not carried (#721).
// Preserve declaration-scope typedefs across procedural shadowing (§6.18).
// §10.9.1, §26.3 / §9.4.2: named assignment pattern keys carry a bound type name; the guard
// and value expressions of an event term are shared.
// §9.2.2.2: Simulator::comb_time0_held, CombEntryCold::time0_effects.
// §16.4.2: DeferredReport::stat_key, ::stat_kind and ::stat_loc, counted when the report matures.
// §19.5: covergroup instances retain the real-valued coverpoint set.
// Arm fanouts may retain the bit masks of their clocked readers.
// Wide partial NBA profiling retains separate quiet and cloned counts.
// §16.14.6: Simulator::delay_pids and ::delay_resumed, SvaClockedSite::tick_time.
// §6.21: BlockScopeSave::static_hidden keeps each hidden static's position.
// Per-frame VifAliasFrame, prop_vif_bindings, pending_vif_return, and LoopVarSnapshot replace flat vif keys.
// Dynamic dependency masks, their controller tables and wide case-selector offsets.
// §7.2-§7.10: Simulator::assoc_tables, ::queue_elem_ids, ::detached_qref_vals, ::next_qref_id,
// ::mixed_local_two_state, ::tagged_union_strings, ::packed_seg_deps / ::packed_seg_dirty /
// ::dirty_packed_segs and 2-D, N-D and wide packed-memory cells.
// §38.34: Simulator::vpi_puts and ::vpi_put_seq, the pending delayed VPI puts.
// §8.3–§8.12: ClassInstance serializes slotted fields and per-object collections directly.
// §23.6 (#1745): FormalMetaParts::struct_members saves a procedure's ordered struct-member names.
// §9.7 (#1718): Simulator::finished_process_children retains descendants of finished processes.
// §7.2, §12.7.3 (#1814, #1815, #1816): ClassMemberNames::struct_members.
// §8.30: Simulator::weak_references, ::weak_ref_by_referent, ::weak_ref_ids, ::next_weak_ref_id.
// §7.4, §7.8, §7.10, §8.29 (#1714): ClassInstance::collections is ClassCollections (per-object
// extra collections, ObjectCollection::SparseFixed); Simulator::has_extra_class_colls and
// ::has_extra_fixed_scalar.
// §16.9.3: SampledWatch retains the assertion that clocks nested samples.
// §32.4.4: SDF receiver-bit interconnect delays.
// §16.13: SvaClockedSite::sub_clocks, SvaNfa::clk and SvaEdge::Sync (multiclocked sequences).
// §16.13.6: SvaClockedSite::seq_endpoint (a sequence's end-point record) and ::seq_reads.
// §16.9.11 / §16.13.5: SeqEndpoint::ends and ::consumed windows; SvaEdge::Endpoint.
// §38.34: PendingPut::sticky and active sticky deposits.
// §6.21: block scopes retain reference-formal bindings hidden by local declarations.
// §15.4: Expanded type records for queued and parked mailbox messages.
// §38.34: PendingPut retains zero-delay inertial batch membership.
// §16.4: deferred reports retain their process and action scope.
// §9.6.2: task frames and adopted forks retain their fork origins.
// §29: UDP state retains folded input ranks and the cached event trit.
// §16.9.4: SvaClockedSite::future, the ticks waiting for a future global clock sample.
// §6.21, §13.3.1: Simulator::static_frame_copies.
// §12.7.1, §12.7.3: LoopVarSnapshot keeps the class type of the variable a loop's hides.
// §9.4.2.2: CombEntryCold::self_latch, Simulator::self_latch.
// §21.2.1.3: compiled `$sformatf` template segments carry a zero-pad flag.
// §6.21, §13.5: Simulator::formal_meta_keys.
// §9.4.3, §7.8: ClassLayout::coll_write_keys (saved with inst_templates).
// §12.7.3: a foreach whose body waits retains its struct-keyed loop variable.
// §8.9: Simulator::has_static_class_arrays.
// §9.4.3: ClassLayout::write_keys and ::coll_write_keys and Simulator::cond_waiter_gate hold
// name hashes, not filter bits.
// §4.9.4: Simulator::armed_output_*.
// §5.7.1: TsInsn::Abort in saved two-state streams; Simulator::ts_abort_hit.
// §10.6.2, §23.3.3: PartialForce::variable and ::stored. §10.6.1, §10.6.2:
// Simulator::untracked_override_write and the release_* counters.
// §30.7: PathRt::pulse_limits, PathRt::pulse_style and ModulePaths::pulsed.
// §8.14: ClassMemberNames::hidden_colls.
// §10.6.2: Simulator::pending_repin_ids.
// §32.4.1: ModulePaths::moved.
// §8.25: PreboundCompiledMethod::is_type_param_result and ::returns_type_param.
// §12.4–12.6: compiled case checks, delayed violations and pattern types.
// §40.3.2: per-instance coverage controls and assertion counts.
// §16.14.6.1: per-attempt automatic locals and timing metadata.
// §30.7.3: PathRt::pulse_percent.
// §4.9.1, §10.3.3: CombItem::ContAssign records whether the source gives a delay.
// §4.4.2.2: Simulator::late_dirty, the nets a zero-delay loop left stopped.
// §31.4.3: TcKind::FullSkew::remain_active. §31.9: TimingCheckRt::neg, TcCold::delayed and
// Simulator::neg_timing.
// §38.36.3: CheckpointFile::vpi.
// §20.16: Simulator::pla_calls.
// §40.5.3: per-directive assertion coverage controls.
// §40.5.3: assertion masks now override the enclosing scope in either direction.
// §23.8: process bytecode stores the scope of hierarchical function calls.
// 0x5d adds the sparse INTERCONNECT rise delays.
// §13.5.2: PreboundCompiledMethod::frame_formals and the call insns' frame_args.
// §31: TcCold::site, shared by the checks of an instance.
// §13.5.2: PreboundCompiledMethod::frame_leaves.
// Pending assertion scopes, delayed bit samples and sequence endpoint windows.
// §10.4.2: pending class writes carry their scheduling specialization.
// §7.8.4, §7.9.11: associative key state domains and compound defaults.
// §19.3/§19.4: Simulator::cg_member_waiters and ::cg_member_polling.
// §19.5.1.2: per-instance bin set values.
// Virtual interface declarations in the method admission table.
// Struct cells, formatted output operands and method admission layouts.
// Clock event lists, sampled sites and the original clock for output skew.
// §8.4, §13.5.2: PreboundCompiledMethod::frame_leaves may hold class-handle leaves.
// §10.4.2: NbaSlow::struct_pattern.
// §14.3, §4.4.2: clocking blocks tick again in the late passes of a slot.
// §6.21 (#3071): element IDs for transient arrays are no longer cached.
// §13.5: QueueLocalSave::cells.
// §6.21: parked_members.
// §6.21: the names of the static block variables.
// §21.3.2: fmonitors (the active $fmonitor tasks, §21.3.2).
// §19.9: saved coverage rows pending instance construction.
// §9.7: SuspendedProc carries the event waiter it re-arms on resume.
// §8.25: the widths of properties per specialization are no longer saved.
// §6.24.1, §11.8.1: saved code gives a cast to an integral type that type's sign.
// P1: ClassLayout::handle_slots and ::type_param_slots.
// M2.1: has_method_cache merged into class_has_method_memo.
// P3.3: ClassLayout::has_type_param_props.
// M2.4: ClassId / (ClassId, u16) keyed class-metadata memos are derived and skipped.
// §9.4.3, §14.13: Simulator::cond_waiter_polled and ::cond_waiter_checks.
// §8.25: event_type_names_cell.
// §9.4.2: InstanceEventKeys::Linked.
// §9.4.2.3: InstanceEventWaiter::guard.
// §16.14.6.1: sva_static_init_values.
const MAGIC: &[u8; 8] = b"XZCKPT\x00\xc6";

#[derive(Default)]
struct Session {
    /// Saving: the address of each list written so far, to its number.
    saved: HashMap<usize, u32>,
    /// Saving: each statement address of the lists written so far, to its
    /// list and position in that list's walk.
    saved_stmts: HashMap<usize, (u32, u32)>,
    /// Restoring: the lists read so far, by number, with the statement
    /// addresses of each.
    restored: Vec<(Arc<[Statement]>, Vec<usize>)>,
    /// Restoring: old statement address to new.
    remap: HashMap<usize, usize>,
    /// Restoring: `foreach` markers whose loop could not be found.
    unresolved: usize,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Whether a checkpoint is being written or read on this thread.
pub(super) fn active() -> bool {
    SESSION.with(|s| s.borrow().is_some())
}

/// Run `f` inside a fresh checkpoint session.
pub(super) fn with_session<R>(f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            SESSION.with(|s| *s.borrow_mut() = None);
        }
    }
    SESSION.with(|s| *s.borrow_mut() = Some(Session::default()));
    let _reset = Reset;
    f()
}

fn with<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    SESSION.with(|s| f(s.borrow_mut().as_mut().expect("checkpoint session")))
}

/// A statement list as a checkpoint holds it: the list itself the first time,
/// with the address of each statement in it, and its number after that.
#[derive(serde::Serialize, serde::Deserialize)]
enum StmtsRef {
    New(Arc<[Statement]>, Vec<usize>),
    Seen(u32),
}

/// One link of a continuation chain.
#[derive(serde::Serialize, serde::Deserialize)]
struct Frame {
    stmts: StmtsRef,
    start: usize,
    loop_tail_at: Option<usize>,
    repeat_remaining: Option<u64>,
    pending_intra: Option<Box<PendingIntraWrite>>,
    foreach_idx: Option<usize>,
}

/// Number `stmts` in the session: written in full the first time.
fn stmts_ref(stmts: &Arc<[Statement]>) -> StmtsRef {
    let addr = Arc::as_ptr(stmts) as *const Statement as usize;
    if let Some(&n) = with(|s| s.saved.get(&addr).copied()).as_ref() {
        return StmtsRef::Seen(n);
    }
    let addrs = stmt_addrs(stmts);
    with(|s| {
        let n = s.saved.len() as u32;
        s.saved.insert(addr, n);
        for (i, &a) in addrs.iter().enumerate() {
            s.saved_stmts.entry(a).or_insert((n, i as u32));
        }
    });
    StmtsRef::New(stmts.clone(), addrs)
}

/// Map the addresses `list` had in the saving run to the ones it has now.
fn map_addresses(list: &Arc<[Statement]>, old: &[usize]) -> Vec<usize> {
    let new = stmt_addrs(list);
    with(|s| {
        if old.len() == new.len() {
            s.remap.extend(old.iter().copied().zip(new.iter().copied()));
        }
    });
    new
}

/// Take in a list read from a checkpoint outside a continuation, its
/// addresses already mapped: rewrite its markers and number it.
fn admit(mut list: Arc<[Statement]>, old: Vec<usize>) -> u32 {
    let new = map_addresses(&list, &old);
    rewrite_markers(&mut list);
    with(|s| {
        s.restored.push((list, new));
        s.restored.len() as u32 - 1
    })
}

/// Resolve a list reference read outside a continuation to its number.
fn admit_ref(r: StmtsRef) -> Option<u32> {
    match r {
        StmtsRef::New(list, old) => Some(admit(list, old)),
        StmtsRef::Seen(n) => restored(n).map(|_| n),
    }
}

/// The list numbered `n` in this restore.
fn restored(n: u32) -> Option<Arc<[Statement]>> {
    with(|s| s.restored.get(n as usize).map(|(l, _)| l.clone()))
}

/// Pack a 64-bit runtime `ForeachTail` body pointer id into the two `u32`
/// halves of a synthetic `StatementKind::Null` marker's `Span` (#721).
pub(in crate::compiler::simulator) fn encode_foreach_body_id(id: usize) -> crate::ast::Span {
    let raw = id as u64;
    crate::ast::Span {
        start: raw as u32,
        end: (raw >> 32) as u32,
    }
}

/// Unpack a 64-bit runtime `ForeachTail` body pointer id from its synthetic
/// `StatementKind::Null` marker's `Span`.
pub(in crate::compiler::simulator) fn decode_foreach_body_id(span: crate::ast::Span) -> usize {
    (((span.end as u64) << 32) | (span.start as u64)) as usize
}

/// §12.7.3: a `foreach` loop suspended in its body resumes through a
/// `ForeachTail` whose body is a marker holding the address of the loop's
/// body statement (see `run_process_stmts`). Point the markers of a list read
/// from a checkpoint at the restored loop. `list` must not be shared yet.
fn rewrite_markers(list: &mut Arc<[Statement]>) {
    let Some(stmts) = Arc::get_mut(list) else {
        return;
    };
    for st in stmts.iter_mut() {
        if let StatementKind::ForeachTail(ft) = &mut st.kind
            && matches!(ft.body.kind, StatementKind::Null)
        {
            let old = decode_foreach_body_id(ft.body.span);
            match with(|s| s.remap.get(&old).copied()) {
                Some(new) => ft.body.span = encode_foreach_body_id(new),
                None => with(|s| s.unresolved += 1),
            }
        }
    }
}

/// The whole continuation chain, the current frame first.
pub(super) fn serialize_cont<S: Serializer>(
    cont: &ProcCont,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut frames = Vec::new();
    let mut frame = Some(cont);
    while let Some(c) = frame {
        frames.push(c);
        frame = c.next.as_deref();
    }
    // The format needs the length before the elements.
    let mut seq = serializer.serialize_seq(Some(frames.len()))?;
    for c in frames {
        seq.serialize_element(&Frame {
            stmts: stmts_ref(&c.stmts),
            start: c.start,
            loop_tail_at: c.loop_tail_at,
            repeat_remaining: c.repeat_remaining,
            pending_intra: c.pending_intra.clone(),
            foreach_idx: c.foreach_idx,
        })?;
    }
    seq.end()
}

impl<'de> Deserialize<'de> for ProcCont {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        if !active() {
            return Err(D::Error::custom("continuation outside a checkpoint"));
        }
        let frames = Vec::<Frame>::deserialize(deserializer)?;
        // A marker's loop is in an outer frame of the same chain or in a
        // list read before, so map every new list of the chain first.
        let mut lists: Vec<(Option<Arc<[Statement]>>, Option<u32>)> = Vec::new();
        let mut parts = Vec::with_capacity(frames.len());
        for f in frames {
            match f.stmts {
                StmtsRef::New(list, old) => {
                    let new = map_addresses(&list, &old);
                    lists.push((Some(list), None));
                    parts.push((
                        f.start,
                        f.loop_tail_at,
                        f.repeat_remaining,
                        f.pending_intra,
                        f.foreach_idx,
                        new,
                    ));
                }
                StmtsRef::Seen(n) => {
                    lists.push((None, Some(n)));
                    parts.push((
                        f.start,
                        f.loop_tail_at,
                        f.repeat_remaining,
                        f.pending_intra,
                        f.foreach_idx,
                        Vec::new(),
                    ));
                }
            }
        }
        let mut chain_lists = Vec::with_capacity(lists.len());
        for ((list, seen), part) in lists.into_iter().zip(parts.iter_mut()) {
            let list = match (list, seen) {
                (Some(mut list), _) => {
                    rewrite_markers(&mut list);
                    let addrs = std::mem::take(&mut part.5);
                    with(|s| s.restored.push((list.clone(), addrs)));
                    list
                }
                (None, Some(n)) => {
                    restored(n).ok_or_else(|| D::Error::custom("unknown statement list"))?
                }
                (None, None) => unreachable!(),
            };
            chain_lists.push(list);
        }
        // Rebuild innermost first so each frame owns its tail.
        let mut chain: Option<ProcCont> = None;
        for (part, list) in parts.into_iter().zip(chain_lists).rev() {
            chain = Some(ProcCont {
                stmts: list,
                start: part.0,
                next: chain.map(Arc::new),
                loop_tail_at: part.1,
                repeat_remaining: part.2,
                pending_intra: part.3,
                foreach_idx: part.4,
            });
        }
        chain.ok_or_else(|| D::Error::custom("empty continuation"))
    }
}

/// The address of every statement in `stmts`, in the order the list
/// serializes: each element, and inside it every nested statement, boxed or
/// not, depth first.
fn stmt_addrs(stmts: &[Statement]) -> Vec<usize> {
    let mut w = addr_walk::Walk {
        out: Vec::new(),
        stmt: std::any::type_name::<Statement>(),
        boxed: std::any::type_name::<Box<Statement>>(),
    };
    for st in stmts {
        w.visit(st);
    }
    w.out
}

/// A serializer that only walks: it records the address of each `Statement`
/// it passes and writes nothing.
mod addr_walk {
    use super::Statement;
    use serde::ser::{self, Serialize};

    pub struct Walk {
        pub out: Vec<usize>,
        pub stmt: &'static str,
        pub boxed: &'static str,
    }

    #[derive(Debug)]
    pub struct Never;
    impl std::fmt::Display for Never {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("walk")
        }
    }
    impl std::error::Error for Never {}
    impl ser::Error for Never {
        fn custom<T: std::fmt::Display>(_: T) -> Self {
            Never
        }
    }

    impl Walk {
        pub fn visit<T: Serialize + ?Sized>(&mut self, v: &T) {
            let name = std::any::type_name::<T>();
            if name == self.stmt {
                self.out.push(v as *const T as *const u8 as usize);
            } else if name == self.boxed {
                // SAFETY: `T` is `Box<Statement>`, by its name.
                let b = unsafe { &*(v as *const T as *const Box<Statement>) };
                self.out.push(&**b as *const Statement as usize);
            }
            let _ = v.serialize(&mut *self);
        }
    }

    macro_rules! leaf {
        ($($f:ident($t:ty)),*) => {$(
            fn $f(self, _: $t) -> Result<(), Never> { Ok(()) }
        )*};
    }
    macro_rules! compound {
        ($tr:ident, $f:ident) => {
            impl ser::$tr for &mut Walk {
                type Ok = ();
                type Error = Never;
                fn $f<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
                    self.visit(v);
                    Ok(())
                }
                fn end(self) -> Result<(), Never> {
                    Ok(())
                }
            }
        };
    }
    compound!(SerializeSeq, serialize_element);
    compound!(SerializeTuple, serialize_element);
    compound!(SerializeTupleStruct, serialize_field);
    compound!(SerializeTupleVariant, serialize_field);
    impl ser::SerializeMap for &mut Walk {
        type Ok = ();
        type Error = Never;
        fn serialize_key<T: Serialize + ?Sized>(&mut self, k: &T) -> Result<(), Never> {
            self.visit(k);
            Ok(())
        }
        fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
            self.visit(v);
            Ok(())
        }
        fn end(self) -> Result<(), Never> {
            Ok(())
        }
    }
    impl ser::SerializeStruct for &mut Walk {
        type Ok = ();
        type Error = Never;
        fn serialize_field<T: Serialize + ?Sized>(
            &mut self,
            _: &'static str,
            v: &T,
        ) -> Result<(), Never> {
            self.visit(v);
            Ok(())
        }
        fn end(self) -> Result<(), Never> {
            Ok(())
        }
    }
    impl ser::SerializeStructVariant for &mut Walk {
        type Ok = ();
        type Error = Never;
        fn serialize_field<T: Serialize + ?Sized>(
            &mut self,
            _: &'static str,
            v: &T,
        ) -> Result<(), Never> {
            self.visit(v);
            Ok(())
        }
        fn end(self) -> Result<(), Never> {
            Ok(())
        }
    }

    impl ser::Serializer for &mut Walk {
        type Ok = ();
        type Error = Never;
        type SerializeSeq = Self;
        type SerializeTuple = Self;
        type SerializeTupleStruct = Self;
        type SerializeTupleVariant = Self;
        type SerializeMap = Self;
        type SerializeStruct = Self;
        type SerializeStructVariant = Self;
        leaf!(
            serialize_bool(bool),
            serialize_i8(i8),
            serialize_i16(i16),
            serialize_i32(i32),
            serialize_i64(i64),
            serialize_i128(i128),
            serialize_u8(u8),
            serialize_u16(u16),
            serialize_u32(u32),
            serialize_u64(u64),
            serialize_u128(u128),
            serialize_f32(f32),
            serialize_f64(f64),
            serialize_char(char),
            serialize_str(&str),
            serialize_bytes(&[u8]),
            serialize_unit_struct(&'static str)
        );
        fn serialize_none(self) -> Result<(), Never> {
            Ok(())
        }
        fn serialize_unit(self) -> Result<(), Never> {
            Ok(())
        }
        fn serialize_unit_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
        ) -> Result<(), Never> {
            Ok(())
        }
        fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<(), Never> {
            self.visit(v);
            Ok(())
        }
        fn serialize_newtype_struct<T: Serialize + ?Sized>(
            self,
            _: &'static str,
            v: &T,
        ) -> Result<(), Never> {
            self.visit(v);
            Ok(())
        }
        fn serialize_newtype_variant<T: Serialize + ?Sized>(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            v: &T,
        ) -> Result<(), Never> {
            self.visit(v);
            Ok(())
        }
        fn serialize_seq(self, _: Option<usize>) -> Result<Self, Never> {
            Ok(self)
        }
        fn serialize_tuple(self, _: usize) -> Result<Self, Never> {
            Ok(self)
        }
        fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, Never> {
            Ok(self)
        }
        fn serialize_tuple_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self, Never> {
            Ok(self)
        }
        fn serialize_map(self, _: Option<usize>) -> Result<Self, Never> {
            Ok(self)
        }
        fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, Never> {
            Ok(self)
        }
        fn serialize_struct_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self, Never> {
            Ok(self)
        }
    }
}

/// A checkpoint file after its magic: zstd-compressed bincode of this.
#[derive(serde::Serialize, serde::Deserialize)]
struct CheckpointFile {
    /// The build that wrote it; another build may lay out a field differently.
    build: String,
    /// `design_digest` of the design it was taken from.
    design: u64,
    /// The time of the slot it ended, in ticks.
    time: u64,
    /// Each state field in `checkpoint_state!` order, then the special ones.
    fields: Vec<(String, Vec<u8>)>,
    files: Vec<OpenFile>,
    /// The data and restart callbacks of the VPI applications.
    vpi: super::vpi_save::SavedVpi,
}

/// A file the design had open, to open again at the same position.
#[derive(serde::Serialize, serde::Deserialize)]
struct OpenFile {
    key: i32,
    path: String,
    mode: String,
    pos: u64,
}

/// `ContCacheEntry::node` of an entry whose key statement is not in its
/// owner list: the entry is not restored.
const NO_NODE: u32 = u32::MAX;

/// One `blocking_cont_cache` entry: the statement its key names is found by
/// its position in the owner list's walk.
#[derive(serde::Serialize, serde::Deserialize)]
struct ContCacheEntry {
    owner: StmtsRef,
    node: u32,
    kind: u8,
    frame: StmtsRef,
}

/// `$save`, `$incsave` and `$restart` requests, served at the end of the slot.
pub(super) enum CheckpointOp {
    Save(String),
    Restart(String),
}

fn build_id() -> String {
    format!("{} {}", env!("CARGO_PKG_VERSION"), env!("XEZIM_GIT_HASH"))
}

/// Resolve existing paths (including links) before confining writable output
/// to the simulation directory. A missing leaf may be created there.
fn open_checkpoint_output(path: &std::path::Path, read: bool) -> std::io::Result<std::fs::File> {
    use std::io::{Error, ErrorKind};
    use std::path::Path;
    let root = std::env::current_dir()?.canonicalize()?;
    let target = match path.canonicalize() {
        Ok(target) => target,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let leaf = path.file_name().ok_or(err)?;
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent.canonicalize()?.join(leaf)
        }
        Err(err) => return Err(err),
    };
    let relative = target.strip_prefix(&root).map_err(|_| {
        Error::new(ErrorKind::PermissionDenied, "checkpoint output is outside the simulation directory (XEZIM_RESTORE_EXTERNAL_WRITES=1 opts in)")
    })?;
    let file = open_checkpoint_output_under(&root, relative, read)?;
    if !file.metadata()?.is_file() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "checkpoint output is not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(unix)]
fn open_checkpoint_output_under(
    root: &std::path::Path,
    relative: &std::path::Path,
    read: bool,
) -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
    use std::path::Component;

    // Follow the canonical components using directory descriptors. A link
    // exchanged after canonicalization must not redirect a writable open.
    let mut directory = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)?;
    let mut parts = relative.components().peekable();
    while let Some(Component::Normal(name)) = parts.next() {
        let name = std::ffi::CString::new(name.as_bytes())?;
        let leaf = parts.peek().is_none();
        let flags = if leaf {
            (if read { libc::O_RDWR } else { libc::O_WRONLY }) | libc::O_CREAT | libc::O_NONBLOCK
        } else {
            libc::O_RDONLY | libc::O_DIRECTORY
        };
        // SAFETY: `directory` owns the descriptor, and `name` is NUL-terminated.
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                // Variadic arguments use C promotions, including Darwin's u16 mode_t.
                0o666 as libc::c_int,
            )
        };
        if fd == -1 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `openat` returned a fresh owned descriptor.
        let opened = unsafe { std::fs::File::from_raw_fd(fd) };
        if leaf {
            return Ok(opened);
        }
        directory = opened;
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "invalid checkpoint output path",
    ))
}

#[cfg(not(unix))]
fn open_checkpoint_output_under(
    root: &std::path::Path,
    relative: &std::path::Path,
    read: bool,
) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(read)
        .write(true)
        .create(true)
        .open(root.join(relative))
}

fn enc<T: serde::Serialize + ?Sized>(v: &T) -> Result<Vec<u8>, String> {
    bincode::serde::encode_to_vec(v, xezim_core::xez_bincode_config()).map_err(|e| e.to_string())
}

fn dec<T: serde::de::DeserializeOwned>(b: &[u8]) -> Result<T, String> {
    bincode::serde::decode_from_slice(b, xezim_core::xez_bincode_decode_config())
        .map(|(v, _)| v)
        .map_err(|e| e.to_string())
}

/// Replace `fresh` with `saved`, keeping each of `fresh`'s `Arc`s whose value
/// the checkpoint did not change: other tables hold the same `Arc`s and
/// compare them by identity (a class and its pending initializers, §8.7).
fn keep_shared<V: serde::Serialize>(
    fresh: &mut HashMap<String, Arc<V>>,
    saved: HashMap<String, Arc<V>>,
) {
    let mut out = HashMap::default();
    for (k, v) in saved {
        let same = fresh
            .get(&k)
            .is_some_and(|f| Arc::ptr_eq(f, &v) || enc(&**f).ok() == enc(&*v).ok());
        let keep = if same { fresh.remove(&k).unwrap() } else { v };
        out.insert(k, keep);
    }
    *fresh = out;
}

/// `--save-at` (seconds, path) and `--restore`, set by the driver.
struct CommandLine {
    save_at: Vec<(f64, String)>,
    restore: Option<String>,
}

static COMMAND_LINE: std::sync::Mutex<CommandLine> = std::sync::Mutex::new(CommandLine {
    save_at: Vec::new(),
    restore: None,
});

/// `--save-at <time>[,<file>]`: checkpoints to take, as (seconds, path).
pub fn set_save_at(save_at: Vec<(f64, String)>) {
    COMMAND_LINE.lock().unwrap().save_at = save_at;
}

/// Whether the driver can write or read a checkpoint in this run.
pub(super) fn command_line_requested() -> bool {
    let cl = COMMAND_LINE.lock().unwrap();
    !cl.save_at.is_empty() || cl.restore.is_some()
}

/// Whether the run starts from a checkpoint.
pub(super) fn restore_pending() -> bool {
    COMMAND_LINE.lock().unwrap().restore.is_some()
}

/// `--restore <file>`: the checkpoint the run starts from.
pub fn set_restore(path: Option<String>) {
    COMMAND_LINE.lock().unwrap().restore = path;
}

/// Copy the restored `*restored` into `kept`, the allocation the run started
/// with, and put `kept` back, so a pointer into it stays valid.
fn refill_in_place<T: Copy>(
    restored: &mut Vec<T>,
    mut kept: Vec<T>,
    name: &str,
) -> Result<(), String> {
    if kept.len() != restored.len() {
        return Err(format!(
            "{name}: {} entries where {} were expected",
            restored.len(),
            kept.len()
        ));
    }
    kept.copy_from_slice(restored);
    *restored = kept;
    Ok(())
}

/// Declares the fields a checkpoint holds and generates their encoding.
/// Every field a run changes after setup is either here, in the special
/// fields encoded after them, or reset on restore (see `XEZIM_CKPT_AUDIT`).
macro_rules! checkpoint_state {
    ($($($f:ident).+),* $(,)?) => {
        impl Simulator {
            fn checkpoint_encode_state(&self, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
                $(
                    out.push((
                        stringify!($($f).+).to_string(),
                        enc(&self.$($f).+).map_err(|e| format!("{}: {e}", stringify!($($f).+)))?,
                    ));
                )*
                Ok(())
            }

            fn checkpoint_decode_state(
                &mut self,
                fields: &mut std::collections::VecDeque<(String, Vec<u8>)>,
            ) -> Result<(), String> {
                $(
                    let (name, bytes) = fields.pop_front().ok_or("the checkpoint ends early")?;
                    if name != stringify!($($f).+) {
                        return Err(format!(
                            "field '{name}' where '{}' was expected",
                            stringify!($($f).+)
                        ));
                    }
                    self.$($f).+ = dec(&bytes).map_err(|e| format!("{name}: {e}"))?;
                )*
                Ok(())
            }
        }
    };
}

/// The lazily built indexes (`OnceCell`s). A run builds one on first use and
/// keeps it, so one built early in a run can lack what the run added later;
/// a checkpoint holds whether each is built and what it holds, and a restored
/// run reads the same index the saving run would have.
macro_rules! checkpoint_once_cells {
    ($($f:ident),* $(,)?) => {
        impl Simulator {
            fn checkpoint_encode_cells(&self, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
                $(
                    out.push((stringify!($f).to_string(), enc(&self.$f.get())?));
                )*
                Ok(())
            }

            fn checkpoint_decode_cells(
                &mut self,
                fields: &mut std::collections::VecDeque<(String, Vec<u8>)>,
            ) -> Result<(), String> {
                $(
                    let (name, bytes) = fields.pop_front().ok_or("the checkpoint ends early")?;
                    if name != stringify!($f) {
                        return Err(format!("field '{name}' where '{}' was expected", stringify!($f)));
                    }
                    self.$f = std::cell::OnceCell::new();
                    if let Some(v) = dec(&bytes).map_err(|e| format!("{name}: {e}"))? {
                        let _ = self.$f.set(v);
                    }
                )*
                Ok(())
            }
        }
    };
}

checkpoint_once_cells!(
    param_leaf_index_cell,
    var_decl_leaf_index_cell,
    vif_capable_statics,
    scoped_unpacked_leaves,
    iface_instance_paths,
    iface_by_token,
    iface_path_parts,
    param_leaf_names,
    unpacked_typedef_reps,
    unpacked_typedef_names,
    unpacked_struct_prop_names,
    struct_capable_prop_names,
    struct_coll_member_prop_names,
    indexed_coll_roots,
    class_member_names_cell,
    event_type_names_cell,
    covergroup_leaf_names,
    chained_coll_member_names,
);

impl Simulator {
    /// The design a checkpoint belongs to: its signals' names and widths.
    fn design_digest(&self) -> u64 {
        use std::hash::Hasher as _;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write(&enc(&(&self.id_to_name, &self.signal_widths)).unwrap_or_default());
        h.finish()
    }

    /// Convert `--save-at` to ticks and take `--restore`, before the first
    /// slot runs. A checkpoint that cannot be restored ends the run.
    pub(super) fn checkpoint_start(&mut self) {
        let (save_at, restore) = {
            let cl = COMMAND_LINE.lock().unwrap();
            (cl.save_at.clone(), cl.restore.clone())
        };
        self.checkpoint_requested |= !save_at.is_empty();
        self.checkpoint_muted = false;
        if let Some(path) = restore {
            if let Err(e) = self.checkpoint_restore(&path) {
                eprintln!("Error: cannot restore '{}': {}", path, e);
                std::process::exit(1);
            }
            eprintln!("[xezim] restored '{}' at time {}", path, self.time);
        }
        // The last slot at or before the time: round down, past float noise.
        let mut ticks: Vec<(u64, String)> = save_at
            .into_iter()
            .map(|(secs, p)| ((secs / self.tick_s + 1e-6).floor() as u64, p))
            .filter(|(t, _)| *t >= self.time)
            .collect();
        ticks.sort_by_key(|(t, _)| *t);
        self.checkpoint_save_at = ticks;
    }

    /// Whether a checkpoint request is due before time moves to `next_time`.
    #[inline]
    pub(super) fn checkpoint_due(&self, next_time: u64) -> bool {
        !self.checkpoint_ops.is_empty()
            || self
                .checkpoint_save_at
                .first()
                .is_some_and(|(t, _)| next_time > *t)
    }

    /// Serve the requests due at the end of this slot. True when a
    /// `$restart` replaced the state, so the caller looks at the queues again.
    pub(super) fn serve_checkpoints(&mut self, next_time: u64) -> bool {
        // A DPI task suspended in C keeps state on a stack a checkpoint
        // cannot hold; wait for a slot where none is.
        if !self.dpi_tasks.is_empty() {
            return false;
        }
        let mut ops = std::mem::take(&mut self.checkpoint_ops);
        while self
            .checkpoint_save_at
            .first()
            .is_some_and(|(t, _)| next_time > *t)
        {
            let (_, path) = self.checkpoint_save_at.remove(0);
            ops.push(CheckpointOp::Save(path));
        }
        let mut replaced = false;
        for op in ops {
            match op {
                CheckpointOp::Save(path) => match self.checkpoint_save(&path) {
                    Ok(()) => eprintln!("[xezim] saved '{}' at time {}", path, self.time),
                    Err(e) => {
                        eprintln!("Error: cannot save '{}': {}", path, e);
                        self.error_count += 1;
                    }
                },
                CheckpointOp::Restart(path) => match self.checkpoint_restore(&path) {
                    Ok(()) => {
                        eprintln!("[xezim] restarted from '{}' at time {}", path, self.time);
                        replaced = true;
                    }
                    Err(e) => {
                        eprintln!("Error: cannot restart from '{}': {}", path, e);
                        self.error_count += 1;
                    }
                },
            }
        }
        replaced
    }

    /// Requests the run ended before serving.
    pub(super) fn checkpoint_unserved(&mut self) {
        for op in std::mem::take(&mut self.checkpoint_ops) {
            let path = match op {
                CheckpointOp::Save(p) | CheckpointOp::Restart(p) => p,
            };
            eprintln!(
                "Warning: '{}' was not saved or restored: the simulation ended in the same time slot",
                path
            );
        }
        for (_, path) in std::mem::take(&mut self.checkpoint_save_at) {
            eprintln!(
                "Warning: '{}' was not saved: the simulation ended before its --save-at time",
                path
            );
        }
    }

    /// Give each restored process FSM the native body this run's setup
    /// built. A body saved while running natively holds its registers in
    /// `native_frame` (non-empty), one saved in bytecode in `regs`, so each
    /// resumes in the form it was saved in.
    #[cfg(feature = "jit")]
    fn reattach_native_fsms(
        &mut self,
        natives: &HashMap<usize, super::aot::AotFsmFn>,
    ) -> Result<(), String> {
        for (pid, f) in self.proc_fsm.iter_mut() {
            if f.native_frame.is_empty() {
                continue;
            }
            f.native = Some(*natives.get(pid).ok_or_else(|| {
                format!("process {pid} was saved running natively; restore with XEZIM_AOT=1")
            })?);
        }
        Ok(())
    }

    /// Restore the `signal_inline_bits` mirror of `signal_table` into the
    /// planes this run allocated. A run without them (no `XEZIM_JIT`) drops
    /// the saved ones; a run with them restoring a checkpoint saved without
    /// rebuilds them from the restored signals, as setup does.
    fn refill_inline_bits(&mut self, kept: Vec<[u64; 2]>) -> Result<(), String> {
        if kept.is_empty() {
            self.signal_inline_bits = kept;
            return Ok(());
        }
        if self.signal_inline_bits.is_empty() {
            let mut kept = kept;
            if kept.len() != self.signal_table.len() {
                return Err("signal_inline_bits: wrong length".into());
            }
            for (plane, v) in kept.iter_mut().zip(&self.signal_table) {
                let (val_bits, xz_bits) = v.raw_bits();
                *plane = [val_bits, xz_bits];
            }
            self.signal_inline_bits = kept;
            return Ok(());
        }
        refill_in_place(&mut self.signal_inline_bits, kept, "signal_inline_bits")
    }

    /// Reattach `ClassLayout` to every restored live class instance that was
    /// built from an `InstTemplate`, restoring slot-indexed `fields` and
    /// `collections` access without touching `properties`.
    fn reattach_class_layouts(&mut self) {
        let len = self.heap.len();
        for handle in 0..len {
            let Some((cn, fields_len, colls_len)) =
                self.heap.get(handle).and_then(|o| o.as_deref()).map(|i| {
                    (
                        i.class_name.to_string(),
                        i.fields.len(),
                        i.collections.as_deref().map(|c| c.slots.len()),
                    )
                })
            else {
                continue;
            };
            let mut chain: Vec<Arc<crate::compiler::elaborate::ElaboratedClass>> = Vec::new();
            let mut cur: Option<&str> = Some(cn.as_str());
            while let Some(name) = cur {
                if chain.len() >= 64 {
                    break;
                }
                let Some(cd) = self.module.classes.get(name) else {
                    break;
                };
                chain.push(Arc::clone(cd));
                cur = cd.extends.as_deref();
            }
            if chain.is_empty() {
                continue;
            }
            let tpl = self.inst_template(&chain);
            if tpl.property_seed_keys.is_none()
                && fields_len == tpl.layout.keys.len()
                && colls_len.is_none_or(|n| n == 0 || n == tpl.layout.coll_slots.len())
                && let Some(Some(inst)) = self.heap.get_mut(handle)
            {
                inst.layout = Some(std::rc::Rc::clone(&tpl.layout));
            }
        }
    }

    /// Write a checkpoint of the state at the end of the current slot.
    pub(super) fn checkpoint_save(&mut self, path: &str) -> Result<(), String> {
        self.vpi_save_start(path);
        let saved = self.checkpoint_write(path);
        self.vpi_save_end();
        saved
    }

    fn checkpoint_write(&mut self, path: &str) -> Result<(), String> {
        use std::io::Write as _;
        self.checkpoint_requested = true;
        self.flush_file_writes();
        self.flush_stdout();
        let files = self.checkpoint_files()?;
        let fields = with_session(|| -> Result<Vec<(String, Vec<u8>)>, String> {
            // The continuation cache first: it holds every list a
            // `foreach` marker can name (see `rewrite_markers`).
            let mut out = vec![(
                "blocking_cont_cache".into(),
                enc(&self.checkpoint_cont_cache())?,
            )];
            self.checkpoint_encode_state(&mut out)?;
            self.checkpoint_encode_cells(&mut out)?;
            out.push((
                "named_block_frames".into(),
                enc(&self.checkpoint_named_frames())?,
            ));
            out.push((
                "static_local_first".into(),
                enc(self.static_local_first.as_slice())?,
            ));
            out.push(("module.classes".into(), enc(&self.module.classes)?));
            let toggle = self.code_cov.as_ref().and_then(|c| c.toggle.as_ref());
            out.push(("code_cov.toggle".into(), enc(&toggle)?));
            Ok(out)
        })?;
        let mut file = CheckpointFile {
            build: build_id(),
            design: self.design_digest(),
            time: self.time,
            fields,
            files,
            vpi: self.vpi_save_state(),
        };
        // Written beside the target and renamed over it, so a failed save
        // leaves an earlier checkpoint of the same name intact.
        let stage = crate::compiler::temp_build_dir::TempBuildDir::beside(
            std::path::Path::new(path),
            ".xezim-checkpoint",
        )
        .map_err(|e| e.to_string())?;
        let tmp = stage.path().join("checkpoint");
        let write = |file: &CheckpointFile| -> std::io::Result<()> {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            w.write_all(MAGIC)?;
            let mut z = zstd::stream::Encoder::new(w, 3)?;
            bincode::serde::encode_into_std_write(file, &mut z, xezim_core::xez_bincode_config())
                .map_err(std::io::Error::other)?;
            z.finish()?.flush()?;
            std::fs::rename(&tmp, path)
        };
        write(&file).map_err(|e| e.to_string())?;
        // cbEndOfSave runs once the file is there, and may add data to it.
        if let Some(vpi) = self.vpi_save_written(&file.vpi) {
            file.vpi = vpi;
            write(&file).map_err(|e| e.to_string())?;
        }
        audit::write_digests(self, &format!("{path}.save"));
        Ok(())
    }

    /// Replace the state with a checkpoint's. The design must be the one it
    /// was taken from.
    pub(super) fn checkpoint_restore(&mut self, path: &str) -> Result<(), String> {
        use std::io::Read as _;
        let mut f = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
        let mut magic = [0u8; 8];
        f.read_exact(&mut magic)
            .map_err(|_| "not a checkpoint".to_string())?;
        if &magic[..7] != &MAGIC[..7] {
            return Err("not a checkpoint".into());
        }
        if magic[7] != MAGIC[7] {
            return Err("written in another checkpoint format".into());
        }
        let mut z = zstd::stream::Decoder::new(f).map_err(|e| e.to_string())?;
        z.window_log_max(xezim_core::XEZIM_ZSTD_WINDOW_LOG_MAX)
            .map_err(|e| e.to_string())?;
        let file: CheckpointFile = bincode::serde::decode_from_std_read(
            &mut z.take(xezim_core::XEZIM_DECODE_LIMIT as u64),
            xezim_core::xez_bincode_decode_config(),
        )
                .map_err(|e| format!("unreadable: {e}"))?;
        if file.build != build_id() {
            return Err(format!(
                "written by xezim {}, this is {}",
                file.build,
                build_id()
            ));
        }
        if file.design != self.design_digest() {
            return Err("taken from a different design".into());
        }
        self.vpi_restart_start(path, file.vpi);
        // Open handles of a `$restart` close first.
        self.flush_file_writes();
        self.file_handles.clear();
        self.file_errors.clear();
        self.last_fopen_error = None;
        let mut fields: std::collections::VecDeque<_> = file.fields.into();
        with_session(|| -> Result<(), String> {
            let (_, b) = fields.pop_front().ok_or("the checkpoint ends early")?;
            self.restore_cont_cache(dec(&b)?);
            #[cfg(feature = "jit")]
            let natives: HashMap<usize, super::aot::AotFsmFn> = self
                .proc_fsm
                .iter()
                .filter_map(|(pid, f)| Some((*pid, f.native?)))
                .collect();
            // Compiled code holds the addresses of the signal planes, so
            // they are refilled in place rather than replaced.
            let inline_bits = std::mem::take(&mut self.signal_inline_bits);
            let has_xz = std::mem::take(&mut self.signal_has_xz);
            let vpi_put_seq = self.vpi_put_seq;
            let vpi_puts = self.vpi_puts.clone();
            let decoded = self.checkpoint_decode_state(&mut fields);
            self.restore_vpi_puts(vpi_put_seq, vpi_puts);
            decoded?;
            self.restore_class_width_ranges();
            // Resolve backend choices against this run's available native slots.
            // Keep two-state islands, which carry their portable instructions.
            for plan in &mut self.comb_plan {
                if matches!(plan, CombPlan::Jit | CombPlan::Tpl | CombPlan::Interp) {
                    *plan = CombPlan::Unresolved;
                }
            }
            // This run's native code has no annotated net delays (§32.9).
            self.drop_annotated_plans();
            self.refill_inline_bits(inline_bits)?;
            refill_in_place(&mut self.signal_has_xz, has_xz, "signal_has_xz")?;
            #[cfg(feature = "jit")]
            self.reattach_native_fsms(&natives)?;
            self.checkpoint_decode_cells(&mut fields)?;
            let (_, b) = fields.pop_front().ok_or("the checkpoint ends early")?;
            self.restore_named_frames(dec(&b)?);
            self.remap_block_scopes();
            let (_, b) = fields.pop_front().ok_or("the checkpoint ends early")?;
            let first: Vec<bool> = dec(&b)?;
            self.static_local_first = first
                .try_into()
                .map_err(|_| "static_local_first: wrong length".to_string())?;
            let (_, b) = fields.pop_front().ok_or("the checkpoint ends early")?;
            keep_shared(&mut self.module.classes, dec(&b)?);
            self.reattach_class_layouts();
            self.class_gc_coll_elems = 0;
            let (_, b) = fields.pop_front().ok_or("the checkpoint ends early")?;
            let toggle: Option<code_cov::Toggle> = dec(&b)?;
            if let Some(cov) = self.code_cov.as_mut() {
                cov.toggle = toggle;
            }
            let unresolved = with(|s| s.unresolved);
            if unresolved > 0 {
                return Err(format!(
                    "{unresolved} suspended foreach loops could not be resumed"
                ));
            }
            Ok(())
        })?;
        // The first settle would build both from the values it finds.
        let self_latch = std::mem::take(&mut self.self_latch);
        self.build_comb_self_exempt();
        self.self_latch = self_latch;
        self.signals.rebuild_owner_index();
        self.rebuild_class_metadata_keys();
        self.rebuild_mailbox_put_index();
        self.rebuild_parent_children();
        self.event_queue.rebuild_index();
        self.rebuild_fork_signal_capture_index();
        self.static_block_decl_names = self
            .static_block_decls
            .values()
            .flatten()
            .cloned()
            .collect();
        self.reopen_files(file.files)?;
        self.unresolved_force_count = self.active_force_exprs.iter()
            .filter(|entry| entry.has_unresolved_reads).count();
        if (!self.active_force_exprs.is_empty() || !self.proc_assign_exprs.is_empty())
            && self.active_force_signal_epochs.len() < self.signal_table.len()
        {
            self.active_force_signal_epochs
                .resize(self.signal_table.len(), 0);
        }
        self.unresolved_proc_assign_count = self.proc_assign_exprs.iter()
            .filter(|entry| entry.has_unresolved_reads).count();
        self.proc_assign_refresh_done_gen = self.force_epoch_gen;
        // §10.6.2: the writers index is built from the restored entry table.
        self.comb_writer_index = None;
        // §16.5: the clock cells of the restored sites are indexed again.
        self.sva_scan = SvaScan::default();
        // §16.5.1: the restored samples are compared with every cell at the
        // next slot (the watch flags are not saved).
        self.sva_preponed_watched = false;
        // §16.5.1: the saved slot has settled. Its pre-NBA edge baseline
        // must not become the first sample of the following slot.
        for i in 0..self.preponed_ids.len() {
            self.seed_prev_from_current(self.preponed_ids[i]);
        }
        // Caches keyed by an address in the run that wrote the checkpoint.
        self.recv_call_memo.clear();
        // §23.10: the scopes that have parameters come from the restored table.
        *self.decl_param_scope_cache.get_mut() = Default::default();
        // A checkpoint is taken at the end of a time slot, so every initial
        // block of the saving run had started; the bodies this build queued
        // for its own time 0 belong to no restored process.
        self.lazy_initial.clear();
        // #1149: the listed-once bits of the restored deferred reads.
        self.rebuild_deferred_proc_seen();
        // A run that disables dynamic masking must remove the saved masks
        // and restore the fused gate entries before rebuilding its routes.
        if !self.ctl_on {
            self.ctl_revert();
        }
        // Rebuild the derived edge routes and gate queues together after restore.
        self.gate_lane_valid = false;
        // §9.4.2: the clock-tree memo waits until the restored copies agree.
        self.edge_group_resync = true;
        // The saving run may have used another `XEZIM_COND_GATE`.
        if self.cond_gate_mode == 0 {
            self.ungate_polled_cond_waiters();
        }
        self.rehook_cond_waiter_signals();
        self.build_mux_guards();
        self.method_plans.borrow_mut().clear();
        self.two_state_name_memo.borrow_mut().clear();
        self.class_scope_memo.borrow_mut().clear();
        *self.type_name_index.borrow_mut() = None;
        self.fsm_clobber_cache.clear();
        // Annex D.9 / §8.3: this derived index borrows the class table.
        // Serializing its Arc values duplicates every declaring class for
        // every property. Rebuild it lazily from the restored shared table.
        self.prop_owner_index.borrow_mut().clear();
        self.class_meta.borrow_mut().exact_to_id.clear();
        self.prop_raw_ty_cache.borrow_mut().clear();
        self.class_coll_index.borrow_mut().clear();
        self.prop_width_memo.borrow_mut().clear();
        self.method_def_cache.borrow_mut().clear();
        self.nonvirtual_target_cache.borrow_mut().clear();
        self.is_static_method_memo.borrow_mut().clear();
        self.task_frame_eligibility.clear();
        self.task_frame_cache.clear();
        self.flat_task_frame_cache.clear();
        self.class_task_frame_cache.clear();
        // Serialized callable bodies restore with scope caches disabled.
        // Rebuild private runtime bodies on their next call (§13.3/§13.4);
        // static locals and suspended task state live in separate tables.
        self.fn_decl_cache.clear();
        self.task_decl_cache.clear();
        self.class_method_cache.borrow_mut().clear();
        self.class_prop_struct_cache.borrow_mut().clear();
        self.class_bits_plain = vec![(0, 0, 0); super::class_stream_bits::PLAIN_BITS_SLOTS];
        self.class_packed_layout_cache.borrow_mut().clear();
        self.class_value_param_names.borrow_mut().clear();
        self.decl_type_memo.clear();
        self.decl_type_memo_gen = self.type_tables_gen;
        *self.elem_struct_memo.borrow_mut() = (self.type_tables_gen, HashMap::default());
        self.type_clone_rows_count.set(0);
        self.param_table_rows_copied.set(0);
        self.class_table_scan_count.set(0);
        self.aggregate_type_generation.set(self.type_tables_gen);
        for count in &self.aggregate_type_work {
            count.set(0);
        }
        super::super::interrupt::publish_sim_time(self.time);
        // The restored processes are classified afresh by the lean resume.
        self.lean_ineligible = PidBitSet::default();
        self.lean_shape_ok = PidBitSet::default();
        self.quiet_miss = PidBitSet::default();
        self.quiet_miss_skips = 0;
        // §4.4.2.2: what the stopped loops keep beside `late_dirty`, from
        // the restored entry table and overrides.
        self.rebuild_late_records();
        self.checkpoint_restored = true;
        audit::write_digests(self, &format!("{path}.restore"));
        self.vpi_restart_done();
        Ok(())
    }

    /// The open files, flushed, with their positions.
    fn checkpoint_files(&mut self) -> Result<Vec<OpenFile>, String> {
        use std::io::Seek as _;
        let mut out = Vec::new();
        let mut keys: Vec<i32> = self.file_handles.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let f = self.file_handles.get_mut(&key).expect("open file");
            let pos = f.stream_position().map_err(|e| e.to_string())?;
            let (path, mode) = f.origin();
            out.push(OpenFile {
                key,
                path: path.to_string(),
                mode: mode.to_string(),
                pos,
            });
        }
        Ok(out)
    }

    /// Open the checkpoint's files again. A file written to is cut back to
    /// the length it had, so output written after the save is dropped, as a
    /// simulation that never ran past it would not have written it.
    fn reopen_files(&mut self, files: Vec<OpenFile>) -> Result<(), String> {
        use std::io::{Seek as _, SeekFrom};
        let allow_external = std::env::var("XEZIM_RESTORE_EXTERNAL_WRITES").as_deref() == Ok("1");
        for of in files {
            let mut opts = std::fs::OpenOptions::new();
            let writes = of.mode.contains('w') || of.mode.contains('a') || of.mode.contains('+');
            opts.read(of.mode.contains('r') || of.mode.contains('+') || !writes);
            if writes {
                opts.write(true).create(true);
            }
            let file = if writes && !allow_external {
                open_checkpoint_output(std::path::Path::new(&of.path), of.mode.contains('+'))
            } else {
                opts.open(&of.path)
            }
            .map_err(|e| format!("cannot open '{}' again: {}", of.path, e))?;
            if writes && !of.mode.contains('r') {
                file.set_len(of.pos)
                    .map_err(|e| format!("'{}': {}", of.path, e))?;
            }
            let mut sv = sv_file::SvFile::new(file, &of.path, &of.mode);
            sv.seek(SeekFrom::Start(of.pos))
                .map_err(|e| format!("'{}': {}", of.path, e))?;
            self.file_handles.insert(of.key, sv);
        }
        Ok(())
    }

    /// The continuation cache as entries. Every list `stmts_ref` numbers
    /// here is written in full the first time, and a restore numbers the
    /// lists in the order it reads them, so an entry is never left out of
    /// the stream once its owner is numbered: the lists after it would be
    /// numbered one too high on restore, and a `Seen` reference would name
    /// the wrong list or none. Fork entries retain the original child list,
    /// so their source nodes can be located too. Any entry whose key is
    /// absent from its owner gets `NO_NODE`, which a restore skips, and
    /// no frame; numbering still includes that owner.
    fn checkpoint_cont_cache(&self) -> Vec<ContCacheEntry> {
        let mut out = Vec::new();
        for (&(node, kind), (owner, frame)) in &self.blocking_cont_cache {
            // Callable syntax is rebuilt separately on restore. Rebuild
            // this derived cache too; live children own their continuations.
            // Skip before numbering lists, not after creating a New reference.
            if kind == super::process_scopes::SYNCHRONOUS_FORK_FRAME_KIND {
                continue;
            }
            let owner = stmts_ref(owner);
            let owner_n = match &owner {
                StmtsRef::New(..) => with(|s| s.saved.len() as u32 - 1),
                StmtsRef::Seen(n) => *n,
            };
            let pos = with(|s| {
                s.saved_stmts
                    .get(&node)
                    .filter(|(n, _)| *n == owner_n)
                    .map(|&(_, p)| p)
            });
            let (node, frame) = match pos {
                Some(p) => (p, stmts_ref(frame)),
                None => (NO_NODE, StmtsRef::Seen(owner_n)),
            };
            out.push(ContCacheEntry {
                owner,
                node,
                kind,
                frame,
            });
        }
        out
    }

    fn restore_cont_cache(&mut self, entries: Vec<ContCacheEntry>) {
        self.blocking_cont_cache.clear();
        // Map every list first: a marker in one can name a statement of a
        // list that comes later.
        for e in &entries {
            for r in [&e.owner, &e.frame] {
                if let StmtsRef::New(list, old) = r {
                    map_addresses(list, old);
                }
            }
        }
        for e in entries {
            // Both lists are admitted even for an entry that is then
            // skipped: the saving run numbered them.
            let (Some(owner), Some(frame)) = (admit_ref(e.owner), admit_ref(e.frame)) else {
                continue;
            };
            if e.node == NO_NODE || e.kind == super::process_scopes::SYNCHRONOUS_FORK_FRAME_KIND {
                continue;
            }
            let entry = with(|s| {
                let (o, addrs) = &s.restored[owner as usize];
                let node = *addrs.get(e.node as usize)?;
                Some((node, o.clone(), s.restored[frame as usize].0.clone()))
            });
            if let Some((node, o, f)) = entry {
                self.blocking_cont_cache.insert((node, e.kind), (o, f));
            }
        }
    }

    /// §6.21: an open block scope names its flattened frame by address
    /// (`BlockScopeSave::frame_key`, the address of the frame's first
    /// statement); point it at the restored frame.
    fn remap_block_scopes(&mut self) {
        let saves = self.block_scope_saves.iter_mut().chain(
            self.process_contexts
                .values_mut()
                .flat_map(|c| c.block_scope_saves.iter_mut()),
        );
        for sv in saves {
            if sv.frame_key != 0 {
                sv.frame_key = with(|s| s.remap.get(&sv.frame_key).copied()).unwrap_or(usize::MAX);
            }
        }
    }

    /// §9.6.2 named-block frames still on a continuation, by list number.
    fn checkpoint_named_frames(&self) -> Vec<(u32, String)> {
        self.named_block_frames
            .iter()
            .filter_map(|(addr, name)| with(|s| s.saved.get(addr).map(|&n| (n, name.clone()))))
            .collect()
    }

    fn restore_named_frames(&mut self, frames: Vec<(u32, String)>) {
        self.named_block_frames.clear();
        for (n, name) in frames {
            if let Some(list) = restored(n) {
                self.named_block_frames.insert(Self::frame_key(&list), name);
            }
        }
    }
}

// The state a run changes after setup, from `XEZIM_CKPT_AUDIT` over the
// test corpus and suites. A field added to `Simulator` that a run changes
// belongs here (or in the special fields, or in the restore resets).
checkpoint_state!(
    active_force_evals,
    active_force_exprs,
    active_force_signal_epochs,
    active_force_skips,
    active_task_pids,
    active_union_tag,
    tagged_union_strings,
    adopted_fork_origins,
    always_inactive_any,
    always_pid_bits,
    annex_n_seed,
    any_struct_formal_markers,
    armed_fast_skips,
    armed_input_bitmap,
    armed_input_blocks,
    armed_input_masks,
    armed_input_ranges,
    armed_output_bitmap,
    armed_output_blocks,
    armed_output_ranges,
    array_local_packed_dims,
    assert_ctl,
    assert_ctl_on,
    assertion_labels,
    assertion_stats,
    assoc_elem_colls,
    assoc_keys_cache,
    assoc_static_keys_cache,
    assoc_tables,
    detached_qref_vals,
    next_qref_id,
    queue_elem_ids,
    await_waiters,
    bit_sens_pending,
    delayed_bit_reads,
    block_scope_saves,
    case_ctl,
    case_ctl_by_entry,
    case_ctl_dsts,
    case_ctl_rearm_pending,
    cg_task_events,
    cg_event_waiters,
    cg_heap,
    cg_instance_event_waiters,
    cg_member_waiters,
    cg_member_polling,
    cg_named_event_waiters,
    cg_tree_roots_buf,
    cg_type_options,
    changed_edge_pos,
    class_assoc_defaults,
    class_context_stack,
    class_enclosing_cache,
    class_event_prop_names,
    class_gc_heap_len,
    class_gc_allocs,
    class_gc_live,
    class_gc_live_signals,
    class_gc_released,
    class_gc_runs,
    class_gc_scan_from,
    class_gc_survivors,
    class_handle_member_types_cache,
    class_has_method_memo,
    class_method_cache,
    class_param_arrays,
    class_prop_dim_cache,
    class_prop_struct_neg,
    class_scoped_enum_cache,
    class_statics,
    class_string_props,
    clock_generators,
    clocking_array_leaves,
    clocking_output_pending,
    clocking_cycle_pending,
    clocking_select_due,
    clocking_edge_out_pending,
    clocking_edge_drive_dirty,
    clocking_prev_clock,
    clocking_hist,
    clocking_hist_slot,
    clocking_last_edge,
    clocking_preponed,
    clocking_preponed_slot,
    clocking_snapshots,
    clocking_tick_cache,
    code_cov_hits,
    coverage_control,
    coll_member_names,
    collection_dim_cache,
    comb_dep_edges,
    comb_entries,
    comb_plan,
    comb_plan_abortn,
    comb_time0_deferred_done,
    comb_time0_fired,
    comb_time0_held,
    compiled_class_method_ids,
    compiled_fast_calls,
    compiled_fast_static_calls,
    compiled_method_admission,
    compiled_method_block_cache,
    compiled_method_boost_qual,
    compiled_method_call_counts,
    compiled_method_has_loop,
    compiled_method_loop_heat,
    compiled_method_plans,
    compiled_method_skip,
    compiled_spec_intern,
    cond_dirty_scratch,
    cond_progress,
    cond_read_union,
    cond_read_union_dirty,
    cond_repass_recheck,
    cond_waiter_conditions,
    cond_waiter_checks,
    cond_waiter_gate,
    cond_waiter_polled,
    cond_waiter_reads,
    cond_waiter_rechecks,
    cond_waiter_sig_gate,
    condition_waiters,
    constraint_mode_disabled,
    cross_block_wakeup_count,
    ctl_dsts,
    ctl_gates,
    ctl_rearm_pending,
    ctl_sig,
    current_auto_task,
    current_pid,
    current_scope,
    current_spec,
    deferred_asserts,
    pending_unique_violations,
    pattern_binding_types,
    deferred_comb_pool,
    deferred_proc_entries,
    delay_pids,
    delay_resumed,
    delayed_nba_map,
    delayed_slice_chains,
    delayed_updates,
    dirty_any,
    dirty_list,
    dirty_signals,
    disable_labels,
    dist_dealt,
    dist_decks,
    dist_picked_once,
    dpi_bind_tried,
    dpi_export_seq,
    dpi_import_fds,
    dpi_unresolved,
    dyn_key_scratch,
    dynamic_assoc_dims,
    edge_block_arm_only,
    edge_block_armed,
    edge_block_write_pairs,
    edge_block_change_streak,
    edge_block_epoch_probe_left,
    edge_block_exec_counts,
    edge_block_exec_ns,
    edge_block_gateable,
    edge_block_off,
    edge_block_reads_flat,
    edge_block_reads_meta,
    edge_block_skip_streak,
    edge_block_snap_flat,
    edge_block_snap_valid,
    edge_block_wide_read,
    edge_fired_snap,
    edge_group_generation,
    edge_group_memo,
    edge_iff_denied,
    edge_pos_seen,
    edge_prefilter_generation,
    edge_prefilter_seen,
    edge_rescan_block_hits,
    edge_signal_ids,
    edge_triggered_bitmap,
    elem_dotted_bases,
    ended_waiting_in_c,
    entry_evals,
    error_count,
    event_aliases,
    event_epoch_fast_exec,
    event_gateable_total,
    event_heal,
    event_healed,
    event_measure,
    event_obj_ids,
    event_param_classes,
    event_obj_slots,
    event_phase,
    event_queue,
    event_skip,
    event_snapshot_checks,
    event_triggered_time,
    event_waiters,
    event_would_skip,
    exec_cache_pids,
    fast_delay_always,
    fatal_finish_number,
    fb_unbound_refs,
    file_eof,
    file_writes_pending,
    finished,
    finished_pids,
    finished_process_children,
    flop_last_fire,
    fn_decl_cache,
    fn_pure_cache,
    fn_ret_ctx_stack,
    force_epoch_gen,
    force_refresh_done_gen,
    forced_names,
    forced_signals,
    proc_assign_exprs,
    proc_assign_names,
    proc_assign_refresh_done_gen,
    proc_assign_signals,
    unresolved_force_count,
    unresolved_proc_assign_count,
    forever_cont_cache,
    forever_sens_cache,
    fork_baselines,
    fork_block_children,
    fork_capture_refs,
    fork_collection_captures,
    fork_gen_pids,
    fork_local_scopes,
    fork_pid_gens,
    fork_signal_captures,
    fork_spawn_cont,
    formal_dyn,
    formal_meta_keys,
    formal_parts_pool,
    frame_gen,
    frame_pool,
    free_call_pkgs,
    free_fn_class_names,
    free_fn_table,
    fsm_precision_diff,
    gate_fall_delay_by_id,
    gate_lane,
    gate_lane_valid,
    gate_obs,
    gate_off_delay_by_id,
    growth_trace_next,
    has_member_owners,
    has_coll_rows,
    has_static_class_arrays,
    has_extra_class_colls,
    has_modclass,
    heap,
    hint_key_scratch,
    hint_string_pool,
    indexed_coll_mask,
    initialized_spec_statics,
    inst_key_scratch,
    inst_templates,
    instance_event_waiters,
    intra_cond_next,
    intra_saved,
    intra_saved_next,
    join_waiters,
    killed_pids,
    last_vif_return,
    late_dirty,
    late_resume_epoch,
    lhs_leaf_width_cache,
    local_coll_rows_live,
    local_coll_shapes,
    local_dyn,
    local_dyn_pool,
    local_elem_layout,
    local_gen_stack,
    local_iface_aliases,
    local_meta_cache,
    local_meta_claims,
    local_meta_origin_ids,
    local_meta_origins,
    local_meta_owner,
    local_meta_reapplies,
    local_meta_scans,
    local_meta_swaps,
    local_stack,
    local_type_pool,
    local_type_stack,
    loop_frame_gens,
    loop_iters,
    m_block_active,
    m_block_scope,
    m_block_scope_id,
    m_scope_stack,
    mailbox_bound,
    mailbox_get_waiters,
    mailbox_put_waiters,
    mailboxes,
    marker_key_scratch,
    max_settle_iters,
    mbx_free_ids,
    mbx_msg_seq,
    typed_mailboxes,
    mbx_msg_kinds,
    mbx_patterns,
    member_coll_cache,
    method_receiver_cache,
    method_receiver_hint_ids,
    modclass_colls,
    modclass_insts,
    module_paths,
    neg_timing,
    pla_calls,
    monitor,
    fmonitors,
    monitor_arg_prev,
    monitor_m_suffix,
    monitor_paused,
    monitor_scope,
    multi_dim_array_names,
    multidim_members,
    name_resolve_hint,
    nba_fast,
    nba_fast_index,
    nba_queue,
    nba_seq_counter,
    nba_touched_edge_non_clock,
    nested_run_epoch,
    next_dpi_task,
    next_dyn_id,
    next_event_obj_id,
    next_pid,
    next_sync_wake,
    next_weak_ref_id,
    nonstatic_scope_reported,
    null_call_reported,
    obj_rng,
    obj_default_rng,
    output,
    p_top_level,
    packed,
    packed_wide_nba,
    packed_wide_nba_index,
    packed_nba_index,
    packed_seg_deps,
    packed_seg_dirty,
    dirty_packed_segs,
    sig_range_deps,
    packed_array_copy_values,
    packed_blocking_fill_collapses,
    par_cal_seq_insns,
    par_cal_seq_ns,
    par_cal_ticks,
    partial_forces,
    force_active_ids,
    parked_members,
    pattern_scratch_free,
    pattern_scratch_seq,
    pending_local_shape,
    pending_observed,
    pending_reactive,
    pending_release_ids,
    pending_repin_ids,
    persisted_method_context_hash,
    pid_src_file,
    plain_class_types,
    port_shadow_none,
    preponed_ids,
    prev_val,
    prev_wide,
    prev_xz,
    proc_fsm,
    proc_rng,
    process_cond_bytecode,
    process_contexts,
    process_loop_bytecode,
    process_m_label,
    process_m_scope,
    process_parents,
    process_scope_hint,
    prof_clocks_only_detect,
    prof_edge_cg,
    prof_edge_detect,
    prof_edge_exec,
    prof_edge_waiters,
    prof_edges_fired,
    prof_entry_counts,
    prof_entry_hist,
    prof_fallback_by_reason,
    prof_fallback_insns,
    prof_insns_executed,
    prof_nba_elided,
    prof_wide_nba_quiet,
    prof_wide_nba_cloned,
    prof_observed_stores,
    prof_par_blocks,
    prof_par_dispatch_legacy,
    prof_par_ticks,
    prof_quiet_stores,
    prof_settle_ab_count,
    prof_settle_ca_count,
    prof_settle_ca_ns,
    prof_settle_dc_count,
    prof_settle_dep_edges,
    prof_settle_repass_evals,
    prof_settle_writes,
    prof_ts_bail_abort,
    prof_ts_bail_forced,
    prof_ts_bail_warnx,
    prof_ts_bail_xread,
    prof_ts_evals,
    prof_tsx_evals,
    prof_waiter_iters,
    program_initial_pids,
    program_initials_live,
    program_pid_scope,
    program_pids,
    prop_vif_bindings,
    queue_elem_moves,
    queue_frame_saves,
    queue_key_scratch,
    queue_name_pool,
    queue_save_pool,
    queues,
    quiet_bits,
    quiet_member_switch,
    quiet_valid,
    rand_elem_ranges,
    rand_fail_hinted,
    rand_fail_reports,
    rand_mode_disabled,
    rand_ranges,
    rand_scope_nd,
    rand_scope_nd_dyn,
    rand_scope_row_owners,
    rand_tight_mode,
    randc_pending,
    randc_used,
    randc_wide,
    randc_wide_pending,
    randomize_budget_exhausted,
    randomize_budget_remaining,
    real_signals,
    ref_alias_stack,
    ref_binding_stack,
    ref_identity_stack,
    ref_park_flags,
    ref_redirect_hot,
    release_index_evals,
    release_noop_skips,
    release_target_walks,
    return_flag,
    return_value,
    rng,
    sampled_defaults,
    sampled_site_clock,
    sampled_watch_site,
    sampled_watches,
    saw_fatal,
    saw_stop,
    scope_hint_ids,
    sdf_delays,
    sdf_interconnect_rise,
    sdf_interconnect_bits,
    select_store_copies,
    self_latch,
    semaphore_get_waiters,
    semaphores,
    sensitivity_trigger_count,
    settle_calls,
    settle_dirty_ids,
    settle_inject_bits,
    settle_inject_sum,
    settle_iters,
    settle_limit_hits,
    settle_triggered,
    settle_triggered_list,
    shadowed_prop_mask,
    shadowed_prop_names,
    sig_last_change,
    signal_has_xz,
    signal_inline_bits,
    signal_table,
    signal_default_values,
    signal_toggle_count,
    signals,
    signed_class_colls,
    signed_signals,
    snap_gen,
    spec_buf_pool,
    spec_clone_origin,
    spec_entry_cache,
    spec_frag_fold_cache,
    spec_prop_is_dyn,
    stall_edge_block_hits,
    stall_state0,
    stall_iters,
    stall_pid_state,
    stall_pid_hits,
    stall_time,
    static_block_decls,
    static_cell_width_cache,
    static_constraint_disabled,
    static_fn_ret,
    static_frame_copies,
    static_local_keys,
    static_local_names,
    static_local_syncs,
    static_local_vars,
    static_struct_holders,
    static_task_init,
    static_vif_bindings,
    static_vif_names,
    string_keyed_member_cache,
    string_signals,
    struct_coll_member_len_mask,
    struct_root_names,
    struct_root_names_built,
    stuck_clock_aborted,
    suspended_pids,
    suspended_proc_info,
    sva_preponed,
    sva_preponed_names,
    sva_static_init_values,
    sva_preponed_slot,
    has_guarded_assertion_clock,
    sva_sites,
    sync_name_pool,
    t0_delay_deferred,
    t0_pid_ord,
    t0_starts_remaining,
    table_modified,
    task_cleanup,
    task_decl_cache,
    task_string_formals,
    tb_cache,
    this_stack,
    time,
    time_format,
    timing_checks,
    timing_watches,
    toggled_clock_positions,
    ts,
    ts_arena,
    ts_asleep_edge,
    ts_comb,
    ts_comb_xb,
    ts_ctl,
    ts_ctl_by_entry,
    ts_ctl_dsts,
    ts_ctl_rearm_pending,
    ts_cur_eidx,
    ts_edge,
    ts_edge_abortn,
    ts_edge_arena,
    ts_edge_hdr,
    ts_edge_hdr_tsx,
    ts_edge_xb,
    ts_exec_aborted,
    ts_hdr,
    ts_hdr_tsx,
    ts_has_overflow,
    ts_last_xbail,
    ts_abort_hit,
    ts_rec0,
    ts_regs,
    ts_sleep,
    ts_sleep_recs,
    ts_wregs,
    ts_wregs8,
    ts_xregs,
    declaration_typedefs,
    type_tables_gen,
    typedef_layouts_by_width,
    typedef_target_cache,
    typeref_class_memo,
    udp_runtime,
    untracked_override_write,
    var_class_types,
    var_container_types,
    var_type_args,
    var_typedef_types,
    vc_saved,
    vc_saved_next,
    pending_vif_return,
    vif_tokens_stored,
    viface_var_aliases,
    virtual_iface_bindings,
    vm_direct_calls,
    vm_regs,
    vpi_slot_started,
    vpi_puts,
    sticky_net_deposits,
    vpi_put_seq,
    wake_rank_buf,
    warn_x_count,
    warn_x_drivers,
    warn_x_seen,
    warned_assoc_index,
    warned_delay_spikes,
    warned_system_tasks,
    weak_ref_by_referent,
    weak_ref_ids,
    weak_references,
    widths,
    module.array_elem_class,
    module.arrays,
    module.arrays_2d,
    module.arrays_nd,
    module.assoc_defaults,
    module.assoc_elem_widths,
    module.assoc_index_widths,
    module.assoc_key_struct_types,
    module.assoc_key_type_names,
    module.associative_arrays,
    module.coll_shapes,
    module.descending_arrays,
    module.dynamic_arrays,
    module.enum_members,
    module.events,
    module.packed_full_dims,
    module.packed_signal_elem_widths,
    module.packed_struct_fields,
    module.parameters,
    module.queue_vars,
    module.struct_members,
    module.typedef_types,
    module.typedef_unpacked_dims,
    module.typedefs,
    module.unpacked_decl_dims,
    module.var_decl_types,
    module.wildcard_assoc_arrays,
    module.assoc_two_state_keys,
);

/// `XEZIM_CKPT_AUDIT=<file>`: the digest of each field of the simulator,
/// taken after setup and again when the event loop ends, so a corpus run
/// lists the fields a run changes. The fields a checkpoint holds must cover
/// them; the names are appended to the file, one per line.
pub(super) mod audit {
    use super::*;
    use serde::ser::{Impossible, SerializeStruct};

    #[derive(Debug)]
    pub struct Stop;
    impl std::fmt::Display for Stop {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("not a struct")
        }
    }
    impl std::error::Error for Stop {}
    impl serde::ser::Error for Stop {
        fn custom<T: std::fmt::Display>(_: T) -> Self {
            Stop
        }
    }

    struct Hasher(std::collections::hash_map::DefaultHasher, usize);
    impl std::io::Write for Hasher {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            use std::hash::Hasher as _;
            self.0.write(b);
            self.1 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Field name to (digest, encoded length); a field that fails to encode
    /// is recorded with length `usize::MAX`.
    pub struct Digests(pub Vec<(String, u64, usize)>);

    /// The simulator's fields, then the elaborated design's as `module.<f>`.
    pub fn digests(sim: &Simulator) -> Digests {
        let mut out = Digests(Vec::new());
        let _ = serde::Serialize::serialize(sim, &mut out);
        let mut module = Digests(Vec::new());
        let _ = serde::Serialize::serialize(&sim.module, &mut module);
        for (k, d, l) in module.0 {
            out.0.push((format!("module.{k}"), d, l));
        }
        out
    }

    impl SerializeStruct for &mut Digests {
        type Ok = ();
        type Error = Stop;
        fn serialize_field<T: serde::Serialize + ?Sized>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), Stop> {
            use std::hash::Hasher as _;
            let mut h = Hasher(Default::default(), 0);
            let r = with_session(|| {
                bincode::serde::encode_into_std_write(
                    value,
                    &mut h,
                    xezim_core::xez_bincode_config(),
                )
            });
            let len = if r.is_ok() { h.1 } else { usize::MAX };
            self.0.push((key.to_string(), h.0.finish(), len));
            Ok(())
        }
        fn end(self) -> Result<(), Stop> {
            Ok(())
        }
    }

    macro_rules! refuse {
        ($($f:ident($($t:ty),*)),*) => {$(
            fn $f(self, $(_: $t),*) -> Result<(), Stop> { Err(Stop) }
        )*};
    }

    impl<'a> Serializer for &'a mut Digests {
        type Ok = ();
        type Error = Stop;
        type SerializeSeq = Impossible<(), Stop>;
        type SerializeTuple = Impossible<(), Stop>;
        type SerializeTupleStruct = Impossible<(), Stop>;
        type SerializeTupleVariant = Impossible<(), Stop>;
        type SerializeMap = Impossible<(), Stop>;
        type SerializeStruct = Self;
        type SerializeStructVariant = Impossible<(), Stop>;
        refuse!(
            serialize_bool(bool),
            serialize_i8(i8),
            serialize_i16(i16),
            serialize_i32(i32),
            serialize_i64(i64),
            serialize_u8(u8),
            serialize_u16(u16),
            serialize_u32(u32),
            serialize_u64(u64),
            serialize_f32(f32),
            serialize_f64(f64),
            serialize_char(char),
            serialize_str(&str),
            serialize_bytes(&[u8]),
            serialize_none(),
            serialize_unit(),
            serialize_unit_struct(&'static str),
            serialize_unit_variant(&'static str, u32, &'static str)
        );
        fn serialize_some<T: serde::Serialize + ?Sized>(self, _: &T) -> Result<(), Stop> {
            Err(Stop)
        }
        fn serialize_newtype_struct<T: serde::Serialize + ?Sized>(
            self,
            _: &'static str,
            _: &T,
        ) -> Result<(), Stop> {
            Err(Stop)
        }
        fn serialize_newtype_variant<T: serde::Serialize + ?Sized>(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: &T,
        ) -> Result<(), Stop> {
            Err(Stop)
        }
        fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Stop> {
            Err(Stop)
        }
        fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Stop> {
            Err(Stop)
        }
        fn serialize_tuple_struct(
            self,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleStruct, Stop> {
            Err(Stop)
        }
        fn serialize_tuple_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleVariant, Stop> {
            Err(Stop)
        }
        fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Stop> {
            Err(Stop)
        }
        fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, Stop> {
            Ok(self)
        }
        fn serialize_struct_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeStructVariant, Stop> {
            Err(Stop)
        }
    }

    /// `XEZIM_CKPT_DIGESTS=1`: every field's digest beside a checkpoint when
    /// it is saved (`<file>.save`) and right after it is restored
    /// (`<file>.restore`); the two lists differ in a field the checkpoint
    /// misses.
    pub fn write_digests(sim: &Simulator, path: &str) {
        if std::env::var_os("XEZIM_CKPT_DIGESTS").is_none() {
            return;
        }
        let mut lines = String::new();
        for (k, d, l) in digests(sim).0 {
            lines.push_str(&format!("{k} {d:016x} {l}\n"));
        }
        let _ = std::fs::write(path, lines);
    }

    /// The digests after setup and the fields seen changed since.
    pub struct Audit {
        before: Digests,
        changed: std::collections::BTreeSet<String>,
        slots: u64,
    }

    /// Start auditing, after setup.
    pub fn start(sim: &mut Simulator) {
        if std::env::var_os("XEZIM_CKPT_AUDIT").is_some() {
            sim.checkpoint_audit = Some(Box::new(Audit {
                before: digests(sim),
                changed: Default::default(),
                slots: 0,
            }));
        }
    }

    fn compare(audit: &mut Audit, now: &Digests) {
        for (b, a) in audit.before.0.iter().zip(&now.0) {
            if b.1 != a.1 || b.2 != a.2 || a.2 == usize::MAX {
                let fail = if a.2 == usize::MAX {
                    " unencodable"
                } else {
                    ""
                };
                audit.changed.insert(format!("{}{}", a.0, fail));
            }
        }
    }

    /// At the end of a slot: a field can change and change back before the
    /// run ends, so compare here too, at the first 64 slots and then at every
    /// power of two.
    pub fn slot(sim: &mut Simulator) {
        let Some(mut audit) = sim.checkpoint_audit.take() else {
            return;
        };
        audit.slots += 1;
        if audit.slots <= 64 || audit.slots.is_power_of_two() {
            let now = digests(sim);
            compare(&mut audit, &now);
        }
        sim.checkpoint_audit = Some(audit);
    }

    /// Append the fields seen changed to the `XEZIM_CKPT_AUDIT` file.
    pub fn finish(sim: &mut Simulator) {
        let Some(mut audit) = sim.checkpoint_audit.take() else {
            return;
        };
        let now = digests(sim);
        compare(&mut audit, &now);
        let Some(path) = std::env::var_os("XEZIM_CKPT_AUDIT") else {
            return;
        };
        let mut lines = String::new();
        for f in &audit.changed {
            lines.push_str(f);
            lines.push('\n');
        }
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = f.write_all(lines.as_bytes());
        }
    }
}

#[cfg(test)]
#[path = "checkpoint_property_cache_tests.rs"]
mod property_cache_tests;
