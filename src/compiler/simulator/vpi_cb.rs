//! IEEE 1800-2017 §38.36 VPI callbacks (`vpi_register_cb`, `vpi_get_cb_info`,
//! `vpi_remove_cb`) and §38.14 `vpi_control`.
//!
//! Every registration becomes one [`VpiCbEntry`] in [`VpiCbState`], keyed by a
//! never-reused id. The handle `vpi_register_cb` returns is an ordinary
//! `VpiHandle` of kind `Callback` that carries that id, so `vpi_get(vpiType)`,
//! `vpi_free_object` and `vpi_compare_objects` treat it like any other object.
//! Freeing the handle does not remove the callback; `vpi_remove_cb` does both.
//! The handle of a one-shot is released once its routine has returned, as a
//! client such as cocotb registers millions and never frees them.
//!
//! Hooks in the scheduler and the interpreter are gated on `vpi_cb_mask`, which
//! has bit `r` set while a callback of reason `r` is registered, so a run with
//! no VPI client pays one load and branch per hook site and nothing else.
//!
//! Where each simulation-time reason fires within a time slot (§4.4, §38.36.2):
//!
//! | reason               | region        | xezim                                   |
//! |----------------------|---------------|-----------------------------------------|
//! | cbNextSimTime        | Pre-Active    | first delta of the next time, first     |
//! | cbAtStartOfSimTime   | Pre-Active    | first delta of the given time, second   |
//! | cbAfterDelay         | Active        | first delta of now + delay              |
//! | cbNBASynch           | Pre-NBA       | before the first NBA region of the time |
//! | cbReadWriteSynch     | Post-NBA      | after the NBA region and edge cascade   |
//! | cbAtEndOfSimTime     | Pre-Postponed | once every other region is empty        |
//! | cbReadOnlySynch      | Postponed     | last; writes are refused                |
//!
//! Callbacks that may write (all but cbReadOnlySynch) open a fresh delta when
//! they fire late in a slot, so a value they deposit is seen by edge-sensitive
//! processes in the same time step.
use super::*;
use libc::c_int;
use std::collections::BTreeSet;

// Callback reasons (IEEE 1800-2017 Annex K, vpi_user.h).
pub(super) const CB_VALUE_CHANGE: c_int = 1;
pub(super) const CB_STMT: c_int = 2;
pub(super) const CB_FORCE: c_int = 3;
pub(super) const CB_RELEASE: c_int = 4;
pub(super) const CB_AT_START_OF_SIM_TIME: c_int = 5;
pub(super) const CB_READ_WRITE_SYNCH: c_int = 6;
pub(super) const CB_READ_ONLY_SYNCH: c_int = 7;
pub(super) const CB_NEXT_SIM_TIME: c_int = 8;
pub(super) const CB_AFTER_DELAY: c_int = 9;
pub(super) const CB_END_OF_COMPILE: c_int = 10;
pub(super) const CB_START_OF_SIMULATION: c_int = 11;
pub(super) const CB_END_OF_SIMULATION: c_int = 12;
pub(super) const CB_ERROR: c_int = 13;
pub(super) const CB_TCHK_VIOLATION: c_int = 14;
pub(super) const CB_START_OF_SAVE: c_int = 15;
pub(super) const CB_END_OF_SAVE: c_int = 16;
pub(super) const CB_START_OF_RESTART: c_int = 17;
pub(super) const CB_END_OF_RESTART: c_int = 18;
pub(super) const CB_START_OF_RESET: c_int = 19;
pub(super) const CB_END_OF_RESET: c_int = 20;
pub(super) const CB_ENTER_INTERACTIVE: c_int = 21;
pub(super) const CB_EXIT_INTERACTIVE: c_int = 22;
pub(super) const CB_INTERACTIVE_SCOPE_CHANGE: c_int = 23;
pub(super) const CB_UNRESOLVED_SYSTF: c_int = 24;
pub(super) const CB_ASSIGN: c_int = 25;
pub(super) const CB_DEASSIGN: c_int = 26;
pub(super) const CB_DISABLE: c_int = 27;
pub(super) const CB_PLI_ERROR: c_int = 28;
pub(super) const CB_SIGNAL: c_int = 29;
pub(super) const CB_NBA_SYNCH: c_int = 30;
pub(super) const CB_AT_END_OF_SIM_TIME: c_int = 31;
// Thread and assertion system reasons (Annex M, sv_vpi_user.h).
pub(super) const CB_START_OF_THREAD: c_int = 600;
pub(super) const CB_END_OF_THREAD: c_int = 601;
pub(super) const CB_ASSERT_SYS_INITIALIZED: c_int = 615;
pub(super) const CB_ASSERT_SYS_ON: c_int = 616;
pub(super) const CB_ASSERT_SYS_OFF: c_int = 617;
pub(super) const CB_ASSERT_SYS_END: c_int = 618;
pub(super) const CB_ASSERT_SYS_RESET: c_int = 619;
pub(super) const CB_ASSERT_SYS_KILL: c_int = 631;
pub(super) const CB_ASSERT_SYS_ENABLE_PASS: c_int = 651;
pub(super) const CB_ASSERT_SYS_ENABLE_FAIL: c_int = 652;
pub(super) const CB_ASSERT_SYS_DISABLE_PASS: c_int = 653;
pub(super) const CB_ASSERT_SYS_DISABLE_FAIL: c_int = 654;
pub(super) const CB_ASSERT_SYS_ENABLE_NONVACUOUS: c_int = 655;
pub(super) const CB_ASSERT_SYS_DISABLE_VACUOUS: c_int = 656;
pub(super) const CB_ASSERT_SYS_LOCK: c_int = 659;
pub(super) const CB_ASSERT_SYS_UNLOCK: c_int = 660;

/// `vpi_get(vpiType)` of a callback handle.
pub(super) const VPI_CALLBACK: c_int = 107;
/// `vpi_control` operation (§38.14) beyond the three in `vpi::`.
const SET_INTERACTIVE_SCOPE: c_int = 69;

/// Number of `VpiCbState::counts` slots.
const SLOTS: usize = 35;

/// Whether `r` is an assertion system callback (§39.4.1).
const fn is_assert_sys(r: c_int) -> bool {
    matches!(
        r,
        CB_ASSERT_SYS_INITIALIZED
            ..=CB_ASSERT_SYS_RESET
                | CB_ASSERT_SYS_KILL
                | CB_ASSERT_SYS_ENABLE_PASS
                ..=CB_ASSERT_SYS_DISABLE_VACUOUS
                | CB_ASSERT_SYS_LOCK
                | CB_ASSERT_SYS_UNLOCK
    )
}

/// The `counts` index and mask bit of reason `r`: the reasons of vpi_user.h
/// (1 to 31) have their own, the assertion system reasons share one.
const fn slot(r: c_int) -> usize {
    match r {
        CB_START_OF_THREAD => 33,
        CB_END_OF_THREAD => 34,
        r if is_assert_sys(r) => 32,
        r => r as usize,
    }
}

/// `vpi_cb_mask` bit for reason `r`.
pub(super) const fn m(r: c_int) -> u64 {
    1u64 << slot(r)
}
/// Release / deassign / disable notifications waiting for the next checkpoint.
pub(super) const MASK_PENDING: u64 = 1u64 << 63;
/// Reasons fired at the start of a time slot.
pub(super) const MASK_SLOT_START: u64 = m(CB_NEXT_SIM_TIME) | m(CB_AT_START_OF_SIM_TIME);
/// Reasons that hold the scheduler at a future time.
const MASK_TIMED: u64 = m(CB_AT_START_OF_SIM_TIME)
    | m(CB_AFTER_DELAY)
    | m(CB_NBA_SYNCH)
    | m(CB_READ_WRITE_SYNCH)
    | m(CB_AT_END_OF_SIM_TIME)
    | m(CB_READ_ONLY_SYNCH);
/// Work checked at the end of every delta and at the end of a time slot.
const MASK_TICK_END: u64 = MASK_PENDING | m(CB_VALUE_CHANGE) | m(CB_READ_WRITE_SYNCH);
const MASK_SLOT_END: u64 =
    MASK_TICK_END | m(CB_NBA_SYNCH) | m(CB_AT_END_OF_SIM_TIME) | m(CB_READ_ONLY_SYNCH);

/// Nesting limit for callbacks that trigger callbacks (a value-change routine
/// writing the object it watches recurses without bound otherwise).
const MAX_CB_DEPTH: u32 = 1000;

/// Deltas `sva_post_nba` runs before it evaluates a clock event anyway: a
/// slot that never settles is the event loop's livelock to report.
const SVA_POST_NBA_ROUNDS: u32 = 1 << 24;

/// The one-shot, time-ordered reasons, each kept as a `(due tick, id)` set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TimedSet {
    AtStart,
    AfterDelay,
    Nba,
    Rw,
    AtEnd,
    Ro,
}

/// What a callback is attached to.
#[derive(Clone)]
enum CbTarget {
    /// Action and time reasons.
    None,
    /// cbValueChange: the watched signal ids (one per memory word, with its
    /// index), the bit range for a part-select, and the last value reported
    /// for each id (so a change is reported once, whichever write path made
    /// it).
    Watch {
        sigs: Vec<(usize, c_int)>,
        slice: Option<(u32, u32)>,
        last: Vec<Value>,
        type_code: c_int,
    },
    /// cbForce / cbRelease / cbAssign / cbDeassign on one object, or on every
    /// object (`obj == NULL`).
    Override(Option<usize>),
    /// cbStmt: statements executed by processes of this instance
    /// (design-relative path, "" for the top).
    Scope(String),
    /// cbStmt: one statement of a procedure.
    Stmt(vpi_stmts::StmtTarget),
    /// cbStartOfThread / cbEndOfThread: one thread, or every thread.
    Thread(Option<usize>),
    /// cbDisable: fires when a `disable` names one of `names` (leaf names of
    /// the enclosing named blocks and subroutines) and, for a `$systf` call,
    /// affects the process `pid` that made the call.
    Disable {
        pid: Option<usize>,
        names: Vec<String>,
    },
}

/// One `vpi_register_cb` registration.
#[derive(Clone)]
pub(super) struct VpiCbEntry {
    reason: c_int,
    rtn: usize,
    user_data: usize,
    /// The `obj` handle as registered (client-owned), passed back unchanged.
    obj: usize,
    /// Registration `time` / `value->format` / `index`, for `vpi_get_cb_info`.
    reg_time: Option<s_vpi_time>,
    reg_value_format: Option<c_int>,
    reg_index: c_int,
    /// Format of `cb_data_p->time` / `->value` when the callback fires.
    time_type: c_int,
    value_format: c_int,
    /// Ticks per time unit of `obj`, for vpiScaledRealTime.
    ticks_per_unit: f64,
    /// Absolute due tick (timed reasons); registration tick (cbNextSimTime).
    due: u64,
    target: CbTarget,
    /// Cleared when the callback is removed, or when a one-shot fires.
    live: bool,
    one_shot: bool,
    /// Registered by xezim itself (the UVM HDL polling service).
    internal: bool,
    /// The handle ID `vpi_register_cb` returned for a one-shot, else 0.
    handle: usize,
    registration: Option<Arc<VpiCbRegistration>>,
}

/// C registration fields and a lifetime token shared with worker threads.
pub(super) struct VpiCbRegistration {
    owner: u64,
    active: AtomicBool,
    reason: c_int,
    rtn: usize,
    obj: usize,
    user_data: usize,
    time: Option<s_vpi_time>,
    value_format: Option<c_int>,
    index: c_int,
}

impl VpiCbRegistration {
    fn new(owner: u64, entry: &VpiCbEntry) -> Self {
        Self {
            owner,
            active: AtomicBool::new(true),
            reason: entry.reason,
            rtn: entry.rtn,
            obj: entry.obj,
            user_data: entry.user_data,
            time: entry.reg_time,
            value_format: entry.reg_value_format,
            index: entry.reg_index,
        }
    }

    fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    fn retire(&self) -> bool {
        self.active.swap(false, Ordering::AcqRel)
    }
}

enum VpiCbRequest {
    Register(u64, Box<VpiCbEntry>),
    Remove(u64),
}

/// Commands from workers are applied at the owner's callback and scheduler
/// boundaries. Inspection and revocation use the handle's registration.
#[derive(Default)]
pub(super) struct VpiCbRequests {
    next_id: std::sync::atomic::AtomicU64,
    pending: AtomicBool,
    pli_error_installed: AtomicBool,
    requests: Mutex<Vec<VpiCbRequest>>,
}

impl VpiCbRequests {
    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn push(&self, request: VpiCbRequest) {
        let mut requests = self.requests.lock().unwrap_or_else(|err| err.into_inner());
        requests.push(request);
        self.pending.store(true, Ordering::Release);
    }

    fn take(&self) -> Vec<VpiCbRequest> {
        if !self.pending.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut requests = self.requests.lock().unwrap_or_else(|err| err.into_inner());
        self.pending.store(false, Ordering::Release);
        std::mem::take(&mut *requests)
    }

    // Called while the scheduler is parked. It cannot be midway through
    // moving a registration from the request queue into the live table.
    fn may_deliver_pli_error(&self) -> bool {
        if self.pli_error_installed.load(Ordering::Relaxed) {
            return true;
        }
        if !self.pending.load(Ordering::Acquire) {
            return false;
        }
        let requests = self.requests.lock().unwrap_or_else(|err| err.into_inner());
        requests.iter().any(|request| {
            matches!(request, VpiCbRequest::Register(_, entry)
                if entry.reason == CB_PLI_ERROR
                    && entry.registration.as_ref().is_some_and(|reg| reg.active()))
        })
    }
}

/// Deferred notifications, fired at the next checkpoint so they see the state
/// after the operation completed (§38.36.1: "after a release", "after a named
/// block or task ... has been disabled").
#[derive(Clone)]
enum Pending {
    Release { reason: c_int, sig: Option<usize> },
    Disable { ids: Vec<u64> },
}

/// Live callbacks by `slot`.
struct ReasonCounts([u32; SLOTS]);

impl Default for ReasonCounts {
    fn default() -> Self {
        ReasonCounts([0; SLOTS])
    }
}

/// All VPI callback state. Boxed on the simulator: untouched unless a VPI
/// client registers callbacks.
#[derive(Default)]
pub(super) struct VpiCbState {
    entries: HashMap<u64, VpiCbEntry>,
    pub(super) worker_requests: Arc<VpiCbRequests>,
    /// Live callbacks per reason, which `vpi_cb_mask` mirrors.
    counts: ReasonCounts,
    /// The handle of each thread a callback was given, by process id.
    pub(super) thread_handles: HashMap<usize, usize>,
    /// The save or restart in progress (see `vpi_save.rs`).
    pub(super) save: Box<vpi_save::VpiSaveState>,
    at_start: BTreeSet<(u64, u64)>,
    after_delay: BTreeSet<(u64, u64)>,
    nba: BTreeSet<(u64, u64)>,
    rw: BTreeSet<(u64, u64)>,
    at_end: BTreeSet<(u64, u64)>,
    ro: BTreeSet<(u64, u64)>,
    /// The other reasons, in registration order.
    lists: HashMap<c_int, Vec<u64>>,
    pending: Vec<Pending>,
    /// Inside the cbReadOnlySynch phase: writes and same-time registrations
    /// are refused (§38.36.2).
    in_ro: bool,
    /// `$stop` / `vpi_control(vpiStop)` ran (cbEnterInteractive).
    stop_requested: bool,
    /// cbUnresolvedSystf fires once per unknown name.
    unresolved_seen: HashSet<String>,
    /// The statement the process loop just reported to cbStmt, so the
    /// `exec_statement` it falls through to does not report it again.
    stmt_reported: usize,
    /// Nesting depth of active VPI callbacks on this simulator. Stored on
    /// `Simulator` (not in thread-local storage) so a worker thread calling
    /// `vpi_put_value` while the simulator waits in a callback still sees
    /// `depth > 0` and defers `cbValueChange` instead of re-entering a
    /// routine on the worker thread.
    depth: u32,
}

impl Drop for VpiCbState {
    fn drop(&mut self) {
        for &raw in self.thread_handles.values() {
            VpiHandle::take_raw(std::ptr::with_exposed_provenance_mut(raw));
        }
        for entry in self.entries.values() {
            if let Some(registration) = &entry.registration {
                registration.retire();
            }
            if entry.handle != 0 {
                VpiHandle::take_raw(std::ptr::without_provenance_mut(entry.handle));
            }
        }
        for request in self.worker_requests.take() {
            if let VpiCbRequest::Register(_, entry) = request {
                if let Some(registration) = &entry.registration {
                    registration.retire();
                }
                if entry.handle != 0 {
                    VpiHandle::take_raw(std::ptr::without_provenance_mut(entry.handle));
                }
            }
        }
    }
}

impl VpiCbState {
    fn set(&mut self, s: TimedSet) -> &mut BTreeSet<(u64, u64)> {
        match s {
            TimedSet::AtStart => &mut self.at_start,
            TimedSet::AfterDelay => &mut self.after_delay,
            TimedSet::Nba => &mut self.nba,
            TimedSet::Rw => &mut self.rw,
            TimedSet::AtEnd => &mut self.at_end,
            TimedSet::Ro => &mut self.ro,
        }
    }

    fn set_ref(&self, s: TimedSet) -> &BTreeSet<(u64, u64)> {
        match s {
            TimedSet::AtStart => &self.at_start,
            TimedSet::AfterDelay => &self.after_delay,
            TimedSet::Nba => &self.nba,
            TimedSet::Rw => &self.rw,
            TimedSet::AtEnd => &self.at_end,
            TimedSet::Ro => &self.ro,
        }
    }

    fn mask(&self) -> u64 {
        let mut m = 0u64;
        for (r, &n) in self.counts.0.iter().enumerate() {
            if n > 0 {
                m |= 1u64 << r;
            }
        }
        if !self.pending.is_empty() {
            m |= MASK_PENDING;
        }
        // The end of a thread also frees its handle.
        if !self.thread_handles.is_empty() {
            m |= 1u64 << slot(CB_END_OF_THREAD);
        }
        m
    }

    /// Ids of the live list callbacks of `reason`, snapshotted so a routine may
    /// register or remove callbacks while the batch runs.
    fn list(&self, reason: c_int) -> Vec<u64> {
        self.lists.get(&reason).cloned().unwrap_or_default()
    }
}

fn timed_set_of(reason: c_int) -> Option<TimedSet> {
    Some(match reason {
        CB_AT_START_OF_SIM_TIME => TimedSet::AtStart,
        CB_AFTER_DELAY => TimedSet::AfterDelay,
        CB_NBA_SYNCH => TimedSet::Nba,
        CB_READ_WRITE_SYNCH => TimedSet::Rw,
        CB_AT_END_OF_SIM_TIME => TimedSet::AtEnd,
        CB_READ_ONLY_SYNCH => TimedSet::Ro,
        _ => return None,
    })
}

/// Reasons that fire at most once and are removed when they do.
fn is_one_shot(reason: c_int) -> bool {
    timed_set_of(reason).is_some()
        || matches!(
            reason,
            CB_NEXT_SIM_TIME | CB_END_OF_COMPILE | CB_START_OF_SIMULATION | CB_END_OF_SIMULATION
        )
}

/// Callback-specific data a firing supplies on top of the registration.
pub(super) struct Fire<'a> {
    /// `cb_data_p->obj`; NULL means "the registered obj".
    obj: *mut c_void,
    /// Value rendered in the registered format.
    value: Option<&'a Value>,
    type_code: Option<c_int>,
    /// A `vpiStringVal` payload (cbUnresolvedSystf, cbTchkViolation).
    text: Option<&'a str>,
    index: c_int,
}

impl Fire<'_> {
    const NONE: Fire<'static> = Fire {
        obj: std::ptr::null_mut(),
        value: None,
        type_code: None,
        text: None,
        index: 0,
    };
}

thread_local! {
    /// Inside a cbPLIError routine: its own VPI errors do not re-enter it.
    static IN_PLI_ERROR_CB: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PENDING_PLI_ERROR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Storage `vpi_get_cb_info` hands back for `time` and `value`.
    static CB_INFO_TIME: std::cell::RefCell<s_vpi_time> =
        const { std::cell::RefCell::new(s_vpi_time { type_: 2, high: 0, low: 0, real: 0.0 }) };
    static CB_INFO_VALUE: std::cell::RefCell<s_vpi_value> =
        const { std::cell::RefCell::new(s_vpi_value { format: 13, value: s_vpi_value_union { integer: 0 } }) };
}

struct CallbackContext {
    simulator: *mut Simulator,
    previous_simulator: *mut Simulator,
    previous_borrowed: bool,
    previous_depth: u32,
}

impl CallbackContext {
    fn enter(simulator: *mut Simulator, depth: u32) -> Self {
        let previous_simulator = ACTIVE_SIMULATOR.with(|cell| cell.replace(simulator));
        let previous_borrowed = ACTIVE_SIM_BORROWED.with(|cell| cell.replace(false));
        unsafe { (*simulator).vpi_cb.depth = depth + 1 };
        Self {
            simulator,
            previous_simulator,
            previous_borrowed,
            previous_depth: depth,
        }
    }
}

impl Drop for CallbackContext {
    fn drop(&mut self) {
        // SAFETY: `SimLoan` is declared after `CallbackContext` and therefore
        // drops first, waiting until no other thread holds a borrow of
        // `self.simulator`.
        unsafe { (*self.simulator).vpi_cb.depth = self.previous_depth };
        ACTIVE_SIMULATOR.with(|cell| cell.set(self.previous_simulator));
        ACTIVE_SIM_BORROWED.with(|cell| cell.set(self.previous_borrowed));
    }
}

/// Run callback `id` if it is still registered. Looking the entry up per call
/// (rather than iterating a copied list of entries) is what lets a routine
/// remove itself, or a later callback of the same batch, while the batch runs.
fn vpi_cb_invoke(sp: *mut Simulator, id: u64, f: &Fire) -> bool {
    if sp.is_null() {
        return false;
    }
    let sim = unsafe { &mut *sp };
    let depth = sim.vpi_cb.depth;
    if depth >= MAX_CB_DEPTH {
        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!(
                "[VPI] callbacks nested {} deep (a routine re-triggering itself?); deeper ones are dropped",
                MAX_CB_DEPTH
            );
        }
        return false;
    }
    let (reason, rtn, user_data, reg_obj, time_type, value_format, tpu, one_shot) =
        match sim.vpi_cb.entries.get_mut(&id) {
            Some(e) if e.live && e.registration.as_ref().is_none_or(|reg| reg.active()) => {
                if e.one_shot {
                    e.live = false;
                }
                (
                    e.reason,
                    e.rtn,
                    e.user_data,
                    e.obj,
                    e.time_type,
                    e.value_format,
                    e.ticks_per_unit,
                    e.one_shot,
                )
            }
            _ => return false,
        };
    if one_shot {
        sim.vpi_cb_uncount(reason);
    }
    let now = sim.time;
    let mut time = match time_type {
        vpi::SUPPRESS_TIME => s_vpi_time {
            type_: vpi::SUPPRESS_TIME,
            high: 0,
            low: 0,
            real: 0.0,
        },
        t => s_vpi_time {
            type_: t,
            high: (now >> 32) as u32,
            low: (now & 0xFFFF_FFFF) as u32,
            real: if t == vpi::SCALED_REAL_TIME {
                now as f64 / tpu
            } else {
                now as f64
            },
        },
    };
    // Payloads that live in thread-local scratch are copied into this frame:
    // a routine that calls vpi_get_value would otherwise overwrite its own
    // callback data.
    let mut own_vec: Vec<s_vpi_vecval>;
    let mut own_str: Vec<u8> = Vec::new();
    let mut own_time: s_vpi_time;
    let mut own_extra: Vec<u64> = Vec::new();
    let mut value = s_vpi_value {
        format: vpi::SUPPRESS_VAL,
        value: s_vpi_value_union { integer: 0 },
    };
    if let Some(t) = f.text {
        own_str.extend_from_slice(t.as_bytes());
        own_str.push(0);
        value.format = vpi::STRING_VAL;
        value.value.str = own_str.as_mut_ptr() as *mut libc::c_char;
    } else if let Some(v) = f.value {
        if value_format != vpi::SUPPRESS_VAL {
            value.format = value_format;
            let obj_ptr = if f.obj.is_null() {
                reg_obj as *mut c_void
            } else {
                f.obj
            };
            super::vpi_api::set_strength_hint_for_obj(sim, obj_ptr, f.type_code, value_format);
            let filled = fill_vpi_value(v, now, f.type_code, &mut value);
            super::vpi_api::clear_strength_hint();
            if filled {
                match value.format {
                    vpi::VECTOR_VAL => {
                        let words = (v.width.max(1) as usize).div_ceil(32);
                        own_vec = unsafe { std::slice::from_raw_parts(value.value.vector, words) }
                            .to_vec();
                        value.value.vector = own_vec.as_mut_ptr();
                    }
                    vpi::BIN_STR_VAL
                    | vpi::OCT_STR_VAL
                    | vpi::HEX_STR_VAL
                    | vpi::DEC_STR_VAL
                    | vpi::STRING_VAL => {
                        own_str = unsafe { std::ffi::CStr::from_ptr(value.value.str) }
                            .to_bytes_with_nul()
                            .to_vec();
                        value.value.str = own_str.as_mut_ptr() as *mut libc::c_char;
                    }
                    vpi::TIME_VAL => {
                        own_time = unsafe { *value.value.time };
                        value.value.time = &mut own_time;
                    }
                    _ => super::vpi_api::own_extra_payload(v.width, &mut value, &mut own_extra),
                }
            } else {
                value.format = vpi::SUPPRESS_VAL;
            }
        }
    }
    let mut cb_data = s_cb_data {
        reason,
        cb_rtn: rtn as *mut c_void,
        obj: if f.obj.is_null() {
            reg_obj as *mut c_void
        } else {
            f.obj
        },
        time: &mut time,
        value: &mut value,
        index: f.index,
        user_data: user_data as *mut c_void,
    };
    // `$display` output and file writes made so far come first.
    sim.vpi_sync_output();
    let worker = sim.vpi_worker_context();
    {
        let _context = CallbackContext::enter(sp, depth);
        // SAFETY: `sp` stays parked through the routine and its VPI
        // reentry takes the loan guard before accessing the simulator.
        let _loan = unsafe { SimLoan::new(sp, worker) };
        type CbFn = unsafe extern "C" fn(*mut s_cb_data) -> c_int;
        // SAFETY: the VPI client registered this routine with the callback ABI.
        let routine: CbFn = unsafe { std::mem::transmute(rtn as *const ()) };
        unsafe { routine(&mut cb_data) };
    }
    let sim = unsafe { &mut *sp };
    sim.vpi_drain_worker_cb_requests();
    if one_shot {
        // Both the entry and the handle go: a client does not have to free
        // the handle of a callback that has fired.
        if let Some(e) = sim.vpi_cb.entries.remove(&id) {
            if let Some(registration) = &e.registration {
                registration.retire();
            }
            VpiHandle::take_raw(std::ptr::without_provenance_mut(e.handle));
        }
    }
    true
}

/// A `vpiSimTime` / `vpiScaledRealTime` record as a tick count, scaled by the
/// time unit of the registration obj.
pub(super) fn time_to_ticks(t: &s_vpi_time, ticks_per_unit: f64) -> u64 {
    if t.type_ == vpi::SCALED_REAL_TIME {
        let v = t.real * ticks_per_unit;
        if v > 0.0 { v.round() as u64 } else { 0 }
    } else {
        ((t.high as u64) << 32) | t.low as u64
    }
}

/// Ticks per time unit of `obj` for vpiScaledRealTime: a module's own
/// timeunit, else (NULL or any other object) the simulation's, which is the
/// tick. Matches `vpi_get(vpiTimeUnit, obj)`.
pub(super) fn ticks_per_unit_of(sim: &Simulator, obj: *mut c_void) -> f64 {
    let unit = vpi_lookup(obj)
        .filter(|h| h.kind == VpiKind::Module)
        .map(|h| sim.reported_timescale_exp(&h.def_name).0);
    vpi_worker_metadata::ticks_per_vpi_unit(sim.module.tick_s, unit)
}

/// Leaf of a `m_scope_stack` entry or a hierarchical name.
fn scope_leaf(s: &str) -> String {
    let s = s.trim_start_matches([M_ROOT_MARK, M_SUBR_MARK]);
    s.rsplit('.').next().unwrap_or(s).to_string()
}

/// Is `format` one `fill_vpi_value` can render?
fn value_format_supported(format: c_int) -> bool {
    if format == vpi::SUPPRESS_VAL {
        return true;
    }
    let mut probe = s_vpi_value {
        format,
        value: s_vpi_value_union { integer: 0 },
    };
    fill_vpi_value(&Value::zero(1), 0, None, &mut probe)
}

impl Simulator {
    /// Recompute `vpi_cb_mask` from the per-reason counts.
    pub(super) fn vpi_cb_sync_mask(&mut self) {
        let previous = self.vpi_cb_mask;
        self.vpi_cb_mask = self.vpi_cb.mask();
        let pli_error = m(CB_PLI_ERROR);
        if (previous ^ self.vpi_cb_mask) & pli_error != 0 {
            self.vpi_cb
                .worker_requests
                .pli_error_installed
                .store(self.vpi_cb_mask & pli_error != 0, Ordering::Relaxed);
        }
    }

    fn vpi_cb_uncount(&mut self, reason: c_int) {
        if let Some(n) = self.vpi_cb.counts.0.get_mut(slot(reason)) {
            *n = n.saturating_sub(1);
        }
        self.vpi_cb_sync_mask();
    }

    /// Store a new entry and index it by its assigned registration ID.
    fn vpi_cb_insert(&mut self, id: u64, e: VpiCbEntry) {
        let reason = e.reason;
        if let Some(set) = timed_set_of(reason) {
            self.vpi_cb.set(set).insert((e.due, id));
        } else {
            let ids = self.vpi_cb.lists.entry(reason).or_default();
            let index = ids.partition_point(|&registered| registered < id);
            ids.insert(index, id);
        }
        if let CbTarget::Watch { sigs, .. } = &e.target {
            for &(sig, _) in sigs {
                let l = self.dpi_value_change_cbs.entry(sig).or_default();
                if !l.contains(&id) {
                    l.push(id);
                }
            }
        }
        self.vpi_cb.entries.insert(id, e);
        if let Some(n) = self.vpi_cb.counts.0.get_mut(slot(reason)) {
            *n += 1;
        }
        self.vpi_cb_sync_mask();
    }

    /// Unindex and drop callback `id`. True when it was still registered
    /// (not yet fired, if one-shot).
    fn vpi_cb_delete(&mut self, id: u64) -> bool {
        let Some(e) = self.vpi_cb.entries.remove(&id) else {
            return false;
        };
        if let Some(registration) = &e.registration {
            registration.retire();
        }
        if e.handle != 0 {
            VpiHandle::take_raw(std::ptr::without_provenance_mut(e.handle));
        }
        if let Some(set) = timed_set_of(e.reason) {
            self.vpi_cb.set(set).remove(&(e.due, id));
        } else if let Some(l) = self.vpi_cb.lists.get_mut(&e.reason) {
            l.retain(|&x| x != id);
        }
        if let CbTarget::Watch { sigs, .. } = &e.target {
            for &(sig, _) in sigs {
                if let Some(l) = self.dpi_value_change_cbs.get_mut(&sig) {
                    l.retain(|&x| x != id);
                    if l.is_empty() {
                        self.dpi_value_change_cbs.remove(&sig);
                    }
                }
            }
        }
        if e.live {
            if let Some(n) = self.vpi_cb.counts.0.get_mut(slot(e.reason)) {
                *n = n.saturating_sub(1);
            }
        }
        self.vpi_cb_sync_mask();
        e.live
    }

    #[inline(always)]
    pub(super) fn vpi_drain_worker_cb_requests(&mut self) {
        if self.vpi_cb.worker_requests.pending.load(Ordering::Acquire) {
            self.vpi_apply_worker_cb_requests();
        }
    }

    #[cold]
    fn vpi_apply_worker_cb_requests(&mut self) {
        for request in self.vpi_cb.worker_requests.take() {
            match request {
                VpiCbRequest::Register(id, entry) => {
                    if entry.registration.as_ref().is_some_and(|reg| reg.active()) {
                        self.vpi_cb_insert(id, *entry);
                    }
                }
                VpiCbRequest::Remove(id) => {
                    self.vpi_cb_delete(id);
                }
            }
        }
    }

    /// Register an xezim-internal value-change routine on `sig` (the UVM HDL
    /// polling service). Its `cb_data_p->value` is vpiSuppressVal.
    pub(super) fn vpi_cb_add_internal_watch(&mut self, sig: usize, rtn: usize, user_data: usize) {
        let last = self
            .signal_table
            .get(sig)
            .cloned()
            .unwrap_or_else(|| Value::zero(1));
        let id = self.vpi_cb.worker_requests.next_id();
        self.vpi_cb_insert(
            id,
            VpiCbEntry {
                reason: CB_VALUE_CHANGE,
                rtn,
                user_data,
                obj: 0,
                reg_time: None,
                reg_value_format: Some(vpi::SUPPRESS_VAL),
                reg_index: 0,
                time_type: vpi::SUPPRESS_TIME,
                value_format: vpi::SUPPRESS_VAL,
                ticks_per_unit: 1.0,
                due: 0,
                target: CbTarget::Watch {
                    sigs: vec![(sig, 0)],
                    slice: None,
                    last: vec![last],
                    type_code: vpi::REG,
                },
                live: true,
                one_shot: false,
                internal: true,
                handle: 0,
                registration: None,
            },
        );
    }

    /// Remove the internal value-change routine `rtn`/`user_data` on `sig`.
    pub(super) fn vpi_cb_remove_internal_watch(
        &mut self,
        sig: usize,
        rtn: usize,
        user_data: usize,
    ) {
        let ids: Vec<u64> = self
            .dpi_value_change_cbs
            .get(&sig)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|id| {
                self.vpi_cb
                    .entries
                    .get(id)
                    .is_some_and(|e| e.internal && e.rtn == rtn && e.user_data == user_data)
            })
            .collect();
        for id in ids {
            self.vpi_cb_delete(id);
        }
    }

    /// Flush `$display` output (only if anything was written since the last
    /// flush) and file writes, so a callback's `vpi_printf` lands after them.
    pub(super) fn vpi_sync_output(&mut self) {
        if self.stdout_unsynced {
            self.stdout_unsynced = false;
            self.flush_stdout();
        }
        self.flush_file_writes();
    }

    /// Fire the `set` callbacks due at or before now, earliest first. True
    /// when any ran.
    ///
    /// cbNBASynch, cbReadWriteSynch and cbAtEndOfSimTime fire only the batch
    /// pending on entry: one a routine registers for the same time waits for
    /// the next pass through its region, after the deltas the routine's own
    /// writes cause (cocotb applies queued writes from cbReadWriteSynch and
    /// queues the writes they trigger for the next one). The Pre-Active and
    /// read-only reasons, which cannot cause deltas, drain completely.
    fn vpi_fire_due(&mut self, set: TimedSet) -> bool {
        let now = self.time;
        let sp = self as *mut Simulator;
        let one_batch = matches!(set, TimedSet::Nba | TimedSet::Rw | TimedSet::AtEnd);
        let mut fired = false;
        loop {
            let batch: Vec<(u64, u64)> = self
                .vpi_cb
                .set_ref(set)
                .range(..=(now, u64::MAX))
                .copied()
                .collect();
            if batch.is_empty() {
                break;
            }
            for key in batch {
                // A routine earlier in the batch may have removed this one.
                if self.vpi_cb.set(set).remove(&key) {
                    fired |= vpi_cb_invoke(sp, key.1, &Fire::NONE);
                }
            }
            if one_batch {
                break;
            }
        }
        fired
    }

    /// Anything left to run in the current time slot?
    fn vpi_same_time_work(&self) -> bool {
        self.dirty_any
            || self.event_queue.next_time() == Some(self.time)
            || self.next_vpi_put_time().is_some_and(|tick| tick <= self.time)
            || !self.nba_fast.is_empty()
            || !self.nba_queue.is_empty()
            || !self.inactive_queue.is_empty()
            || !self.pending_reactive.is_empty()
            || !self.nba_region_waiters.is_empty()
            || !self.deferred_clocking_conts.is_empty()
            || !self.deferred_clocking_guarded.is_empty()
    }

    /// After callbacks that may have written: a fresh delta, so a deposited
    /// value is evaluated like any active-region write — edge-sensitive
    /// blocks see it before the next snapshot absorbs it as the baseline.
    /// True when same-time work remains for the scheduler.
    fn vpi_open_delta(&mut self) -> bool {
        if self.dirty_any {
            self.settle_combinatorial();
        }
        self.check_edges();
        let _ = self.drain_edge_cascade(self.cascade_limit);
        // §14.13: a clock deposited by a synchronization callback opens a
        // new delta at this time. Complete its sampling and clocking-event
        // delivery after the resulting NBAs, before absorbing the edge into
        // the next snapshot. Otherwise @(cb) remains deferred until another
        // clock toggle, and #0 inputs still expose the preceding edge.
        self.drain_observed_region();
        // §16.5.1: the assertions tick in the slot of an edge a routine makes.
        self.vpi_observed();
        self.tick_clocking_blocks();
        let edge_drove = std::mem::take(&mut self.clocking_edge_drive_dirty);
        if edge_drove && self.dirty_any {
            self.settle_combinatorial();
        }
        if self.clocking_mirror_dirty || edge_drove {
            self.clocking_mirror_dirty = false;
            let saved = self.edge_dispatch_phase;
            self.edge_dispatch_phase = "clocking-mirror";
            self.check_edges();
            self.edge_dispatch_phase = saved;
            let _ = self.drain_edge_cascade(self.cascade_limit);
        }
        if self.vpi_observes_slot() {
            self.sva_observed_samples();
        }
        // §4.5: the Observed region, where the slot's `#0` reports mature,
        // comes before the Reactive one. In the delta a slot-end callback
        // opened they mature once its Active region set is empty, before a
        // program or clocking waiter its clock woke runs (and may `$finish`).
        // A callback the routine registered for this slot runs first: its
        // writes may still flush a report.
        if self.vpi_slot_maturing {
            self.mature_deferred_observed_if_ready();
        }
        // The Reactive work waits while `sva_post_nba` finishes the slot
        // before an assertion clock event (§4.4.2).
        if !self.sva_post_nba_busy {
            self.drain_deferred_clocking_conts();
            self.drain_reactive_region();
            self.drain_nba_region_waiters();
        }
        self.snapshot_edge_signals();
        // §4.4.2.3: a process this delta woke may have parked at a `#0`. The
        // event loop does not look at the Inactive queue when it picks the
        // next time, so queue the continuation at the current time, as the
        // end of `run_one_tick` does. Left parked, it resumed only in the
        // next slot, or never when nothing else was scheduled.
        // `sva_post_nba` promotes its own.
        if !self.sva_post_nba_busy {
            self.promote_inactive_to_active();
        }
        self.vpi_same_time_work()
    }

    /// A cbNBASynch or cbReadWriteSynch due now: the active region set
    /// (§4.4.2) still has work, which comes before the Observed region.
    #[inline]
    pub(super) fn vpi_synch_due(&self) -> bool {
        let now = self.time;
        let due = |s: &BTreeSet<(u64, u64)>| s.first().is_some_and(|&(t, _)| t <= now);
        self.vpi_cb_mask & (m(CB_NBA_SYNCH) | m(CB_READ_WRITE_SYNCH)) != 0
            && (due(&self.vpi_cb.nba) || due(&self.vpi_cb.rw))
    }

    /// §16.5.1, §4.4.2: the Observed region of a delta a VPI routine opened.
    /// cocotb's Clock writes the clock from cbReadWriteSynch; the concurrent
    /// assertions tick in that slot, with its Preponed samples
    /// (`sva_observed`). Without this they ticked in a later delta or the
    /// next slot and read every flop's new value. A slot the nested
    /// scheduler ran took no samples. Once a routine has finished the run
    /// (`vpi_control(vpiFinish)` runs `$finish`, §20.2) nothing is
    /// evaluated: cocotb ends a test from the value-change callback of an
    /// edge, and that edge's Observed region never comes.
    fn vpi_observed(&mut self) {
        if self.vpi_observes_slot() {
            self.sva_observed();
        }
    }

    fn vpi_observes_slot(&self) -> bool {
        !self.finished && self.sva_preponed_slot == Some(self.time)
    }

    /// §4.4.2: the Observed region of a delta in whose slot a cbNBASynch or
    /// cbReadWriteSynch is still due. The whole active region set comes
    /// before the Observed region (its Active, Inactive and NBA work, the
    /// Pre-NBA cbNBASynch and Post-NBA cbReadWriteSynch routines), and the
    /// Observed region before the Reactive work (clocking-event waiters,
    /// program code). xezim runs cbReadWriteSynch at the end of a delta,
    /// after that Reactive work, so evaluated there, `disable iff` would
    /// read a reset a cocotb test releases after `RisingEdge` too late. With
    /// a clock event recorded, this runs the three steps in order, in one
    /// loop that a routine queuing another cannot turn into recursion: the
    /// nested `sva_observed` of a delta opened here only records clock
    /// events (a routine that moves the clock back does not lose one), and
    /// that delta holds its Reactive work, so a reset a clocking-event waiter
    /// raises at the edge still comes after the attempt.
    #[inline(never)]
    pub(super) fn sva_post_nba(&mut self) {
        self.note_sva_edges();
        if self.sva_post_nba_busy {
            return;
        }
        self.sva_post_nba_busy = true;
        // 1. Finish the slot's active region set, one delta at a time, in
        //    region order: the Active and Inactive work until none is left
        //    (as `run_one_tick` runs it: the processes due now, the `wait`
        //    conditions they satisfy, the `#0` continuations they park),
        //    then the due cbNBASynch batch, then the NBA region
        //    (`vpi_open_delta`), and once all of that is done the due
        //    cbReadWriteSynch batch. A batch that queues another is the
        //    next round.
        let now = self.time;
        let due = |s: &BTreeSet<(u64, u64)>| s.first().is_some_and(|&(t, _)| t <= now);
        let mut rounds = 0u32;
        let mut put_passes = 0;
        // A slot that never settles (a zero-delay spinner) is left to the
        // event loop's livelock handling once the loop gives up.
        while self.sva_owed
            && !self.finished
            && self.time == now
            && !self.zero_delay_defer_pending
            && rounds < SVA_POST_NBA_ROUNDS
            && !crate::compiler::interrupt::interrupt_requested()
        {
            rounds += 1;
            self.vpi_checkpoint();
            let mut work = false;
            loop {
                while self.event_queue.next_time() == Some(now)
                    && !self.finished
                    && !self.zero_delay_defer_pending
                {
                    let Some((pid, stmts)) = self.event_queue.pop_front(now) else {
                        break;
                    };
                    self.run_scheduled_process(pid, &stmts);
                    if !self.is_pid_suspended(pid) {
                        self.child_finished(pid);
                    }
                    work = true;
                }
                if self.finished || self.zero_delay_defer_pending {
                    break;
                }
                work |= self.drain_active_delayed_updates();
                self.drain_condition_waiters(true, false);
                // §4.4.2.3: finish puts queued by resumed waiters in Active.
                if self.vpi_put_due() {
                    if !self.continue_vpi_put_pass(&mut put_passes) {
                        break;
                    }
                    continue;
                }
                if self.event_queue.next_time() == Some(now) {
                    continue;
                }
                if self.promote_inactive_to_active() {
                    if self.dirty_any {
                        self.settle_combinatorial();
                    }
                    self.check_edges();
                    work = true;
                    continue;
                }
                break;
            }
            if !self.inactive_queue.is_empty() {
                self.drain_inactive_pre_nba();
                work = true;
            }
            if self.finished {
                break;
            }
            if self.vpi_cb_mask & m(CB_NBA_SYNCH) != 0 && due(&self.vpi_cb.nba) {
                work |= self.vpi_fire_due(TimedSet::Nba);
            }
            work |= self.dirty_any
                || !self.nba_fast.is_empty()
                || !self.nba_queue.is_empty()
                || !self.packed_nba.is_empty();
            if !work && self.vpi_cb_mask & m(CB_READ_WRITE_SYNCH) != 0 && due(&self.vpi_cb.rw) {
                work = self.vpi_fire_due(TimedSet::Rw);
            }
            if !work {
                break;
            }
            self.vpi_open_delta();
        }
        self.sva_post_nba_busy = false;
        // 2. Evaluate the recorded clock events.
        self.tick_sva_sites();
        // 3. The caller then resumes the Reactive work: clocking-event
        //    waiters, program code and Re-NBA waiters, held by the deltas
        //    above.
    }

    /// Earliest tick a pending simulation-time callback holds the scheduler
    /// at. Same-time cbNBASynch/cbReadWriteSynch/cbAtEndOfSimTime/
    /// cbReadOnlySynch are serviced by the slot's own deltas and its end, so
    /// only future ones count.
    pub(super) fn next_vpi_cb_time(&self) -> Option<u64> {
        if self.vpi_cb_mask & MASK_TIMED == 0 {
            return None;
        }
        let now = self.time;
        let st = &self.vpi_cb;
        let later = |s: &BTreeSet<(u64, u64)>| {
            s.range((now.saturating_add(1), 0)..)
                .next()
                .map(|&(t, _)| t)
        };
        [
            st.after_delay.first().map(|&(t, _)| t),
            st.at_start.first().map(|&(t, _)| t),
            later(&st.nba),
            later(&st.rw),
            later(&st.at_end),
            later(&st.ro),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// cbAfterDelay due now (§38.36.2), in the first delta of its time.
    pub(super) fn fire_due_after_delay_cbs(&mut self) -> bool {
        if self.vpi_cb_mask & m(CB_AFTER_DELAY) == 0 {
            return false;
        }
        self.vpi_fire_due(TimedSet::AfterDelay)
    }

    /// Start of a time slot (Pre-Active): cbNextSimTime registered before now,
    /// then cbAtStartOfSimTime for now. True when any fired.
    pub(super) fn vpi_slot_start(&mut self) -> bool {
        let now = self.time;
        let sp = self as *mut Simulator;
        let mut fired = false;
        if self.vpi_cb_mask & m(CB_NEXT_SIM_TIME) != 0 {
            for id in self.vpi_cb.list(CB_NEXT_SIM_TIME) {
                let due = self
                    .vpi_cb
                    .entries
                    .get(&id)
                    .filter(|e| e.live)
                    .map(|e| e.due < now);
                if due == Some(true) {
                    if let Some(l) = self.vpi_cb.lists.get_mut(&CB_NEXT_SIM_TIME) {
                        l.retain(|&x| x != id);
                    }
                    fired |= vpi_cb_invoke(sp, id, &Fire::NONE);
                }
            }
        }
        if self.vpi_cb_mask & m(CB_AT_START_OF_SIM_TIME) != 0 {
            fired |= self.vpi_fire_due(TimedSet::AtStart);
        }
        fired
    }

    /// cbNBASynch (Pre-NBA region), called just before the NBA region runs.
    pub(super) fn vpi_nba_synch(&mut self) {
        if self.vpi_fire_due(TimedSet::Nba) && self.dirty_any {
            self.settle_combinatorial();
        }
    }

    /// End of a delta: deferred notifications, value changes made by paths
    /// that bypass `write_sig!`, then cbReadWriteSynch — the Post-NBA region,
    /// which runs once the active, inactive and NBA regions are empty, so
    /// not while this delta left same-time processes to run.
    pub(super) fn vpi_tick_end(&mut self) {
        if self.vpi_cb_mask & MASK_TICK_END == 0 {
            return;
        }
        self.vpi_checkpoint();
        if self.vpi_cb_mask & m(CB_READ_WRITE_SYNCH) != 0
            && !self.vpi_same_time_work()
            && self.vpi_fire_due(TimedSet::Rw)
        {
            self.vpi_open_delta();
        }
    }
    /// The Post-NBA part of `vpi_slot_end`: the slot's leftover cbNBASynch and
    /// cbReadWriteSynch routines. True when one ran.
    pub(super) fn vpi_slot_post_nba(&mut self) -> bool {
        if self.vpi_cb_mask & MASK_SLOT_END == 0 {
            return false;
        }
        let mut fired = self.vpi_checkpoint();
        self.vpi_slot_maturing = true;
        for set in [TimedSet::Nba, TimedSet::Rw] {
            if self.vpi_fire_due(set) {
                fired = true;
                if self.vpi_open_delta() {
                    break;
                }
            }
        }
        self.vpi_slot_maturing = false;
        fired
    }

    /// End of the current time slot: leftover cbNBASynch / cbReadWriteSynch,
    /// cbAtEndOfSimTime (Pre-Postponed), then cbReadOnlySynch (Postponed).
    ///
    /// True when a callback ran: the caller must look again before moving
    /// time, since the routine may have created work in this slot or
    /// registered an earlier timer than the one it was about to advance to.
    pub(super) fn vpi_slot_end(&mut self) -> bool {
        if self.vpi_cb_mask & MASK_SLOT_END == 0 {
            return false;
        }
        let mut fired = self.vpi_checkpoint();
        for set in [TimedSet::Nba, TimedSet::Rw, TimedSet::AtEnd] {
            if self.vpi_fire_due(set) {
                fired = true;
                if self.vpi_open_delta() {
                    return true;
                }
            }
        }
        if fired {
            return true;
        }
        let now = self.time;
        if self.vpi_cb.ro.first().is_some_and(|&(t, _)| t <= now) {
            self.vpi_set_read_only(true);
            self.vpi_fire_due(TimedSet::Ro);
            self.vpi_set_read_only(false);
            return true;
        }
        false
    }

    /// Deferred notifications and the value-change poll. True when any
    /// callback ran.
    pub(super) fn vpi_checkpoint(&mut self) -> bool {
        let mut fired = false;
        if self.vpi_cb_mask & MASK_PENDING != 0 {
            fired |= self.vpi_flush_pending();
        }
        if self.vpi_cb_mask & m(CB_VALUE_CHANGE) != 0 {
            fired |= self.vpi_vc_poll();
        }
        fired
    }

    // ------------------------------------------------------------------
    // cbValueChange
    // ------------------------------------------------------------------

    /// Compare every watched object against the value last reported for it
    /// and report the differences. Catches writes that do not go through
    /// `write_sig!` (continuous assignments, compiled blocks).
    fn vpi_vc_poll(&mut self) -> bool {
        let mut fired = false;
        for id in self.vpi_cb.list(CB_VALUE_CHANGE) {
            let n = match self.vpi_cb.entries.get(&id) {
                Some(VpiCbEntry {
                    target: CbTarget::Watch { sigs, .. },
                    live: true,
                    ..
                }) => sigs.len(),
                _ => continue,
            };
            for k in 0..n {
                fired |= self.vpi_vc_check(id, k);
            }
        }
        fired
    }

    pub(super) fn vpi_vc_after_put_batch(&mut self) {
        if !self.dpi_value_change_cbs.is_empty()
            && self.vpi_cb.depth == 0
            && vpi_is_active(self)
        {
            self.vpi_vc_poll();
        }
    }

    /// Report watched word `k` of callback `id` if it changed.
    fn vpi_vc_check(&mut self, id: u64, k: usize) -> bool {
        let (cur, index, type_code) = {
            let Some(VpiCbEntry {
                target:
                    CbTarget::Watch {
                        sigs,
                        slice,
                        last,
                        type_code,
                    },
                live: true,
                ..
            }) = self.vpi_cb.entries.get_mut(&id)
            else {
                return false;
            };
            let Some(&(sig, index)) = sigs.get(k) else {
                return false;
            };
            let Some(v) = self.signal_table.get(sig) else {
                return false;
            };
            let cur = match slice {
                Some((lsb, w)) => {
                    let mut s = Value::zero(*w);
                    for i in 0..*w as usize {
                        s.set_bit_code(i, v.get_bit_code(*lsb as usize + i));
                    }
                    s
                }
                None => v.clone(),
            };
            if last[k] == cur {
                return false;
            }
            last[k] = cur.clone();
            (cur, index, *type_code)
        };
        vpi_cb_invoke(
            self as *mut Simulator,
            id,
            &Fire {
                obj: std::ptr::null_mut(),
                value: Some(&cur),
                type_code: Some(type_code),
                text: None,
                index,
            },
        )
    }

    // ------------------------------------------------------------------
    // cbForce / cbRelease / cbAssign / cbDeassign / cbDisable
    // ------------------------------------------------------------------

    /// A force or procedural assign of `sig` (None: storage outside the
    /// signal table) has taken effect: cbForce / cbAssign.
    pub(super) fn vpi_notify_override(&mut self, reason: c_int, sig: Option<usize>) {
        if self.vpi_cb_mask & m(reason) == 0 {
            return;
        }
        let sp = self as *mut Simulator;
        let value = sig.and_then(|s| self.signal_table.get(s).cloned());
        let mut temp: *mut c_void = std::ptr::null_mut();
        for id in self.vpi_cb.list(reason) {
            let hit = match self.vpi_cb.entries.get(&id).map(|e| &e.target) {
                Some(CbTarget::Override(None)) => true,
                Some(CbTarget::Override(Some(t))) => Some(*t) == sig,
                _ => false,
            };
            if !hit {
                continue;
            }
            // NULL-registered: the object is the forced one (xezim has no
            // statement objects to hand out instead).
            let registered_null = self.vpi_cb.entries.get(&id).is_some_and(|e| e.obj == 0);
            if registered_null && temp.is_null() {
                if let Some(s) = sig {
                    let name = self.name_for_id(s).to_string();
                    if !name.is_empty() {
                        temp = new_vpi_handle(self, &name, s);
                    }
                }
            }
            let type_code = sig.map(|s| vpi_type_of(self, self.name_for_id(s), s));
            vpi_cb_invoke(
                sp,
                id,
                &Fire {
                    obj: if registered_null {
                        temp
                    } else {
                        std::ptr::null_mut()
                    },
                    value: value.as_ref(),
                    type_code,
                    text: None,
                    index: 0,
                },
            );
        }
        if !temp.is_null() {
            // SAFETY: `temp` was created above via `into_raw()` and is not aliased.
            vpi_free_object(temp);
        }
    }

    /// A release or deassign: reported at the next checkpoint, once the
    /// released net has been re-driven.
    pub(super) fn vpi_queue_release(&mut self, reason: c_int, sig: Option<usize>) {
        if self.vpi_cb_mask & m(reason) == 0 {
            return;
        }
        self.vpi_cb.pending.push(Pending::Release { reason, sig });
        self.vpi_cb_sync_mask();
    }

    /// A `disable name` is executing in the current process.
    pub(super) fn vpi_note_disable(&mut self, name: &str, fork_target: Option<&str>) {
        let leaf = scope_leaf(name);
        // Processes the disable terminates, as the Disable arm computes them.
        let mut affected: HashSet<usize> = HashSet::default();
        affected.insert(self.current_pid);
        if let Some(children) = fork_target.and_then(|key| self.fork_block_children.get(key)).cloned() {
            for c in children {
                affected.insert(c);
                affected.extend(self.collect_fork_descendants(c));
            }
        }
        if let Some(&pid) = self.disable_labels.get(name) {
            affected.insert(pid);
        }
        if let Some(pids) = self.active_task_pids.get(name) {
            affected.extend(pids.iter().copied());
        }
        let ids: Vec<u64> = self
            .vpi_cb
            .list(CB_DISABLE)
            .into_iter()
            .filter(|id| match self.vpi_cb.entries.get(id).map(|e| &e.target) {
                Some(CbTarget::Disable { pid, names }) => {
                    names.iter().any(|n| *n == leaf) && pid.is_none_or(|p| affected.contains(&p))
                }
                _ => false,
            })
            .collect();
        if !ids.is_empty() {
            self.vpi_cb.pending.push(Pending::Disable { ids });
            self.vpi_cb_sync_mask();
        }
    }

    fn vpi_flush_pending(&mut self) -> bool {
        let pending = std::mem::take(&mut self.vpi_cb.pending);
        self.vpi_cb_sync_mask();
        let sp = self as *mut Simulator;
        let mut fired = false;
        for p in pending {
            match p {
                Pending::Release { reason, sig } => {
                    if self.vpi_cb_mask & m(reason) == 0 {
                        continue;
                    }
                    let value = sig.and_then(|s| self.signal_table.get(s).cloned());
                    let mut temp: *mut c_void = std::ptr::null_mut();
                    for id in self.vpi_cb.list(reason) {
                        let (hit, null_obj) = match self.vpi_cb.entries.get(&id) {
                            Some(e) => match &e.target {
                                CbTarget::Override(None) => (true, e.obj == 0),
                                CbTarget::Override(Some(t)) => (Some(*t) == sig, e.obj == 0),
                                _ => (false, false),
                            },
                            None => (false, false),
                        };
                        if !hit {
                            continue;
                        }
                        if null_obj && temp.is_null() {
                            if let Some(s) = sig {
                                let name = self.name_for_id(s).to_string();
                                if !name.is_empty() {
                                    temp = new_vpi_handle(self, &name, s);
                                }
                            }
                        }
                        let type_code = sig.map(|s| vpi_type_of(self, self.name_for_id(s), s));
                        fired |= vpi_cb_invoke(
                            sp,
                            id,
                            &Fire {
                                obj: if null_obj { temp } else { std::ptr::null_mut() },
                                value: value.as_ref(),
                                type_code,
                                text: None,
                                index: 0,
                            },
                        );
                    }
                    if !temp.is_null() {
                        // SAFETY: `temp` was created above via `into_raw()` and is not aliased.
                        vpi_free_object(temp);
                    }
                }
                Pending::Disable { ids } => {
                    for id in ids {
                        fired |= vpi_cb_invoke(sp, id, &Fire::NONE);
                    }
                }
            }
        }
        fired
    }

    // ------------------------------------------------------------------
    // cbStmt
    // ------------------------------------------------------------------

    /// Before `stmt` executes (only called while a cbStmt is registered).
    /// `from_stream`: called by the process loop, which runs some statements
    /// itself (timing controls, blocking blocks and branches) and hands the
    /// rest to `exec_statement` — that second sighting is not reported.
    #[cold]
    #[inline(never)]
    pub(super) fn vpi_stmt_hook(&mut self, stmt: &Statement, from_stream: bool) {
        let p = stmt as *const Statement as usize;
        if from_stream {
            self.vpi_cb.stmt_reported = p;
        } else if std::mem::take(&mut self.vpi_cb.stmt_reported) == p {
            return;
        }
        if matches!(
            stmt.kind,
            StatementKind::Null
                | StatementKind::Import(_)
                | StatementKind::ScopePop
                | StatementKind::LoopStep
                | StatementKind::ForeachTail(_)
                | StatementKind::ForeverTail { .. }
        ) {
            return;
        }
        let sp = self as *mut Simulator;
        for id in self.vpi_cb.list(CB_STMT) {
            let hit = match self.vpi_cb.entries.get(&id).map(|e| &e.target) {
                Some(CbTarget::Scope(s)) => *s == self.current_scope,
                // A subroutine's statements are none of a procedure's.
                Some(CbTarget::Stmt(t)) => {
                    t.is(stmt, &self.current_scope)
                        && !self.m_scope_stack.iter().any(|s| s.starts_with(M_SUBR_MARK))
                }
                _ => false,
            };
            if hit {
                vpi_cb_invoke(sp, id, &Fire::NONE);
            }
        }
    }

    // ------------------------------------------------------------------
    // Action callbacks
    // ------------------------------------------------------------------

    /// Fire every callback of an action `reason`.
    fn vpi_fire_action(&mut self, reason: c_int, f: &Fire) -> bool {
        self.vpi_drain_worker_cb_requests();
        if self.vpi_cb_mask & m(reason) == 0 {
            return false;
        }
        let sp = self as *mut Simulator;
        let mut fired = false;
        for id in self.vpi_cb.list(reason) {
            if is_one_shot(reason) {
                if let Some(l) = self.vpi_cb.lists.get_mut(&reason) {
                    l.retain(|&x| x != id);
                }
            }
            fired |= vpi_cb_invoke(sp, id, f);
        }
        fired
    }

    /// cbEndOfCompile then cbStartOfSimulation, at the start of `simulate()`.
    /// The assertion system initializes before cbStartOfSimulation and is on
    /// from the start (§39.4.1), unless a routine called before then turned
    /// it off.
    pub(super) fn vpi_start_of_simulation(&mut self) {
        self.vpi_fire_action(CB_END_OF_COMPILE, &Fire::NONE);
        self.vpi_fire_assert_sys(CB_ASSERT_SYS_INITIALIZED);
        if self.assert_ctl_system_on() {
            self.vpi_fire_assert_sys(CB_ASSERT_SYS_ON);
        }
        self.vpi_fire_action(CB_START_OF_SIMULATION, &Fire::NONE);
        if self.vpi_cb_mask & m(CB_START_OF_THREAD) != 0 {
            self.vpi_static_threads_started();
        }
    }

    /// Fire the callbacks of a reason that carries no data.
    pub(super) fn vpi_fire_plain(&mut self, reason: c_int) {
        self.vpi_fire_action(reason, &Fire::NONE);
    }

    /// The registered restart callbacks as (reason, routine, user_data).
    pub(super) fn vpi_restart_cbs(&self) -> Vec<(c_int, usize, usize)> {
        [CB_START_OF_RESTART, CB_END_OF_RESTART]
            .into_iter()
            .flat_map(|reason| self.vpi_cb.list(reason))
            .filter_map(|id| self.vpi_cb.entries.get(&id))
            .filter(|e| e.registration.as_ref().is_none_or(|r| r.active()))
            .map(|e| (e.reason, e.rtn, e.user_data))
            .collect()
    }

    /// Register a restart callback a checkpoint holds.
    pub(super) fn vpi_add_restart_cb(&mut self, reason: c_int, rtn: usize, user_data: usize) {
        let id = self.vpi_cb.worker_requests.next_id();
        self.vpi_cb_insert(
            id,
            VpiCbEntry {
                reason,
                rtn,
                user_data,
                obj: 0,
                reg_time: None,
                reg_value_format: None,
                reg_index: 0,
                time_type: vpi::SIM_TIME,
                value_format: vpi::SUPPRESS_VAL,
                ticks_per_unit: 1.0,
                due: 0,
                target: CbTarget::None,
                live: true,
                one_shot: false,
                internal: false,
                handle: 0,
                registration: None,
            },
        );
    }

    /// §38.36.3: a restart removes every callback except cbStartOfRestart
    /// and cbEndOfRestart.
    pub(super) fn vpi_remove_cbs_for_restart(&mut self) {
        self.vpi_drain_worker_cb_requests();
        let mut ids: Vec<u64> = self
            .vpi_cb
            .entries
            .iter()
            .filter(|(_, e)| {
                !e.internal && !matches!(e.reason, CB_START_OF_RESTART | CB_END_OF_RESTART)
            })
            .map(|(&id, _)| id)
            .collect();
        ids.sort_unstable();
        for id in ids {
            self.vpi_cb_delete(id);
        }
        self.vpi_cb.pending.clear();
        self.vpi_cb_sync_mask();
        self.vpi_assert_remove_all_cbs();
    }

    /// An assertion system callback (§39.4.1). None follows
    /// cbAssertionSysEnd.
    pub(super) fn vpi_fire_assert_sys(&mut self, reason: c_int) {
        if !self.vpi_assert_ended() {
            self.vpi_fire_action(reason, &Fire::NONE);
        }
    }

    /// Whether a callback of the thread reason `reason` applies to `pid`.
    pub(super) fn vpi_cb_wants_thread(&mut self, reason: c_int, pid: usize) -> bool {
        self.vpi_drain_worker_cb_requests();
        self.vpi_cb.list(reason).iter().any(|id| {
            matches!(self.vpi_cb.entries.get(id).map(|e| &e.target),
                Some(CbTarget::Thread(t)) if t.is_none_or(|t| t == pid))
        })
    }

    /// Run the callbacks of `reason` that apply to thread `pid`.
    pub(super) fn vpi_fire_thread(&mut self, reason: c_int, pid: usize, obj: *mut c_void) {
        let sp = self as *mut Simulator;
        for id in self.vpi_cb.list(reason) {
            let hit = matches!(self.vpi_cb.entries.get(&id).map(|e| &e.target),
                Some(CbTarget::Thread(t)) if t.is_none_or(|t| t == pid));
            if hit {
                vpi_cb_invoke(sp, id, &Fire { obj, ..Fire::NONE });
            }
        }
    }

    /// After the event loop: cbEnterInteractive when `$stop` ended the run,
    /// then cbEndOfSimulation.
    pub(super) fn vpi_end_of_simulation(&mut self) {
        if std::mem::take(&mut self.vpi_cb.stop_requested) {
            self.vpi_fire_action(CB_ENTER_INTERACTIVE, &Fire::NONE);
        }
        self.vpi_fire_action(CB_END_OF_SIMULATION, &Fire::NONE);
        self.vpi_fire_assert_sys(CB_ASSERT_SYS_END);
    }

    /// `$stop` (or `vpi_control(vpiStop)`) executed.
    pub(super) fn vpi_note_stop(&mut self) {
        self.vpi_drain_worker_cb_requests();
        if self.vpi_cb_mask & m(CB_ENTER_INTERACTIVE) != 0 {
            self.vpi_cb.stop_requested = true;
        }
    }

    /// A run-time error (`$error`, `$fatal`, an illegal bin, a timing
    /// violation): cbError, with `vpi_chk_error` reporting it inside the
    /// routine.
    pub(super) fn vpi_notify_error(&mut self, message: &str) {
        self.vpi_drain_worker_cb_requests();
        if self.vpi_cb_mask & m(CB_ERROR) == 0 {
            return;
        }
        let saved = VPI_LAST_ERROR.with(|c| c.replace(Some((vpi::ERROR, message.to_string()))));
        self.vpi_fire_action(CB_ERROR, &Fire::NONE);
        VPI_LAST_ERROR.with(|c| *c.borrow_mut() = saved);
    }

    /// A timing-check violation: cbTchkViolation. xezim has no vpiTchk
    /// objects, so `obj` is NULL and `value` carries the violation text.
    pub(super) fn vpi_notify_tchk(&mut self, text: &str) {
        self.vpi_fire_action(
            CB_TCHK_VIOLATION,
            &Fire {
                text: Some(text),
                ..Fire::NONE
            },
        );
    }

    /// SIGINT / SIGTERM taken by the event loop: cbSignal, with the signal
    /// number in `index`.
    pub(super) fn vpi_notify_signal(&mut self) {
        let sig = INTERRUPT_SIGNAL.load(std::sync::atomic::Ordering::Relaxed);
        self.vpi_fire_action(
            CB_SIGNAL,
            &Fire {
                index: sig,
                ..Fire::NONE
            },
        );
    }

    /// An unknown `$name` was reached. The first time for each name,
    /// cbUnresolvedSystf runs with the name in `value->value.str`; it may
    /// register the name with `vpi_register_systf`. True when the name is
    /// registered afterwards, so the caller dispatches it instead of warning.
    pub(super) fn vpi_resolve_unknown_systf(&mut self, name: &str) -> bool {
        self.vpi_drain_worker_cb_requests();
        if self.vpi_cb_mask & m(CB_UNRESOLVED_SYSTF) == 0
            || name.starts_with("$__")
            || Self::known_system_name(name)
        {
            return false;
        }
        if self.vpi_cb.unresolved_seen.insert(name.to_string()) {
            self.vpi_fire_action(
                CB_UNRESOLVED_SYSTF,
                &Fire {
                    text: Some(name),
                    ..Fire::NONE
                },
            );
        }
        self.vpi_systf_registered(name)
    }

    /// Writes are refused while cbReadOnlySynch routines run.
    pub(super) fn vpi_in_read_only(&self) -> bool {
        self.vpi_cb.in_ro
    }

    fn vpi_set_read_only(&mut self, active: bool) {
        self.vpi_cb.in_ro = active;
        if let Some(clock) = &self.vpi_worker_metadata {
            clock.set_read_only(active);
        }
    }
}

/// cbPLIError: a VPI routine reported an error (which `vpi_chk_error` returns
/// inside the routine, and still returns to the caller afterwards).
pub(super) fn vpi_notify_pli_error() {
    if !has_active_sim() || IN_PLI_ERROR_CB.with(|c| c.get()) {
        return;
    }
    if ACTIVE_SIM_BORROWED.with(|c| c.get()) {
        PENDING_PLI_ERROR.with(|c| c.set(true));
        return;
    }
    if try_vpi_worker_phase(|worker| worker.cb_requests.may_deliver_pli_error()) == Some(false) {
        return;
    }
    try_active_sim("cbPLIError", |sim| {
        sim.vpi_drain_worker_cb_requests();
        if sim.vpi_cb_mask & m(CB_PLI_ERROR) == 0 {
            return;
        }
        let saved = VPI_LAST_ERROR.with(|c| c.borrow().clone());
        IN_PLI_ERROR_CB.with(|c| c.set(true));
        sim.vpi_fire_action(CB_PLI_ERROR, &Fire::NONE);
        IN_PLI_ERROR_CB.with(|c| c.set(false));
        VPI_LAST_ERROR.with(|c| *c.borrow_mut() = saved);
    });
}

pub(super) fn vpi_flush_pli_error() {
    if PENDING_PLI_ERROR.with(|c| c.replace(false)) {
        vpi_notify_pli_error();
    }
}

/// `write_sig!` wrote a watched signal: report the change now, so the
/// routine runs in the same region as the write. A write from inside a
/// callback (`vpi_put_value` from a routine) is not reported from within
/// it: the settle after the routine returns compares the watched values
/// and reports the change in the same time slot. Calling a routine while
/// another one runs aborts cocotb 1.x ("calling up again").
#[cold]
#[inline(never)]
pub(super) fn vpi_vc_written(sim: &mut Simulator, sig: usize) {
    if sim.vpi_committing_put_batch || sim.vpi_cb.depth > 0 || !vpi_is_active(sim) {
        return;
    }
    let ids = sim
        .dpi_value_change_cbs
        .get(&sig)
        .cloned()
        .unwrap_or_default();
    for id in ids {
        let ks: Vec<usize> = match sim.vpi_cb.entries.get(&id) {
            Some(VpiCbEntry {
                target: CbTarget::Watch { sigs, .. },
                ..
            }) => sigs
                .iter()
                .enumerate()
                .filter(|(_, (s, _))| *s == sig)
                .map(|(k, _)| k)
                .collect(),
            _ => continue,
        };
        for k in ks {
            sim.vpi_vc_check(id, k);
        }
    }
}

/// The objects a cbValueChange on `h` watches.
fn vpi_watch_target(sim: &Simulator, h: &VpiHandle) -> Result<CbTarget, String> {
    let current = |sig: usize| sim.signal_table.get(sig).cloned();
    match h.kind {
        VpiKind::Signal | VpiKind::Port => {
            let v = current(h.signal_id).ok_or("obj names no signal")?;
            Ok(CbTarget::Watch {
                sigs: vec![(h.signal_id, 0)],
                slice: None,
                last: vec![v],
                type_code: h.type_code,
            })
        }
        VpiKind::Slice => {
            let v = vpi_slice_read(sim, h).ok_or("obj names no signal")?;
            Ok(CbTarget::Watch {
                sigs: vec![(h.signal_id, 0)],
                slice: Some((h.lsb, h.width)),
                last: vec![v],
                type_code: h.type_code,
            })
        }
        VpiKind::Memory => {
            // §38.36.1: a change of any word; `index` names the word.
            let rel = vpi_strip_top(sim, &h.full_name).to_string();
            let (lo, hi, _) = sim.array_bounds_opt(rel.as_str())
                .ok_or("memory not found")?;
            let mut sigs = Vec::new();
            let mut last = Vec::new();
            for i in lo.min(hi)..=lo.max(hi) {
                if let Some(&id) = sim
                    .signal_name_to_id
                    .get(format!("{}[{}]", rel, i).as_str())
                {
                    sigs.push((id, i as c_int));
                    last.push(current(id).unwrap_or_else(|| Value::zero(1)));
                }
            }
            if sigs.is_empty() {
                return Err("memory has no words".into());
            }
            Ok(CbTarget::Watch {
                sigs,
                slice: None,
                last,
                type_code: vpi::REG,
            })
        }
        _ => Err("cbValueChange needs a net, variable, part-select, port or memory".into()),
    }
}

struct CallbackSlotPhase {
    started: bool,
    read_only: bool,
}

fn callback_event_time_type(reg_time: Option<s_vpi_time>) -> Result<c_int, String> {
    match reg_time.map(|t| t.type_) {
        None => Ok(vpi::SIM_TIME),
        Some(t @ (vpi::SIM_TIME | vpi::SCALED_REAL_TIME | vpi::SUPPRESS_TIME)) => Ok(t),
        Some(t) => Err(format!("time->type {} is not a time format", t)),
    }
}

/// Prepare registrations that can be resolved from time and handle metadata
/// (§38.36). A same-slot timer needs the owner's current phase.
fn prepare_callback(
    entry: &mut VpiCbEntry,
    object: Option<&VpiHandle>,
    now: u64,
    phase: Option<CallbackSlotPhase>,
) -> Result<bool, String> {
    let reason = entry.reason;
    let time = entry.reg_time;
    let tpu = entry.ticks_per_unit;
    match reason {
        CB_AT_START_OF_SIM_TIME | CB_AT_END_OF_SIM_TIME => {
            let t = time.ok_or("a simulation-time callback needs a time")?;
            if !matches!(t.type_, vpi::SIM_TIME | vpi::SCALED_REAL_TIME) {
                return Err(format!(
                    "time->type {} is not vpiSimTime/vpiScaledRealTime",
                    t.type_
                ));
            }
            let due = time_to_ticks(&t, tpu);
            let too_late = if due == now {
                let Some(phase) = phase else {
                    return Ok(false);
                };
                phase.read_only || (reason == CB_AT_START_OF_SIM_TIME && phase.started)
            } else {
                due < now
            };
            if too_late {
                return Err(format!("time {} has already started (now {})", due, now));
            }
            entry.due = due;
            entry.time_type = t.type_;
        }
        CB_AFTER_DELAY | CB_READ_WRITE_SYNCH | CB_READ_ONLY_SYNCH | CB_NBA_SYNCH => {
            // A NULL time is a zero delay.
            let (delay, time_type) = match time {
                None => (0, vpi::SIM_TIME),
                Some(t) if matches!(t.type_, vpi::SIM_TIME | vpi::SCALED_REAL_TIME) => {
                    (time_to_ticks(&t, tpu), t.type_)
                }
                Some(t) => {
                    return Err(format!(
                        "time->type {} is not vpiSimTime/vpiScaledRealTime",
                        t.type_
                    ));
                }
            };
            let due = now.saturating_add(delay);
            if due == now {
                let Some(phase) = phase else {
                    return Ok(false);
                };
                if delay == 0 && phase.read_only && reason != CB_READ_ONLY_SYNCH {
                    return Err("the current time is in its read-only region".into());
                }
            }
            entry.due = due;
            entry.time_type = time_type;
        }
        CB_NEXT_SIM_TIME => {
            entry.due = now;
            entry.time_type = match time.map(|t| t.type_) {
                Some(vpi::SCALED_REAL_TIME) => vpi::SCALED_REAL_TIME,
                _ => vpi::SIM_TIME,
            };
        }
        CB_FORCE | CB_RELEASE | CB_ASSIGN | CB_DEASSIGN => {
            entry.target = match object {
                None => CbTarget::Override(None),
                Some(h) if matches!(h.kind, VpiKind::Signal | VpiKind::Port) => {
                    CbTarget::Override(Some(h.signal_id))
                }
                Some(_) => return Err("obj must be a net or variable, or NULL".into()),
            };
            entry.time_type = callback_event_time_type(time)?;
            let format = entry.reg_value_format.unwrap_or(vpi::SUPPRESS_VAL);
            if !value_format_supported(format) {
                return Err(format!("value->format {} is not supported", format));
            }
            entry.value_format = format;
        }
        CB_START_OF_THREAD | CB_END_OF_THREAD => {
            entry.target = match object {
                None => CbTarget::Thread(None),
                Some(h) if h.kind == VpiKind::Thread && reason == CB_END_OF_THREAD => {
                    CbTarget::Thread(Some(h.signal_id))
                }
                Some(_) if reason == CB_END_OF_THREAD => {
                    return Err("obj must be a thread, or NULL for every thread".into());
                }
                Some(_) => return Err("obj must be NULL: it reports every new thread".into()),
            };
            entry.time_type = callback_event_time_type(time)?;
        }
        r if is_assert_sys(r) => {
            entry.time_type = match time.map(|t| t.type_) {
                Some(vpi::SCALED_REAL_TIME) => vpi::SCALED_REAL_TIME,
                _ => vpi::SIM_TIME,
            };
        }
        CB_END_OF_COMPILE
        | CB_START_OF_SIMULATION
        | CB_END_OF_SIMULATION
        | CB_ERROR
        | CB_PLI_ERROR
        | CB_TCHK_VIOLATION
        | CB_SIGNAL
        | CB_UNRESOLVED_SYSTF
        | CB_ENTER_INTERACTIVE
        | CB_EXIT_INTERACTIVE
        | CB_INTERACTIVE_SCOPE_CHANGE
        | CB_START_OF_RESET
        | CB_END_OF_RESET
        | CB_START_OF_SAVE
        | CB_END_OF_SAVE
        | CB_START_OF_RESTART
        | CB_END_OF_RESTART => {
            entry.time_type = match time.map(|t| t.type_) {
                Some(vpi::SCALED_REAL_TIME) => vpi::SCALED_REAL_TIME,
                _ => vpi::SIM_TIME,
            };
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Register a callback (§38.36). Returns a callback handle, or NULL (with a
/// `vpi_chk_error` diagnostic) when the request cannot be honoured.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vpi_register_cb(cb_p: *mut s_cb_data) -> *mut c_void {
    let fail = |msg: String| -> *mut c_void {
        vpi_error(
            vpi::ERROR,
            format!("vpi_register_cb: {} (not registered)", msg),
        );
        std::ptr::null_mut()
    };
    if cb_p.is_null() {
        return fail("NULL cb_data_p".into());
    }
    let d = unsafe { &*cb_p };
    let reason = d.reason;
    if d.cb_rtn.is_null() {
        return fail(format!("reason {}: cb_rtn is NULL", reason));
    }
    let reg_time = unsafe { s_vpi_time::read_request(d.time) };
    let reg_value_format = if d.value.is_null() {
        None
    } else {
        Some(unsafe { (*d.value).format })
    };
    let obj_h = vpi_lookup(d.obj);

    let mut e = VpiCbEntry {
        reason,
        rtn: d.cb_rtn as usize,
        user_data: d.user_data as usize,
        obj: d.obj as usize,
        reg_time,
        reg_value_format,
        reg_index: d.index,
        time_type: vpi::SIM_TIME,
        value_format: vpi::SUPPRESS_VAL,
        ticks_per_unit: 1.0,
        due: 0,
        target: CbTarget::None,
        live: true,
        one_shot: is_one_shot(reason),
        internal: false,
        handle: 0,
        registration: None,
    };
    let queue_registration = |worker: &VpiWorkerContext, now, phase| {
        let mut entry = e.clone();
        let module = obj_h
            .as_deref()
            .filter(|h| h.kind == VpiKind::Module)
            .map(|h| h.def_name.as_str());
        entry.ticks_per_unit = worker.metadata.ticks_per_unit(module);
        let prepared = prepare_callback(&mut entry, obj_h.as_deref(), now, phase);
        if matches!(prepared, Ok(false)) {
            return None;
        }
        Some(prepared.and_then(|_| {
            let id = worker.cb_requests.next_id();
            let raw = callback_handle(worker.owner, id, &mut entry)?;
            worker
                .cb_requests
                .push(VpiCbRequest::Register(id, Box::new(entry)));
            Ok(raw)
        }))
    };
    let result =
        try_vpi_worker_state(|worker| queue_registration(worker, worker.metadata.tick(), None))
            .flatten()
            .or_else(|| {
                timed_set_of(reason)?;
                try_vpi_worker_phase(|worker| {
                    let now = worker.metadata.tick();
                    let phase = CallbackSlotPhase {
                        started: worker.metadata.slot_started(now),
                        read_only: worker.metadata.read_only(),
                    };
                    queue_registration(worker, now, Some(phase))
                })
                .flatten()
            });
    if let Some(result) = result {
        return result.unwrap_or_else(|msg| fail(format!("reason {}: {}", reason, msg)));
    }

    let r = try_active_sim("vpi_register_cb", |sim| -> Result<*mut c_void, String> {
        e.ticks_per_unit = ticks_per_unit_of(sim, d.obj);
        let phase = CallbackSlotPhase {
            started: sim.vpi_slot_started == sim.time,
            read_only: sim.vpi_cb.in_ro,
        };
        if !prepare_callback(&mut e, obj_h.as_deref(), sim.time, Some(phase))? {
            match reason {
                CB_VALUE_CHANGE => {
                    let h = obj_h.as_deref().ok_or("cbValueChange needs an obj")?;
                    e.target = vpi_watch_target(sim, h)?;
                    e.time_type = callback_event_time_type(reg_time)?;
                    // A NULL value struct reads as vpiIntVal (compatibility).
                    let fmt = reg_value_format.unwrap_or(vpi::INT_VAL);
                    if !value_format_supported(fmt) {
                        return Err(format!("value->format {} is not supported", fmt));
                    }
                    e.value_format = fmt;
                }
                CB_STMT => {
                    let h = obj_h
                        .as_deref()
                        .ok_or("cbStmt needs a statement or module obj")?;
                    e.target = if h.kind != VpiKind::Module {
                        vpi_stmts::stmt_target(sim, h)
                            .map(CbTarget::Stmt)
                            .ok_or("cbStmt needs a statement or module obj")?
                    } else if h.inst_idx < 0 {
                        CbTarget::Scope(String::new())
                    } else {
                        CbTarget::Scope(
                            sim.module
                                .instances
                                .get(h.inst_idx as usize)
                                .map(|i| i.path.to_string())
                                .unwrap_or_default(),
                        )
                    };
                    e.time_type = callback_event_time_type(reg_time)?;
                }
                CB_DISABLE => {
                    let h = obj_h.as_deref().ok_or("cbDisable needs an obj")?;
                    e.target = match h.kind {
                        // The call's enclosing named blocks and subroutines, in
                        // the process that made it.
                        VpiKind::SysTfCall => {
                            // The process's own (flattened) outermost label is
                            // kept apart from `m_scope_stack`.
                            let pid = sim.current_pid;
                            let mut names: Vec<String> =
                                sim.m_scope_stack.iter().map(|s| scope_leaf(s)).collect();
                            if let Some(l) = sim.process_m_label.get(&pid) {
                                names.push(scope_leaf(l));
                            }
                            CbTarget::Disable {
                                pid: Some(pid),
                                names,
                            }
                        }
                        VpiKind::Signal
                        | VpiKind::Port
                        | VpiKind::Slice
                        | VpiKind::Memory
                        | VpiKind::Module
                        | VpiKind::Iterator
                        | VpiKind::Constant
                        | VpiKind::Callback => {
                            return Err(
                                "cbDisable needs a $systf call, named block or subroutine obj".into(),
                            );
                        }
                        #[allow(unreachable_patterns)]
                        _ => CbTarget::Disable {
                            pid: None,
                            names: vec![scope_leaf(&h.full_name)],
                        },
                    };
                    e.time_type = callback_event_time_type(reg_time)?;
                }
                other => {
                    return Err(format!("reason {} is not supported", other));
                }
            }
        }
        let id = sim.vpi_cb.worker_requests.next_id();
        let raw = callback_handle(sim.vpi_model_id, id, &mut e)?;
        sim.vpi_cb_insert(id, e);
        Ok(raw)
    });
    match r {
        Some(Ok(handle)) => handle,
        Some(Err(msg)) => fail(format!("reason {}: {}", reason, msg)),
        None => std::ptr::null_mut(),
    }
}

fn callback_handle(owner: u64, id: u64, entry: &mut VpiCbEntry) -> Result<*mut c_void, String> {
    let registration = Arc::new(VpiCbRegistration::new(owner, entry));
    let mut h = VpiHandle::signal(id as usize, VPI_CALLBACK, "", "");
    h.kind = VpiKind::Callback;
    h.callback = Some(Arc::clone(&registration));
    let raw = if entry.one_shot {
        h.into_raw_one_shot()
    } else {
        h.into_raw()
    };
    if raw.is_null() {
        return Err("could not allocate a callback handle".into());
    }
    entry.registration = Some(registration);
    if entry.one_shot {
        entry.handle = raw.addr();
    }
    Ok(raw)
}

/// Fill `cb_data_p` with the data `cb_obj` was registered with (§38.5).
/// `time` and `value` point at caller-thread scratch (NULL when none was
/// registered), valid until the next call. Returns 1, or 0 for a handle
/// that is not a registered callback — including a one-shot that has fired.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vpi_get_cb_info(cb_obj: *mut c_void, cb_data_p: *mut s_cb_data) -> c_int {
    if cb_data_p.is_null() {
        vpi_error(vpi::ERROR, "vpi_get_cb_info: NULL cb_data_p".into());
        return 0;
    }
    let Some(handle) = vpi_lookup(cb_obj).filter(|h| h.kind == VpiKind::Callback) else {
        vpi_error(vpi::ERROR, "vpi_get_cb_info: not a callback handle".into());
        return 0;
    };
    let registration = handle.callback.as_deref().filter(|registration| {
        with_vpi_worker_state(
            "vpi_get_cb_info",
            |worker| registration.owner == worker.owner && registration.active(),
            |sim| registration.owner == sim.vpi_model_id && registration.active(),
        ) == Some(true)
    });
    let Some(e) = registration else {
        vpi_error(
            vpi::ERROR,
            "vpi_get_cb_info: the callback is no longer registered".into(),
        );
        return 0;
    };
    let time = match e.time {
        Some(t) => CB_INFO_TIME.with(|c| {
            *c.borrow_mut() = t;
            c.as_ptr()
        }),
        None => std::ptr::null_mut(),
    };
    let value = match e.value_format {
        Some(f) => CB_INFO_VALUE.with(|c| {
            let mut v = c.borrow_mut();
            v.format = f;
            v.value = s_vpi_value_union { integer: 0 };
            drop(v);
            c.as_ptr()
        }),
        None => std::ptr::null_mut(),
    };
    unsafe {
        cb_data_p.write(s_cb_data {
            reason: e.reason,
            cb_rtn: e.rtn as *mut c_void,
            obj: e.obj as *mut c_void,
            time,
            value,
            index: e.index,
            user_data: e.user_data as *mut c_void,
        });
    }
    1
}

/// Remove a callback and free its handle (§38.35). Works from inside any
/// callback routine, including the callback's own. Removing a one-shot that
/// has already fired does nothing, as its handle is already released. Returns
/// 1, or 0 when `cb_obj` is not a callback handle.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_remove_cb(cb_obj: *mut c_void) -> c_int {
    let Some(handle) = vpi_lookup(cb_obj).filter(|h| h.kind == VpiKind::Callback) else {
        if is_one_shot_id(cb_obj) {
            return 1;
        }
        vpi_error(vpi::ERROR, "vpi_remove_cb: not a callback handle".into());
        return 0;
    };
    let id = handle.signal_id as u64;
    if let Some(registration) = &handle.callback {
        let result = with_vpi_worker_state(
            "vpi_remove_cb",
            |worker| {
                if registration.owner != worker.owner {
                    return false;
                }
                if registration.retire() {
                    worker.cb_requests.push(VpiCbRequest::Remove(id));
                }
                true
            },
            |sim| {
                if registration.owner != sim.vpi_model_id {
                    return false;
                }
                registration.retire();
                sim.vpi_cb_delete(id);
                true
            },
        );
        match result {
            Some(true) => {}
            Some(false) => {
                vpi_error(
                    vpi::ERROR,
                    "vpi_remove_cb: callback belongs to another simulation".into(),
                );
                return 0;
            }
            None => return 0,
        }
    } else if id & vpi_assert::CB_ID_BASE != 0
        && has_active_sim()
        && try_active_sim("vpi_remove_cb", |sim| sim.vpi_assert_remove_cb(id)).is_none()
    {
        return 0;
    }
    vpi_free_object(cb_obj);
    1
}

/// Backend for `vpi_control` (§38.14), which is C-variadic and so lives in
/// `src/vpi_printf_shim.c`. `arg` is the `$stop`/`$finish` diagnostic level,
/// `handle` the vpiSetInteractiveScope scope.
///
/// vpiStop and vpiFinish end the run once the calling routine returns;
/// vpiStop also counts as entering interactive mode (cbEnterInteractive).
/// vpiSetInteractiveScope accepts a module and reports the change through
/// cbInteractiveScopeChange. vpiReset is refused: xezim cannot rewind a
/// simulation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_vpi_control(operation: c_int, _arg: c_int, handle: *mut c_void) -> c_int {
    match operation {
        vpi::STOP | vpi::FINISH => try_active_sim("vpi_control", |sim| {
            sim.flush_file_writes();
            sim.finished = true;
            if operation == vpi::STOP {
                sim.saw_stop = true;
                sim.vpi_note_stop();
            }
            1
        })
        .unwrap_or(0),
        vpi::RESET => {
            vpi_error(
                vpi::ERROR,
                "vpi_control(vpiReset): xezim cannot reset a running simulation".into(),
            );
            0
        }
        SET_INTERACTIVE_SCOPE => {
            let ok = vpi_lookup(handle).is_some_and(|h| h.kind == VpiKind::Module);
            if !ok {
                vpi_error(
                    vpi::ERROR,
                    "vpi_control(vpiSetInteractiveScope): the argument is not a scope handle"
                        .into(),
                );
                return 0;
            }
            try_active_sim("vpi_control", |sim| {
                sim.vpi_fire_action(
                    CB_INTERACTIVE_SCOPE_CHANGE,
                    &Fire {
                        obj: handle,
                        ..Fire::NONE
                    },
                );
                1
            })
            .unwrap_or(0)
        }
        other => {
            vpi_error(
                vpi::ERROR,
                format!("vpi_control: operation {} not supported", other),
            );
            0
        }
    }
}

#[cfg(test)]
mod pending_one_shot_tests {
    use super::*;

    #[test]
    fn a_pending_callback_handle_is_released_with_its_simulator() {
        unsafe extern "C" fn callback(_: *mut s_cb_data) -> c_int { 0 }

        let handle = {
            let mut sim = crate::simulate("module top; endmodule", 0).expect("elaborate");
            let _active = ActiveSimGuard::enter(&mut sim as *mut Simulator);
            let mut time = s_vpi_time { type_: vpi::SIM_TIME, low: 100, high: 0, real: 0.0 };
            let mut registration = s_cb_data {
                reason: CB_AFTER_DELAY,
                cb_rtn: callback as *const () as *mut c_void,
                obj: std::ptr::null_mut(),
                time: &mut time,
                value: std::ptr::null_mut(),
                index: 0,
                user_data: std::ptr::null_mut(),
            };
            let handle = unsafe { vpi_register_cb(&mut registration) };
            assert!(vpi_lookup(handle).is_some());
            handle
        };
        assert!(vpi_lookup(handle).is_none());
        assert_eq!(vpi_free_object(handle), 1);
    }
}
