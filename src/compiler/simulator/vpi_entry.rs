//! VPI and DPI C entry points: constants, handles, iteration, values, scopes, time and
//! multichannel descriptors.

use super::vpi_put_queue::{VpiPutQueue, VpiScheduledEvent};
use super::*;
use std::sync::atomic::AtomicPtr;

// ============================================================================
// VPI (Verification Procedural Interface) Support
// ============================================================================

// VPI constants. Every value is the one IEEE 1800-2017 Annex K assigns
// it, and matches `include/vpi_user.h` symbol for symbol. These are not
// free parameters: a C file compiled against a vendor `vpi_user.h` and
// linked to xezim agrees with the numbers below or it silently takes the
// wrong branch.
pub(super) mod vpi {
    use libc::c_int;

    // Value formats (Table 38-44).
    pub const BIN_STR_VAL: c_int = 1;
    pub const OCT_STR_VAL: c_int = 2;
    pub const DEC_STR_VAL: c_int = 3;
    pub const HEX_STR_VAL: c_int = 4;
    pub const SCALAR_VAL: c_int = 5;
    pub const INT_VAL: c_int = 6;
    pub const REAL_VAL: c_int = 7;
    pub const STRING_VAL: c_int = 8;
    pub const VECTOR_VAL: c_int = 9;
    pub const TIME_VAL: c_int = 11;
    pub const OBJ_TYPE_VAL: c_int = 12;
    /// Set into `value_p->format` when a value cannot be supplied
    /// (§38.16). This is the only failure channel `vpi_get_value` has.
    pub const SUPPRESS_VAL: c_int = 13;

    // vpiScalarVal codes.
    pub const SCALAR_0: c_int = 0;
    pub const SCALAR_1: c_int = 1;
    pub const SCALAR_Z: c_int = 2;
    pub const SCALAR_X: c_int = 3;

    // vpi_put_value flags.
    pub const INERTIAL_DELAY: c_int = 2;
    pub const TRANSPORT_DELAY: c_int = 3;
    pub const PURE_TRANSPORT_DELAY: c_int = 4;
    pub const FORCE_FLAG: c_int = 5;
    pub const RELEASE_FLAG: c_int = 6;
    pub const CANCEL_EVENT: c_int = 7;
    pub const RETURN_EVENT: c_int = 0x1000;

    // vpi_get properties.
    pub const DEF_NET_TYPE: c_int = 13;
    pub const UNDEFINED: c_int = -1;
    pub const TYPE: c_int = 1;
    pub const NAME: c_int = 2;
    pub const FULL_NAME: c_int = 3;
    pub const SIZE: c_int = 4;
    /// §38.35 Table 38-4: simulation time unit / precision as a base-10
    /// exponent of seconds. Both are GLOBAL properties — the standard permits
    /// (and cocotb uses) a NULL object handle to ask for the simulation-wide
    /// value.
    pub const TIME_UNIT: c_int = 11;
    pub const TIME_PRECISION: c_int = 12;
    pub const DEF_NAME: c_int = 9;
    pub const CELL: c_int = 51;
    pub const CONFIG: c_int = 52;
    pub const LIBRARY: c_int = 58;
    pub const SCALAR: c_int = 17;
    pub const VECTOR: c_int = 18;
    pub const SIGNED: c_int = 65;
    pub const DIRECTION: c_int = 20;
    pub const SCHEDULED: c_int = 46;
    pub const SCHED_EVENT: c_int = 53;
    pub const INPUT: c_int = 1;
    pub const OUTPUT: c_int = 2;
    pub const INOUT: c_int = 3;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const MIXED_IO: c_int = 4;
    pub const NO_DIRECTION: c_int = 5;

    // vpi_control operations.
    pub const STOP: c_int = 66;
    pub const FINISH: c_int = 67;
    pub const RESET: c_int = 68;

    // vpi_chk_error levels and states.
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const NOTICE: c_int = 1;
    pub const WARNING: c_int = 2;
    pub const ERROR: c_int = 3;
    pub const RUN_STATE: c_int = 3;

    // System-function return kinds (`s_vpi_systf_data.sysfunctype`).
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const INT_FUNC: c_int = 1;
    pub const REAL_FUNC: c_int = 2;
    pub const TIME_FUNC: c_int = 3;
    pub const SIZED_FUNC: c_int = 4;
    pub const SIZED_SIGNED_FUNC: c_int = 5;

    // Object types returned by vpi_get(vpiType), and traversal relations.
    pub const CONSTANT: c_int = 7;
    pub const ITERATOR: c_int = 27;
    pub const FUNC_TYPE: c_int = 44;
    pub const SYS_FUNC_CALL: c_int = 56;
    pub const SYS_TASK_CALL: c_int = 57;
    pub const SYS_TF_CALL: c_int = 85;
    pub const ARGUMENT: c_int = 89;
    pub const MEMORY: c_int = 29;
    pub const MODULE: c_int = 32;
    /// The generic "instance" class (module/program/interface/package). It is
    /// a SystemVerilog extension, so it lives in `sv_vpi_user.h` at 745 — NOT
    /// in `vpi_user.h`. cocotb asks for this, not vpiModule, when discovering
    /// the design root.
    pub const INSTANCE: c_int = 745;
    pub const PARAMETER: c_int = 41;
    pub const PART_SELECT: c_int = 42;
    pub const SCOPE: c_int = 84;
    pub const INTERNAL_SCOPE: c_int = 92;
    pub const VARIABLES: c_int = 100;
    pub const INTEGER_VAR: c_int = 25;
    pub const NET: c_int = 36;
    pub const PORT: c_int = 44;
    pub const PORT_BIT: c_int = 45;
    pub const REAL_VAR: c_int = 47;
    /// Also `vpiLogicVar` — the standard aliases them.
    pub const REG: c_int = 48;
    pub const TIME_VAR: c_int = 63;
    pub const LONG_INT_VAR: c_int = 610;
    pub const SHORT_INT_VAR: c_int = 611;
    pub const INT_VAR: c_int = 612;
    pub const SHORT_REAL_VAR: c_int = 613;
    pub const BYTE_VAR: c_int = 614;
    pub const STRING_VAR: c_int = 616;
    pub const ENUM_VAR: c_int = 617;
    pub const STRUCT_VAR: c_int = 618;
    pub const UNION_VAR: c_int = 619;
    pub const BIT_VAR: c_int = 620;

    // Time types.
    pub const SCALED_REAL_TIME: c_int = 1;
    pub const SIM_TIME: c_int = 2;
    pub const SUPPRESS_TIME: c_int = 3;

    // s_vpi_systf_data.type
    pub const SYS_TASK: c_int = 1;
    pub const SYS_FUNC: c_int = 2;

    // Callback reasons (Table 38-49).
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_VALUE_CHANGE: c_int = 1;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_NEXT_SIM_TIME: c_int = 8;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_START_OF_SIMULATION: c_int = 11;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_END_OF_SIMULATION: c_int = 12;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_READ_WRITE_SYNCH: c_int = 6;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_READ_ONLY_SYNCH: c_int = 7;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_AFTER_DELAY: c_int = 9;
    #[allow(dead_code)] // Reserved VPI ABI value; retained alongside supported values.
    pub const CB_START_OF_RESET: c_int = 19;
}

// VPI types matching vpi_user.h. `aval`/`bval` are PLI_INT32 (signed) in
// the standard header, so mirror that exactly — the bit patterns are what
// matter, but the sizes must agree.
//
// Per-bit encoding (§38.10.1):
//     aval bval   value
//       0    0      0
//       1    0      1
//       0    1      Z
//       1    1      X
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct s_vpi_vecval {
    pub(super) aval: i32,
    pub(super) bval: i32,
}

#[repr(C)]
pub(super) union s_vpi_value_union {
    pub(super) str: *mut libc::c_char,
    pub(super) scalar: libc::c_int,
    pub(super) integer: libc::c_int,
    pub(super) real: libc::c_double,
    pub(super) time: *mut s_vpi_time,
    pub(super) vector: *mut s_vpi_vecval,
    pub(super) misc: *mut libc::c_char,
}

#[repr(C)]
pub struct s_vpi_value {
    pub(super) format: libc::c_int,
    pub(super) value: s_vpi_value_union,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct s_vpi_time {
    pub(super) type_: libc::c_int,
    pub(super) high: u32,
    pub(super) low: u32,
    pub(super) real: libc::c_double,
}

impl s_vpi_time {
    /// Snapshot a C request whose inactive fields need not be initialized.
    ///
    /// # Safety
    /// A non-null pointer must have an initialized type and active payload.
    pub(super) unsafe fn read_request(ptr: *const Self) -> Option<Self> {
        if ptr.is_null() {
            return None;
        }
        let type_ = unsafe { std::ptr::addr_of!((*ptr).type_).read_unaligned() };
        Some(unsafe { Self::read_payload(ptr, type_) })
    }

    /// Delay arrays supply the type separately from each slot.
    ///
    /// # Safety
    /// The pointer must be readable for the fields selected by `type_`.
    pub(super) unsafe fn read_payload(ptr: *const Self, type_: libc::c_int) -> Self {
        let mut time = Self { type_, high: 0, low: 0, real: 0.0 };
        match type_ {
            vpi::SIM_TIME => unsafe {
                time.high = std::ptr::addr_of!((*ptr).high).read_unaligned();
                time.low = std::ptr::addr_of!((*ptr).low).read_unaligned();
            },
            vpi::SCALED_REAL_TIME => unsafe {
                time.real = std::ptr::addr_of!((*ptr).real).read_unaligned();
            },
            _ => {}
        }
        time
    }
}

// Scratch storage handed back to C by `vpi_get_value` for the formats
// whose value is a pointer (vectors, strings, time). IEEE 1800-2017
// §38.16 lets the simulator own this memory and only guarantees it
// until the next `vpi_get_value` call, which is exactly what these
// give: each call overwrites the previous contents.
thread_local! {
    pub(super) static VPI_VEC_SCRATCH: std::cell::RefCell<Vec<s_vpi_vecval>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static VPI_STR_SCRATCH: std::cell::RefCell<Vec<u8>> =
        const { std::cell::RefCell::new(Vec::new()) };
    // vpi_get_str() rotates through a pool rather than reusing one buffer.
    // `vpi_printf("%s %s", vpi_get_str(vpiName, h), vpi_get_str(vpiDefName, h))`
    // is idiomatic VPI: both pointers are live at once, and C leaves the
    // argument evaluation order unspecified. A single shared buffer makes
    // both strings read as whichever call happened to run last.
    pub(super) static VPI_STR2_SCRATCH: std::cell::RefCell<(usize, Vec<Vec<u8>>)> =
        std::cell::RefCell::new((0, vec![Vec::new(); 8]));
    pub(super) static VPI_TIME_SCRATCH: std::cell::RefCell<s_vpi_time> =
        const { std::cell::RefCell::new(s_vpi_time { type_: 2, high: 0, low: 0, real: 0.0 }) };
}

/// `Value` bit code (0=0, 1=1, 2=X, 3=Z) -> one `(aval, bval)` bit pair.
#[inline]
pub(super) fn bit_code_to_ab(code: u8) -> (u32, u32) {
    match code {
        0 => (0, 0),
        1 => (1, 0),
        2 => (1, 1), // X
        _ => (0, 1), // Z
    }
}

/// One `(aval, bval)` bit pair -> `Value` bit code.
#[inline]
pub(super) fn ab_to_bit_code(a: u32, b: u32) -> u8 {
    match (a, b) {
        (0, 0) => 0,
        (1, 0) => 1,
        (1, 1) => 2, // X
        _ => 3,      // Z
    }
}

/// Render a `Value` into `s_vpi_vecval` words, preserving X and Z.
pub(super) fn value_to_vecval(v: &Value, out: &mut Vec<s_vpi_vecval>) {
    let w = v.width.max(1) as usize;
    let words = w.div_ceil(32);
    out.clear();
    out.resize(words, s_vpi_vecval { aval: 0, bval: 0 });
    let mut aval = vec![0u32; words];
    let mut bval = vec![0u32; words];
    for i in 0..w {
        let (a, b) = bit_code_to_ab(v.get_bit_code(i));
        if a != 0 {
            aval[i / 32] |= 1u32 << (i % 32);
        }
        if b != 0 {
            bval[i / 32] |= 1u32 << (i % 32);
        }
    }
    for i in 0..words {
        out[i] = s_vpi_vecval {
            aval: aval[i] as i32,
            bval: bval[i] as i32,
        };
    }
}

/// Build a `Value` of `width` bits from `s_vpi_vecval` words, preserving
/// X and Z. Words beyond the slice read as zero.
pub(super) fn vecval_to_value(vec: &[s_vpi_vecval], width: u32, is_signed: bool) -> Value {
    let mut v = Value::zero(width);
    for i in 0..width as usize {
        let w = i / 32;
        if w >= vec.len() {
            break;
        }
        let a = (vec[w].aval as u32 >> (i % 32)) & 1;
        let b = (vec[w].bval as u32 >> (i % 32)) & 1;
        v.set_bit_code(i, ab_to_bit_code(a, b));
    }
    v.is_signed = is_signed;
    v
}

/// Radix string with 4-state digits, `bits_per_digit` of 1, 3 or 4.
/// A digit is `z` when every bit in it is Z, otherwise `x` when any bit
/// is unknown — the Verilog display rule.
/// Inverse of [`vpi_radix_string`]: decode a `vpi*StrVal` payload into a
/// `w`-bit `Value`.
///
/// `x`/`z` (and `?`, which the LRM accepts for z) cover a WHOLE digit, so one
/// `x` in a hex string is four x bits. Digits are read LSB-first from the right;
/// a string shorter than the signal left-extends with 0, longer is truncated.
/// Underscores and surrounding whitespace are ignored (§38.16).
pub(super) fn vpi_value_from_radix_str(s: &str, bits_per_digit: u32, w: u32) -> Value {
    let mut v = Value::zero(w);
    let mut bit: u32 = 0;
    for ch in s.chars().rev() {
        if bit >= w {
            break;
        }
        if ch == '_' || ch.is_whitespace() {
            continue;
        }
        let lc = ch.to_ascii_lowercase();
        let per_bit_code = match lc {
            'x' => Some(2u8),
            'z' | '?' => Some(3u8),
            _ => None,
        };
        match per_bit_code {
            Some(code) => {
                for k in 0..bits_per_digit {
                    if bit + k < w {
                        v.set_bit_code((bit + k) as usize, code);
                    }
                }
            }
            None => {
                // An unparsable digit is not silently a zero — leave the run
                // as x so a malformed payload is visible rather than wrong.
                let d = lc.to_digit(1u32 << bits_per_digit);
                for k in 0..bits_per_digit {
                    if bit + k >= w {
                        break;
                    }
                    let code = match d {
                        Some(dv) => ((dv >> k) & 1) as u8,
                        None => 2u8,
                    };
                    v.set_bit_code((bit + k) as usize, code);
                }
            }
        }
        bit += bits_per_digit;
    }
    v
}

pub(super) fn vpi_radix_string(v: &Value, bits_per_digit: usize) -> String {
    let w = v.width.max(1) as usize;
    let ndigits = w.div_ceil(bits_per_digit);
    let mut s = String::with_capacity(ndigits);
    for d in (0..ndigits).rev() {
        let mut digit = 0u32;
        let (mut xs, mut zs, mut n) = (0usize, 0usize, 0usize);
        for b in 0..bits_per_digit {
            let idx = d * bits_per_digit + b;
            if idx >= w {
                continue;
            }
            n += 1;
            match v.get_bit_code(idx) {
                1 => digit |= 1 << b,
                2 => xs += 1,
                3 => zs += 1,
                _ => {}
            }
        }
        if n > 0 && zs == n {
            s.push('z');
        } else if xs + zs > 0 {
            s.push('x');
        } else {
            s.push(char::from_digit(digit, 1u32 << bits_per_digit).unwrap_or('0'));
        }
    }
    if s.is_empty() {
        s.push('0');
    }
    s
}

// Thread-local pointer and reentrancy tracking for the current simulator
// instance. Installed around foreign calls via `ActiveSimGuard` /
// `CallbackContext`, so VPI C callbacks and DPI imports can access it.
thread_local! {
    pub(super) static ACTIVE_SIMULATOR: std::cell::Cell<*mut Simulator> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    /// True while a VPI/DPI entrypoint (`try_active_sim`) holds an active
    /// `&mut Simulator` derived from `ACTIVE_SIMULATOR`. Guards against
    /// overlapping sibling `&mut Simulator` borrows.
    pub(super) static ACTIVE_SIM_BORROWED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set through nested C callbacks entered by a VPI borrower on a worker.
    static ACTIVE_SIM_FOREIGN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Current DPI scope set by `svSetScope` and read by `svGetScope`.
    /// An opaque ID in the active simulator, or null if no scope is active.
    pub(super) static ACTIVE_SCOPE: std::cell::Cell<*mut libc::c_void> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// Disjoint monotonic ID sequences keep expired one-shot callbacks
/// recognizable without retaining a record for each completed callback.
static NEXT_VPI_HANDLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
static NEXT_ONE_SHOT_HANDLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
const ONE_SHOT_ID: usize = 1;

pub(super) fn is_one_shot_id(handle: *mut libc::c_void) -> bool {
    let id = handle.addr();
    id & ONE_SHOT_ID != 0
        && (1..NEXT_ONE_SHOT_HANDLE.load(std::sync::atomic::Ordering::Relaxed))
            .contains(&(id >> 1))
}

/// The C ABI carries opaque IDs. Keeping an owned reference from lookup
/// through use makes removal independent of any in-flight readers.
fn live_vpi_handles() -> &'static Mutex<HashMap<usize, Arc<VpiHandle>>> {
    static LIVE_VPI_HANDLES: OnceLock<Mutex<HashMap<usize, Arc<VpiHandle>>>> = OnceLock::new();
    LIVE_VPI_HANDLES.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Immediate notifications belong to the active invocation, never to
/// a subsequently moved or returned simulator.
pub(super) fn vpi_is_active(sim: &Simulator) -> bool {
    ACTIVE_SIMULATOR.with(|active| std::ptr::eq(active.get().cast_const(), sim))
}

/// Restore the calling simulation and borrow state after a nested foreign routine.
pub(super) struct ActiveSimGuard {
    prev_sim: *mut Simulator,
    prev_borrowed: bool,
}

impl ActiveSimGuard {
    pub(super) fn enter(simulator: *mut Simulator) -> Self {
        let prev_sim = ACTIVE_SIMULATOR.with(|cell| cell.replace(simulator));
        let prev_borrowed = ACTIVE_SIM_BORROWED.with(|b| b.replace(false));
        Self {
            prev_sim,
            prev_borrowed,
        }
    }
}

impl Drop for ActiveSimGuard {
    fn drop(&mut self) {
        ACTIVE_SIMULATOR.with(|cell| cell.set(self.prev_sim));
        ACTIVE_SIM_BORROWED.with(|b| b.set(self.prev_borrowed));
    }
}

/// RAII guard marking `ACTIVE_SIM_BORROWED` while `try_active_sim` holds a
/// live `&mut Simulator`.
struct SimBorrowGuard {
    previous_foreign: bool,
}

impl SimBorrowGuard {
    fn enter(foreign: bool) -> Self {
        ACTIVE_SIM_BORROWED.with(|b| b.set(true));
        let previous_foreign = ACTIVE_SIM_FOREIGN.with(|b| b.replace(foreign || b.get()));
        Self { previous_foreign }
    }
}

impl Drop for SimBorrowGuard {
    fn drop(&mut self) {
        ACTIVE_SIM_BORROWED.with(|b| b.set(false));
        ACTIVE_SIM_FOREIGN.with(|b| b.set(self.previous_foreign));
    }
}

/// A simulator whose thread is inside a foreign VPI routine. Until the routine
/// returns, other threads it started or waits for (a cocotb `bridge`, say) may
/// call VPI too: `ACTIVE_SIMULATOR` is empty on those, so they find the
/// simulator here.
struct Loan {
    id: u64,
    sim: usize,
    pointer: AtomicPtr<Simulator>,
    systf: Option<Arc<VpiSystfFrame>>,
    worker: VpiWorkerContext,
    /// The thread that holds a `&mut Simulator` under this loan, if any.
    user: Option<std::thread::ThreadId>,
}

impl Loan {
    fn simulator(&self) -> *mut Simulator {
        self.pointer.load(Ordering::Relaxed)
    }
}

/// The loans of every simulator in the process, innermost last.
static LOANS: Mutex<Vec<Loan>> = Mutex::new(Vec::new());
static LOAN_FREED: std::sync::Condvar = std::sync::Condvar::new();
// Read and update with the registry locked.
static PHASE_WAITERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn loans() -> std::sync::MutexGuard<'static, Vec<Loan>> {
    LOANS.lock().unwrap_or_else(|e| e.into_inner())
}

fn wait_for_loan(
    held: std::sync::MutexGuard<'static, Vec<Loan>>,
) -> std::sync::MutexGuard<'static, Vec<Loan>> {
    LOAN_FREED.wait(held).unwrap_or_else(|e| e.into_inner())
}

/// Lends the simulator for the duration of a call of a foreign VPI routine.
/// Dropping it waits for another thread's access to end, so the simulator
/// never runs while one is in progress.
pub(super) struct SimLoan(u64);

pub(super) struct VpiWorkerContext {
    systfs: Arc<Mutex<vpi_api::VpiSystfState>>,
    pub(super) metadata: Arc<vpi_worker_metadata::VpiWorkerMetadata>,
    argc: libc::c_int,
    // This is the C argv table, which stays valid until set_args replaces it.
    // Workers only return its address to C. They never dereference it in Rust.
    argv: std::sync::atomic::AtomicPtr<*mut libc::c_char>,
    pub(super) owner: u64,
    puts: VpiPutQueue,
    pub(super) cb_requests: Arc<vpi_cb::VpiCbRequests>,
}

impl Simulator {
    pub(super) fn vpi_worker_context(&mut self) -> VpiWorkerContext {
        if self.vpi_worker_metadata.is_none() {
            self.vpi_worker_metadata =
                Some(Arc::new(vpi_worker_metadata::VpiWorkerMetadata::new(self)));
        }
        let (argc, argv) = self.vpi_arg_table();
        let metadata = self.vpi_worker_metadata.as_ref().unwrap();
        // An embedding may set the public time field between runs.
        metadata.set_tick(self.time);
        metadata.set_started_slot(self.vpi_slot_started);
        metadata.set_read_only(self.vpi_in_read_only());
        VpiWorkerContext {
            systfs: Arc::clone(&self.vpi_systfs),
            metadata: Arc::clone(metadata),
            argc,
            argv: std::sync::atomic::AtomicPtr::new(argv),
            owner: self.vpi_model_id,
            puts: self.vpi_puts.clone(),
            cb_requests: Arc::clone(&self.vpi_cb.worker_requests),
        }
    }

    fn vpi_arg_table(&mut self) -> (libc::c_int, *mut *mut libc::c_char) {
        let argv = if self.vpi_argv.is_empty() {
            std::ptr::null_mut()
        } else {
            self.vpi_argv.as_mut_ptr()
        };
        (self.vpi_argv.len() as libc::c_int, argv)
    }
}

impl SimLoan {
    /// # Safety
    /// The simulator must remain at this address until the loan is dropped.
    /// While C is running, simulator access must go through `LoanUse` or
    /// through the typed worker accessors protected by the loan registry.
    pub(super) unsafe fn new(simulator: *mut Simulator, worker: VpiWorkerContext) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let systf = ACTIVE_SYSTF.with(|frame| frame.borrow().clone());
        let mut held = loans();
        let systf = systf.or_else(|| {
            held.iter()
                .rfind(|loan| loan.sim == simulator.addr())
                .and_then(|loan| loan.systf.clone())
        });
        held.push(Loan {
            id,
            sim: simulator.addr(),
            pointer: AtomicPtr::new(simulator),
            systf,
            worker,
            user: None,
        });
        // A nested C callback can park a simulator whose outer invocation
        // is still executing a Rust VPI or DPI operation.
        if PHASE_WAITERS.load(Ordering::Relaxed) != 0 {
            LOAN_FREED.notify_all();
        }
        Self(id)
    }
}

impl Drop for SimLoan {
    fn drop(&mut self) {
        let me = std::thread::current().id();
        let mut held = loans();
        while let Some(k) = held.iter().rposition(|l| l.id == self.0) {
            let sim = held[k].sim;
            let other_using_sim = held
                .iter()
                .any(|l| l.sim == sim && l.user.is_some_and(|u| u != me));
            if held[k].user.is_none() && !other_using_sim {
                held.remove(k);
                if PHASE_WAITERS.load(Ordering::Relaxed) != 0 {
                    LOAN_FREED.notify_all();
                }
                break;
            }
            held = wait_for_loan(held);
        }
    }
}

/// Exclusive use of a lent simulator, among all threads.
struct LoanUse(u64);

impl LoanUse {
    /// For the thread that runs `simulator`. `None` when there is nothing to
    /// exclude in the innermost callback. A reentry from a nested C
    /// callback marks that callback busy even if an outer borrow is active.
    fn own(simulator: *mut Simulator) -> Option<Self> {
        let me = std::thread::current().id();
        let sim = simulator.addr();
        let mut held = loans();
        loop {
            let index = held.iter().rposition(|l| l.sim == sim)?;
            if held[index].user == Some(me) {
                return None;
            }
            if !held
                .iter()
                .any(|l| l.sim == sim && l.user.is_some_and(|u| u != me))
            {
                let loan = &mut held[index];
                loan.user = Some(me);
                return Some(Self(loan.id));
            }
            held = wait_for_loan(held);
        }
    }

    /// For a thread that runs no simulator. `None` when none is lent, or when
    /// several are, as nothing tells which one the call is meant for.
    fn other_thread() -> Option<(Self, *mut Simulator)> {
        let me = std::thread::current().id();
        let mut held = loans();
        loop {
            let sim = single_lent_sim(&held)?;
            if !held.iter().any(|l| l.sim == sim && l.user.is_some()) {
                let loan = held.last_mut()?;
                loan.user = Some(me);
                return Some((Self(loan.id), loan.simulator()));
            }
            held = wait_for_loan(held);
        }
    }
}

impl Drop for LoanUse {
    fn drop(&mut self) {
        if let Some(loan) = loans().iter_mut().rfind(|l| l.id == self.0) {
            loan.user = None;
        }
        LOAN_FREED.notify_all();
    }
}

fn single_lent_sim(loans: &[Loan]) -> Option<usize> {
    let sim = loans.last()?.sim;
    loans.iter().all(|l| l.sim == sim).then_some(sim)
}

/// Whether a VPI call of this thread reaches a simulator.
pub(super) fn has_active_sim() -> bool {
    ACTIVE_SIMULATOR.with(|cell| !cell.get().is_null()) || single_lent_sim(&loans()).is_some()
}

/// The kind of object associated with an opaque VPI handle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum VpiKind {
    /// A module port (§37.16): its own object, with `vpiDirection`; the
    /// connected signal keeps its `vpiNet`/`vpiReg` type. `signal_id` is the
    /// port's signal so value reads work through the port handle.
    Port,
    /// A whole signal in the flat signal table.
    Signal,
    /// A bit range of a signal — a packed-struct member or part-select.
    Slice,
    /// A module instance. `inst_idx == -1` is the top module.
    Module,
    /// An unpacked array. `vpi_handle_by_index` selects a word.
    Memory,
    /// The result of `vpi_iterate`, consumed by `vpi_scan`.
    Iterator,
    /// A read-only value: a `$systf` argument that is not signal-backed
    /// (a literal, or any computed expression).
    Constant,
    /// The `$systf` call currently executing. `vpi_iterate(vpiArgument, ..)`
    /// walks its arguments; `vpi_put_value` on it sets a system function's
    /// return value.
    SysTfCall,
    /// A system task or function registered with `vpi_register_systf`
    /// (`vpiUserSystf`). `name` is its `$name`.
    UserSystf,
    /// A module path (`vpiModPath`): `signal_id` is its output net, `lsb`
    /// the path's position among that net's paths.
    ModPath,
    /// A timing check (`vpiTchk`): `signal_id` indexes the simulator's
    /// timing checks.
    Tchk,
    /// An intermodule path (`vpiInterModPath`): `signal_id` is the input
    /// port's signal, `inst_idx` the output port's.
    InterModPath,
    /// A thread (`vpiThread`): `signal_id` is its process id (see
    /// `vpi_threads.rs`).
    Thread,
    /// A `vpi_register_cb` handle; `signal_id` holds the callback's id in
    /// `Simulator::vpi_cb` (see `vpi_cb.rs`).
    Callback,
    /// A delayed `vpi_put_value` event's (due tick, sequence ID).
    SchedEvent(VpiScheduledEvent),
    /// A scope of the object model that is not an instance: a package, a
    /// generate scope, a named block, a task or a function. `signal_id` is
    /// its index in the model (see `vpi_model.rs`).
    Scope,
    /// Any other object of the object model: processes, continuous
    /// assignments, primitives, ports without storage, expressions, ranges,
    /// typespecs, ... `signal_id` is its index in the model; `usize::MAX`
    /// marks a constant made on the fly (value in `value`, `vpiConstType`
    /// in `lsb`).
    Obj,
}

/// Wrapper for VPI handles stored as raw pointers.
#[derive(Clone)]
pub(super) struct VpiHandle {
    pub(super) kind: VpiKind,
    /// Originates from a value parameter, including its selects (§37.28).
    pub(super) is_param: bool,
    /// Signal / Slice / Memory: index into the signal table. For Memory this
    /// is the id of element 0.
    pub(super) signal_id: usize,
    /// `vpi_get(vpiType)` answer, resolved from the DECLARED type when the
    /// handle is created. It must not be derived from the current value:
    /// a `logic` signal is a `vpiReg` whether or not it happens to hold X.
    pub(super) type_code: libc::c_int,
    pub(super) direction: libc::c_int,
    /// Slice only: bit range within `signal_id`.
    pub(super) lsb: u32,
    pub(super) width: u32,
    /// Module only: index into `module.instances`, or -1 for the top module.
    pub(super) inst_idx: isize,
    /// Local name (`data_bus`) and hierarchical name (`tb_top.u_sub.data_bus`).
    pub(super) name: String,
    pub(super) full_name: String,
    /// Module only: the definition this instantiates (`vpiDefName`).
    pub(super) def_name: String,
    /// Iterator only: the objects still to be handed out by `vpi_scan`.
    items: Vec<VpiHandle>,
    pos: usize,
    /// Constant only: the argument's value, captured at call time.
    pub(super) value: Option<Value>,
    /// SysTfCall only: identity of the invocation, including across nesting.
    pub(super) frame: usize,
    pub(super) callback: Option<Arc<vpi_cb::VpiCbRegistration>>,
}

impl VpiHandle {
    pub(super) fn signal(id: usize, type_code: libc::c_int, name: &str, full: &str) -> Self {
        VpiHandle {
            kind: VpiKind::Signal,
            is_param: false,
            signal_id: id,
            type_code,
            direction: vpi::NO_DIRECTION,
            lsb: 0,
            width: 0,
            inst_idx: -1,
            name: name.to_string(),
            full_name: full.to_string(),
            def_name: String::new(),
            items: Vec::new(),
            pos: 0,
            value: None,
            frame: 0,
            callback: None,
        }
    }

    pub(super) fn port(
        id: usize,
        name: &str,
        full: &str,
        direction: libc::c_int,
        width: u32,
    ) -> Self {
        let mut h = VpiHandle::signal(id, vpi::PORT, name, full);
        h.kind = VpiKind::Port;
        h.direction = direction;
        h.width = width;
        h
    }

    pub(super) fn into_raw(self) -> *mut libc::c_void {
        self.register(&NEXT_VPI_HANDLE, 0)
    }

    /// Register the handle of a one-shot callback. xezim releases it when the
    /// callback has fired; its ID stays recognizable (see [`is_one_shot_id`]).
    pub(super) fn into_raw_one_shot(self) -> *mut libc::c_void {
        self.register(&NEXT_ONE_SHOT_HANDLE, ONE_SHOT_ID)
    }

    fn register(
        self,
        counter: &std::sync::atomic::AtomicUsize,
        tag: usize,
    ) -> *mut libc::c_void {
        use std::sync::atomic::Ordering;
        let Ok(mut handles) = live_vpi_handles().lock() else {
            return std::ptr::null_mut();
        };
        let Ok(sequence) = counter.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
            (id <= usize::MAX >> 1).then(|| id + 1)
        }) else {
            return std::ptr::null_mut();
        };
        let id = (sequence << 1) | tag;
        handles.insert(id, Arc::new(self));
        std::ptr::without_provenance_mut(id)
    }

    /// Unregister an ID; readers that already looked it up keep their values.
    pub(super) fn take_raw(handle: *mut libc::c_void) -> Option<Arc<VpiHandle>> {
        live_vpi_handles().lock().ok()?.remove(&handle.addr())
    }

    #[cfg(test)]
    pub(super) fn is_live(handle: *mut libc::c_void) -> bool {
        vpi_lookup(handle).is_some()
    }

    /// A read-only `$systf` argument that is not signal-backed.
    pub(super) fn constant(v: Value) -> Self {
        VpiHandle {
            kind: VpiKind::Constant,
            is_param: false,
            signal_id: 0,
            type_code: vpi::CONSTANT,
            direction: vpi::NO_DIRECTION,
            lsb: 0,
            width: v.width,
            inst_idx: -1,
            name: String::new(),
            full_name: String::new(),
            def_name: String::new(),
            items: Vec::new(),
            pos: 0,
            value: Some(v),
            frame: 0,
            callback: None,
        }
    }

    /// The `$systf` call with identity `frame`.
    fn systf_call(frame: usize, name: &str, is_func: bool, ret_width: u32) -> Self {
        VpiHandle {
            kind: VpiKind::SysTfCall,
            is_param: false,
            signal_id: 0,
            type_code: if is_func {
                vpi::SYS_FUNC_CALL
            } else {
                vpi::SYS_TASK_CALL
            },
            direction: vpi::NO_DIRECTION,
            lsb: 0,
            width: ret_width,
            inst_idx: -1,
            name: name.to_string(),
            full_name: name.to_string(),
            def_name: String::new(),
            items: Vec::new(),
            pos: 0,
            value: None,
            frame,
            callback: None,
        }
    }
}

/// Look up an opaque handle and retain its object until the caller is done.
pub(super) fn vpi_lookup(handle: *mut libc::c_void) -> Option<Arc<VpiHandle>> {
    live_vpi_handles().lock().ok()?.get(&handle.addr()).cloned()
}

/// The `$systf` invocation currently on the stack. `vpi_handle(vpiSysTfCall,
/// NULL)` names the innermost one; `vpi_iterate(vpiArgument, ..)` walks its
/// arguments; `vpi_put_value` on it sets a system function's return value.
struct VpiSystfFrame {
    id: usize,
    parent: Option<Arc<Self>>,
    /// The `$name`, as `vpi_get_str(vpiName, ..)` reports it.
    name: String,
    /// Argument objects, resolved once at call time. A signal-backed argument
    /// is writable (an `output` argument); the rest are `Constant`.
    args: Vec<VpiHandle>,
    /// Return value deposited by `vpi_put_value` on the call handle.
    ret: Mutex<SystfReturn>,
    /// Width the return value is resized to.
    ret_width: u32,
    /// vpiSysTask or vpiSysFunc.
    tf_type: libc::c_int,
    /// `sysfunctype`, for a function.
    func_type: libc::c_int,
    /// The call site (see `vpi_api::systf_site`): what `vpi_put_userdata`
    /// attaches to, carried by the call handle as its `signal_id`.
    site: usize,
}

enum SystfReturn {
    Running(Option<Value>),
    Finished,
}

thread_local! {
    static ACTIVE_SYSTF: std::cell::RefCell<Option<Arc<VpiSystfFrame>>> =
        const { std::cell::RefCell::new(None) };
    /// The last diagnostic, for `vpi_chk_error`. Cleared once reported.
    pub(super) static VPI_LAST_ERROR: std::cell::RefCell<Option<(libc::c_int, String)>> =
        const { std::cell::RefCell::new(None) };
}

fn with_worker_loan<R>(f: impl FnOnce(&Loan) -> R) -> Option<R> {
    let active = ACTIVE_SIMULATOR.with(|cell| cell.get());
    if !active.is_null() && !ACTIVE_SIM_FOREIGN.with(|cell| cell.get()) {
        return None;
    }
    let held = loans();
    let sim = if active.is_null() {
        single_lent_sim(&held)?
    } else {
        active.addr()
    };
    held.iter().rfind(|loan| loan.sim == sim).map(f)
}

fn current_systf() -> Option<Arc<VpiSystfFrame>> {
    ACTIVE_SYSTF
        .with(|slot| slot.borrow().clone())
        .or_else(|| with_worker_loan(|loan| loan.systf.clone()).flatten())
}

/// The system task and function registry is shared independently of the HDL
/// runtime. Worker operations hold the loan registry lock through the update
/// so it completes before the loan retires. The closure must never call out
/// to C or re-enter VPI.
pub(super) fn with_vpi_systfs<R>(
    who: &str,
    f: impl FnOnce(&mut vpi_api::VpiSystfState) -> R,
) -> Option<R> {
    if ACTIVE_SIMULATOR.with(|cell| !cell.get().is_null())
        && !ACTIVE_SIM_FOREIGN.with(|cell| cell.get())
    {
        return try_active_sim(who, |sim| {
            f(&mut sim.vpi_systfs.lock().unwrap_or_else(|err| err.into_inner()))
        });
    }
    let result = with_worker_loan(|loan| {
        f(&mut loan
            .worker
            .systfs
            .lock()
            .unwrap_or_else(|err| err.into_inner()))
    });
    if result.is_none() {
        report_inactive_vpi(who);
    }
    result
}

pub(super) fn with_vpi_worker_state<R>(
    who: &str,
    worker: impl FnOnce(&VpiWorkerContext) -> R,
    owner: impl FnOnce(&mut Simulator) -> R,
) -> Option<R> {
    if ACTIVE_SIMULATOR.with(|cell| !cell.get().is_null())
        && !ACTIVE_SIM_FOREIGN.with(|cell| cell.get())
    {
        return try_active_sim(who, owner);
    }
    let result = try_vpi_worker_state(worker);
    if result.is_none() {
        report_inactive_vpi(who);
    }
    result
}

pub(super) fn try_vpi_worker_state<R>(f: impl FnOnce(&VpiWorkerContext) -> R) -> Option<R> {
    with_worker_loan(|loan| f(&loan.worker))
}

/// A same-slot registration uses the clock and phase only while the
/// innermost C callback is parked. The registry lock keeps that callback
/// parked through validation and enqueueing.
pub(super) fn try_vpi_worker_phase<R>(f: impl FnOnce(&VpiWorkerContext) -> R) -> Option<R> {
    with_parked_worker_loan(|loan| f(&loan.worker))
}

fn with_parked_worker_loan<R>(f: impl FnOnce(&Loan) -> R) -> Option<R> {
    let active = ACTIVE_SIMULATOR.with(|cell| cell.get());
    if !active.is_null() && !ACTIVE_SIM_FOREIGN.with(|cell| cell.get()) {
        return None;
    }
    let mut held = loans();
    let sim = if active.is_null() {
        single_lent_sim(&held)?
    } else {
        active.addr()
    };
    loop {
        if active.is_null() && single_lent_sim(&held) != Some(sim) {
            return None;
        }
        let loan = held.iter().rfind(|loan| loan.sim == sim)?;
        match loan.user {
            None => return Some(f(loan)),
            Some(thread) if thread == std::thread::current().id() => return None,
            Some(_) => {
                PHASE_WAITERS.fetch_add(1, Ordering::Relaxed);
                held = wait_for_loan(held);
                PHASE_WAITERS.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}

/// Borrow one Sync field while the native callback is parked. The caller
/// must hold the loan registry lock and project from the loan's simulator.
unsafe fn parked_field<T: Sync>(_loan: &Loan, field: *const T) -> &T {
    unsafe { &*field }
}

/// Read a stable signal while a native callback is parked. Return owned
/// data before releasing the registry lock so no HDL reference can escape.
pub(super) fn try_vpi_worker_cell(id: usize) -> Option<(Option<Value>, u64)> {
    with_parked_worker_loan(|loan| {
        let sim = loan.simulator();
        // SAFETY: loan retirement and mutable reentry both require the
        // registry lock, which remains held for this entire closure.
        let value = unsafe {
            let signals = parked_field(loan, std::ptr::addr_of!((*sim).signal_table));
            let packed = parked_field(loan, std::ptr::addr_of!((*sim).packed));
            vpi_api::stored_cell_value(signals, packed, id)
        };
        (value, loan.worker.metadata.tick())
    })
}

/// Lend only the queue's sequence counter and the target's declared shape
/// during a tick-based delayed write. The scheduler applies the write.
pub(super) fn try_vpi_worker_delay<R>(
    h: &VpiHandle,
    f: impl FnOnce(vpi_value::VpiDelayedPut<'_>, (u32, bool, bool), bool) -> R,
) -> Option<R> {
    with_parked_worker_loan(|loan| {
        let sim = loan.simulator();
        // SAFETY: the registry lock excludes all other access to these
        // fields while the callback is parked. Only the sequence is mutated.
        let (width, signed, real, sequence) = unsafe {
            let parameters = parked_field(loan, std::ptr::addr_of!((*sim).module.parameters));
            let top = parked_field(loan, std::ptr::addr_of!((*sim).module.name));
            let name = vpi_strip_top_name(top, &h.full_name);
            if vpi_model::handle_names_param(h, name, parameters) {
                return None;
            }
            let id = h.signal_id;
            let (width, signed, real) = if is_packed_id(id) {
                let packed = parked_field(loan, std::ptr::addr_of!((*sim).packed));
                packed.locate(id)?;
                (packed.width(id), packed.is_signed(id), false)
            } else {
                let widths = parked_field(loan, std::ptr::addr_of!((*sim).signal_widths));
                let signed = parked_field(loan, std::ptr::addr_of!((*sim).signal_signed));
                let real = parked_field(loan, std::ptr::addr_of!((*sim).signal_real));
                (
                    *widths.get(id)?,
                    signed.get(id) == Some(&true),
                    real.get(id) == Some(&true),
                )
            };
            let sequence = &mut *std::ptr::addr_of_mut!((*sim).vpi_put_seq);
            (width, signed, real, sequence)
        };
        Some(f(
            vpi_value::VpiDelayedPut {
                queue: &loan.worker.puts,
                sequence,
                owner: loan.worker.owner,
                now: loan.worker.metadata.tick(),
            },
            (width, signed, real),
            loan.worker.metadata.read_only(),
        ))
    })
    .flatten()
}

pub(super) fn vpi_cancel_scheduled_event(event: VpiScheduledEvent) -> Option<bool> {
    with_vpi_worker_state(
        "vpi_put_value",
        |worker| event.cancel(worker.owner, &worker.puts),
        |sim| event.cancel(sim.vpi_model_id, &sim.vpi_puts),
    )
}

fn systf_frame(id: usize) -> Option<Arc<VpiSystfFrame>> {
    let mut current = current_systf();
    while let Some(frame) = current {
        if frame.id == id {
            return Some(frame);
        }
        current = frame.parent.clone();
    }
    None
}

pub(super) fn vpi_put_systf_return(id: usize, value: Value) {
    let Some(frame) = systf_frame(id) else {
        return;
    };
    if frame.tf_type != vpi::SYS_FUNC {
        vpi_error(
            vpi::ERROR,
            "vpi_put_value: a $systf TASK has no return value".into(),
        );
        return;
    }
    let mut ret = frame.ret.lock().unwrap_or_else(|err| err.into_inner());
    if let SystfReturn::Running(result) = &mut *ret {
        *result = Some(value);
    }
}

struct ActiveSystf(Option<Arc<VpiSystfFrame>>);

impl ActiveSystf {
    fn enter(frame: Arc<VpiSystfFrame>) -> Self {
        Self(ACTIVE_SYSTF.with(|slot| slot.replace(Some(frame))))
    }
}

impl Drop for ActiveSystf {
    fn drop(&mut self) {
        ACTIVE_SYSTF.with(|slot| slot.replace(self.0.take()));
    }
}

/// Record a diagnostic so `vpi_chk_error` can report it, and echo it to stderr.
///
/// Every VPI failure path routes through here. Without it `vpi_chk_error`
/// would always answer "no error", and a caller that checks it — which is the
/// only reason to call it — would sail straight past a failed call.
pub(super) fn vpi_error(level: libc::c_int, msg: String) {
    eprintln!("[VPI] {}", msg);
    VPI_LAST_ERROR.with(|c| *c.borrow_mut() = Some((level, msg)));
    // §38.36.3 cbPLIError.
    if level >= vpi::ERROR {
        vpi_cb::vpi_notify_pli_error();
    }
}

/// A `$systf` registered from a VPI module via `vpi_register_systf`.
#[derive(Clone, Copy)]
pub(super) struct VpiSystf {
    /// `PLI_INT32 (*calltf)(PLI_BYTE8 *user_data)`, as a `usize` so the
    /// struct stays `Copy` and can live in a thread-local map.
    pub(super) calltf: usize,
    pub(super) compiletf: usize,
    /// Called once per invocation of a `vpiSizedFunc` to learn its return width.
    pub(super) sizetf: usize,
    pub(super) user_data: usize,
    /// vpiSysTask (1) or vpiSysFunc (2).
    pub(super) tf_type: libc::c_int,
    /// `sysfunctype`: vpiIntFunc / vpiRealFunc / vpiTimeFunc / vpiSizedFunc /
    /// vpiSizedSignedFunc. Meaningless for a task.
    pub(super) func_type: libc::c_int,
}

/// Mirror of `s_vpi_systf_data` from `vpi_user.h` (IEEE 1800-2017 §38.36).
#[repr(C)]
pub struct s_vpi_systf_data {
    pub(super) type_: libc::c_int,
    pub(super) sysfunctype: libc::c_int,
    pub(super) tfname: *mut libc::c_char,
    pub(super) calltf: *mut libc::c_void,
    pub(super) compiletf: *mut libc::c_void,
    pub(super) sizetf: *mut libc::c_void,
    pub(super) user_data: *mut libc::c_char,
}

/// Mirror of `s_cb_data` from `vpi_user.h` — the value-change dispatcher
/// builds one of these on the stack and hands its address to the C
/// callback. Fields match the IEEE 1800-2017 §38.7 layout exactly.
///
/// `index` sits between `value` and `user_data` in the standard struct.
/// It was missing here, so every field after it was read from the wrong
/// offset by any C code compiled against a conforming `vpi_user.h` —
/// `user_data` in particular.
#[repr(C)]
pub struct s_cb_data {
    pub(super) reason: libc::c_int,
    /// C function pointer (`PLI_INT32 (*cb_rtn)(p_cb_data)`).
    pub(super) cb_rtn: *mut libc::c_void,
    /// Object the callback was registered against (the signal handle for
    /// cbValueChange). Passed back to the callback on each fire.
    pub(super) obj: *mut libc::c_void,
    pub(super) time: *mut s_vpi_time,
    pub(super) value: *mut s_vpi_value,
    pub(super) index: libc::c_int,
    pub(super) user_data: *mut libc::c_void,
}

/// Mirror of `s_vpi_vlog_info` from `vpi_user.h`. Returned by
/// `vpi_get_vlog_info` to provide binary name and version info.
#[repr(C)]
pub struct s_vpi_vlog_info {
    argc: libc::c_int,
    argv: *mut *mut libc::c_char,
    product: *mut libc::c_char,
    version: *mut libc::c_char,
}

/// DPI scope handles are opaque IDs. C can retain them for the lifetime of
/// the simulation, and a later simulation cannot reuse an earlier ID.
#[derive(Default)]
pub(super) struct DpiScopes {
    ids: HashMap<std::sync::Arc<str>, usize>,
    names: HashMap<usize, std::sync::Arc<str>>,
}

impl DpiScopes {
    pub(super) fn get_or_insert(&mut self, name: &str) -> *mut libc::c_void {
        if let Some(&id) = self.ids.get(name) {
            return std::ptr::without_provenance_mut(id);
        }
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let Ok(id) = NEXT.try_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |id| id.checked_add(1),
        ) else {
            return std::ptr::null_mut();
        };
        let name: std::sync::Arc<str> = name.into();
        self.ids.insert(name.clone(), id);
        self.names.insert(id, name);
        std::ptr::without_provenance_mut(id)
    }

    pub(super) fn len(&self) -> usize {
        self.names.len()
    }

    pub(super) fn name(&self, handle: *mut libc::c_void) -> Option<&str> {
        self.names.get(&handle.addr()).map(|name| name.as_ref())
    }
}

#[cfg(test)]
#[test]
fn dpi_scope_ids_stay_with_their_simulation() {
    let mut first = DpiScopes::default();
    let mut second = DpiScopes::default();
    let handle = first.get_or_insert("top.dut");
    assert_eq!(first.get_or_insert("top.dut"), handle);
    assert_eq!(first.name(handle), Some("top.dut"));
    assert_ne!(second.get_or_insert("top.dut"), handle);
    assert_eq!(second.name(handle), None);
}

/// Execute a closure with access to the active simulator.
///
/// Returns `None` when there is no active simulator — a VPI call from
/// outside a DPI context. Another thread reaches the simulator while its own
/// thread is inside a VPI routine (see [`SimLoan`]). This used to `panic!`,
/// which unwinds across an `extern "C"` boundary and therefore aborts the
/// process; every VPI entry point now degrades to its documented failure
/// value instead.
pub(super) fn try_active_sim<F, R>(who: &str, f: F) -> Option<R>
where
    F: FnOnce(&mut Simulator) -> R,
{
    let sim_ptr = ACTIVE_SIMULATOR.with(|cell| cell.get());
    if sim_ptr.is_null() {
        if let Some((in_use, sim_ptr)) = LoanUse::other_thread() {
            // SAFETY: the simulator's own thread is inside a foreign routine
            // and cannot leave it, or enter the simulator, before `in_use`
            // is dropped.
            let result = {
                let _in_use = in_use;
                let _active = ActiveSimGuard::enter(sim_ptr);
                let _borrow = SimBorrowGuard::enter(true);
                f(unsafe { &mut *sim_ptr })
            };
            super::vpi_cb::vpi_flush_pli_error();
            return Some(result);
        }
        report_inactive_vpi(who);
        return None;
    }
    if ACTIVE_SIM_BORROWED.with(|b| b.get()) {
        eprintln!(
            "[VPI] {}: reentrant access while simulator is already mutably borrowed",
            who
        );
        return None;
    }
    let in_use = LoanUse::own(sim_ptr);
    let borrow = SimBorrowGuard::enter(false);
    let sim = unsafe { &mut *sim_ptr };
    sim.vpi_drain_worker_cb_requests();
    let result = f(sim);
    drop(borrow);
    drop(in_use);
    super::vpi_cb::vpi_flush_pli_error();
    Some(result)
}

fn report_inactive_vpi(who: &str) {
    eprintln!(
        "[VPI] {}: no active simulator (call from outside a DPI context)",
        who
    );
}

/// DPI scopes and imported task fibers belong to the simulator's OS thread.
/// A VPI loan can make a worker's active pointer non-null during a callback.
pub(super) fn try_active_dpi<F, R>(who: &str, f: F) -> Option<R>
where
    F: FnOnce(&mut Simulator) -> R,
{
    if ACTIVE_SIM_FOREIGN.with(|b| b.get()) || ACTIVE_SIMULATOR.with(|s| s.get().is_null()) {
        return None;
    }
    try_active_sim(who, f)
}

/// The `vpi_get(vpiType)` code for a signal, from its DECLARED type.
///
/// Falls back to `vpiReg` — a 4-state vector variable — for anything whose
/// declaration we cannot see, which is the safe answer: a caller that
/// believes a signal may hold X will read it with a 4-state format.
pub(super) fn vpi_type_of(sim: &Simulator, name: &str, id: usize) -> libc::c_int {
    use xezim_core::ast::types::{DataType, RealType, SimpleType, StructUnionKind};

    // A parameter is also stored as a signal, so this must come first or
    // every parameter reports vpiReg.
    if sim.module.parameters.contains_key(name) {
        return vpi::PARAMETER;
    }
    if let Some(code) = vpi_model::packed_element_code(sim, name) {
        return code;
    }
    if sim.module.nets.contains(name) {
        return vpi::NET;
    }
    // The signal table's `is_real` covers reals reached through a path we
    // have no declaration for.
    let looks_real = sim.signal_table.get(id).map(|v| v.is_real).unwrap_or(false);

    // A missing child declaration cannot inherit a top-level namesake's type.
    match sim.module.var_decl_types.get(name) {
        Some(DataType::Real { kind, .. }) => match kind {
            RealType::ShortReal => vpi::SHORT_REAL_VAR,
            _ => vpi::REAL_VAR,
        },
        Some(DataType::Simple {
            kind: SimpleType::String,
            ..
        }) => vpi::STRING_VAR,
        Some(DataType::Enum(_)) => vpi::ENUM_VAR,
        Some(DataType::Struct(su)) => match su.kind {
            StructUnionKind::Union => vpi::UNION_VAR,
            _ => vpi::STRUCT_VAR,
        },
        _ if looks_real => vpi::REAL_VAR,
        _ => vpi::REG,
    }
}

fn vpi_direction_code(dir: PortDirection) -> libc::c_int {
    match dir {
        PortDirection::Input => vpi::INPUT,
        PortDirection::Output => vpi::OUTPUT,
        PortDirection::Inout => vpi::INOUT,
        PortDirection::Ref => vpi::NO_DIRECTION,
    }
}

/// Direction of the port a signal belongs to, `vpiNoDirection` for a plain
/// signal. The standard defines `vpiDirection` on port objects; answering
/// it on the port's signal too is a convenience that costs nothing.
pub(super) fn vpi_direction_of(sim: &Simulator, name: &str) -> libc::c_int {
    sim.vpi_port_directions
        .get(name)
        .map(|d| vpi_direction_code(*d))
        .unwrap_or(vpi::NO_DIRECTION)
}

pub(super) fn new_vpi_handle(sim: &Simulator, name: &str, id: usize) -> *mut libc::c_void {
    let type_code = vpi_type_of(sim, name, id);
    let leaf = name.rsplit('.').next().unwrap_or(name);
    let mut handle = VpiHandle::signal(id, type_code, leaf, &vpi_full_name(sim, name));
    handle.direction = vpi_direction_of(sim, name);
    handle.into_raw()
}

/// Prefix a design-relative name with the top module, the way
/// `vpi_get_str(vpiFullName, ..)` must report it.
pub(super) fn vpi_full_name(sim: &Simulator, name: &str) -> String {
    sim.hier_path(name)
}

/// Strip a leading `<top>.` from a hierarchical name. Signal-table names
/// are stored relative to the top module, but VPI callers write the full
/// path.
pub(super) fn vpi_strip_top<'a>(sim: &Simulator, name: &'a str) -> &'a str {
    vpi_strip_top_name(&sim.module.name, name)
}

fn vpi_strip_top_name<'a>(top: &str, name: &'a str) -> &'a str {
    if let Some(rest) = name.strip_prefix(top) {
        if let Some(rest) = rest.strip_prefix('.') {
            return rest;
        }
        if rest.is_empty() {
            return "";
        }
    }
    name
}

/// Construct a module handle value for `inst_idx` (-1 = the top module).
fn vpi_module_handle_val(sim: &Simulator, inst_idx: isize) -> VpiHandle {
    let (name, full, def) = if inst_idx < 0 {
        (
            sim.module.name.clone(),
            sim.module.name.clone(),
            sim.module.name.clone(),
        )
    } else {
        let inst = &sim.module.instances[inst_idx as usize];
        let leaf = inst
            .path
            .rsplit('.')
            .next()
            .unwrap_or(&inst.path)
            .to_string();
        (
            leaf,
            vpi_full_name(sim, &inst.path),
            inst.def_name.to_string(),
        )
    };
    VpiHandle {
        kind: VpiKind::Module,
        is_param: false,
        signal_id: 0,
        type_code: vpi::MODULE,
        direction: vpi::NO_DIRECTION,
        lsb: 0,
        width: 0,
        inst_idx,
        name,
        full_name: full,
        def_name: def,
        items: Vec::new(),
        pos: 0,
        value: None,
        frame: 0,
        callback: None,
    }
}

/// A module handle for `inst_idx` (-1 = the top module).
fn vpi_module_handle(sim: &Simulator, inst_idx: isize) -> *mut libc::c_void {
    vpi_module_handle_val(sim, inst_idx).into_raw()
}

/// The design-relative path of a module handle ("" for the top module).
pub(super) fn vpi_scope_path(sim: &Simulator, h: &VpiHandle) -> String {
    if h.inst_idx < 0 {
        String::new()
    } else {
        sim.module.instances[h.inst_idx as usize].path.to_string()
    }
}

/// True when `name` is a signal the elaborator invented for an instance
/// (a 1-bit placeholder so validation recognises the name). Those must not
/// appear as VPI signal objects — they are module instances.
fn vpi_is_instance_name(sim: &Simulator, name: &str) -> bool {
    sim.instance_by_path(name).is_some()
}

/// Resolve a packed-struct member path (`pixel_data.r`) to its bit range.
fn vpi_slice_of(sim: &Simulator, name: &str) -> Option<VpiHandle> {
    let (base, member) = name.rsplit_once('.')?;
    let fields = sim.module.packed_struct_fields.get(base)?;
    let &(_, lsb, width) = fields.iter().find(|(m, _, _)| m == member)?;
    let &id = sim.signal_name_to_id.get(base)?;
    Some(VpiHandle {
        kind: VpiKind::Slice,
        is_param: false,
        signal_id: id,
        type_code: vpi::PART_SELECT,
        direction: vpi::NO_DIRECTION,
        lsb,
        width,
        inst_idx: -1,
        name: member.to_string(),
        full_name: vpi_full_name(sim, name),
        def_name: String::new(),
        items: Vec::new(),
        pos: 0,
        value: None,
        frame: 0,
        callback: None,
    })
}

/// Read a slice out of its parent signal.
pub(super) fn vpi_slice_read(sim: &Simulator, h: &VpiHandle) -> Option<Value> {
    let parent = vpi_api::cell_value(sim, h.signal_id)?;
    Some(vpi_slice_value(&parent, h))
}

pub(super) fn vpi_slice_value(parent: &Value, h: &VpiHandle) -> Value {
    let mut v = Value::zero(h.width);
    for i in 0..h.width as usize {
        v.set_bit_code(i, parent.get_bit_code(h.lsb as usize + i));
    }
    v
}

/// Write a slice back into its parent signal.
pub(super) fn vpi_slice_write(
    sim: &Simulator,
    id: usize,
    lsb: u32,
    width: u32,
    val: &Value,
) -> Option<Value> {
    let mut parent = vpi_api::cell_value(sim, id)?;
    for i in 0..width as usize {
        parent.set_bit_code(lsb as usize + i, val.get_bit_code(i));
    }
    Some(parent)
}

/// Get signal ID by hierarchical name.
///
/// Tries the full name, then each successively shorter suffix, so
/// `top.dut.sig`, `dut.sig` and `sig` all resolve. Member paths like
/// `top.dut.some_struct.val_i` are registered as `some_struct.val_i`, so
/// the suffix walk is what finds them.
///
/// The previous loop never advanced its cursor: it only ever tested the
/// name with its first segment stripped, and when that missed it spun
/// forever. Any unresolvable dotted name hung the simulator when checking
/// paths that may not exist.
/// §35.5.4 DPI export dispatch. The generated trampoline shared object calls
/// this from C to run an exported SystemVerilog subroutine. `id` is the
/// subroutine's declaration-order index; `n` args are 64-bit integer slots.
///
/// # Safety
/// The slots and their pointers must match the generated trampoline for `id`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __xezim_dpi_export_dispatch(
    id: libc::c_longlong,
    n: libc::c_longlong,
    a: *const libc::c_longlong,
) -> libc::c_longlong {
    try_active_dpi("__xezim_dpi_export_dispatch", |sim| {
        if n < 0 {
            // An export C cannot call (`load_dpi_export_trampoline`).
            return sim.run_dpi_export_unmodelled(id as usize) as libc::c_longlong;
        }
        unsafe { sim.run_dpi_export(id as usize, n as usize, a.cast()) }
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub(crate) extern "C" fn vpi_handle_by_name(
    name: *mut libc::c_char,
    scope: *mut libc::c_void,
) -> *mut libc::c_void {
    if name.is_null() {
        // §36.10.1, §38.2: a failed VPI call is reported by vpi_chk_error.
        vpi_error(vpi::ERROR, "vpi_handle_by_name: null name".into());
        return std::ptr::null_mut();
    }
    let full_name = unsafe { std::ffi::CStr::from_ptr(name) }
        .to_string_lossy()
        .trim()
        .to_string();

    let handle = try_active_sim("vpi_handle_by_name", |sim| {
        let handle = find_by_name(sim, &full_name, scope);
        // A design without SystemVerilog sources has VHDL names only, which
        // match in any case (IEEE 1076-2008 §15.4.2) and are kept in lower case.
        if handle.is_null()
            && sim.module.source_files.is_empty()
            && sim.module.adopted_libs.is_empty()
            && xezim_core::vhdl::configured()
        {
            return find_by_name(sim, &full_name.to_ascii_lowercase(), scope);
        }
        handle
    })
    .unwrap_or(std::ptr::null_mut());
    if handle.is_null() {
        // §36.10.1, §38.2, §38.21: no object of that name is an error the
        // caller can retrieve with vpi_chk_error, not a silent NULL.
        vpi_error(
            vpi::ERROR,
            format!("vpi_handle_by_name: no object named '{full_name}'"),
        );
    }
    handle
}

fn find_by_name(
    sim: &mut Simulator,
    full_name: &str,
    scope: *mut libc::c_void,
) -> *mut libc::c_void {
    // VPI object model (vpi_model.rs): every declared object, scope and
    // generate block by its full name, or relative to `scope`.
    if let Some(h) = vpi_model::handle_by_name(sim, full_name, vpi_lookup(scope).as_deref()) {
        return h;
    }
    // The top module itself, and any instance in the hierarchy.
    let rel = vpi_strip_top(sim, full_name);
    if rel.is_empty() {
        return vpi_module_handle(sim, -1);
    }
    if let Some(i) = sim.instance_index_by_path(&rel) {
        return vpi_module_handle(sim, i as isize);
    }

    let mut rest: &str = full_name;
    loop {
        // An instance's 1-bit placeholder signal must not be handed out
        // as a signal object.
        if !vpi_is_instance_name(sim, rest) {
            // Arrays first: a continuous assignment that reads an element
            // leaves a 1-bit placeholder signal under the array's own
            // name, which must not shadow the array.
            if let Some(h) = vpi_memory_of(sim, rest) {
                return h.into_raw();
            }
            // Multi-dimensional arrays, their sub-arrays, and elements
            // of arrays too large to have named elements.
            if let Some(h) = vpi_api::array_object_of(sim, rest) {
                return h.into_raw();
            }
            if let Some(&id) = sim.signal_name_to_id.get(rest) {
                return new_vpi_handle(sim, rest, id);
            }
            if let Some(h) = vpi_slice_of(sim, rest) {
                return h.into_raw();
            }
        }
        match rest.find('.') {
            Some(dot) => rest = &rest[dot + 1..],
            None => return std::ptr::null_mut(),
        }
    }
}

/// An unpacked array (`int mem [0:3]`) as a `vpiMemory` object. Its words
/// are separate signals named `mem[0]`..`mem[n-1]`; `vpi_handle_by_index`
/// selects one.
fn vpi_memory_of(sim: &Simulator, name: &str) -> Option<VpiHandle> {
    let (lo, hi, _w) = sim.array_bounds_opt(name)?;
    let count = (hi - lo).unsigned_abs() as u32 + 1;
    let id = *sim
        .signal_name_to_id
        .get(format!("{}[{}]", name, lo).as_str())?;
    Some(VpiHandle {
        kind: VpiKind::Memory,
        is_param: false,
        signal_id: id,
        type_code: vpi::MEMORY,
        direction: vpi::NO_DIRECTION,
        lsb: lo.min(hi) as u32,
        width: count,
        inst_idx: -1,
        name: name.rsplit('.').next().unwrap_or(name).to_string(),
        full_name: vpi_full_name(sim, name),
        def_name: String::new(),
        items: Vec::new(),
        pos: 0,
        value: None,
        frame: 0,
        callback: None,
    })
}

/// Select one word of a `vpiMemory`.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle_by_index(
    handle: *mut libc::c_void,
    index: libc::c_int,
) -> *mut libc::c_void {
    let Some(h) = vpi_lookup(handle) else {
        return std::ptr::null_mut();
    };
    let h = h.as_ref();
    // VPI object model (vpi_model.rs): arrays, sub-arrays and generate
    // scope arrays.
    if let Some(r) = try_active_sim("vpi_handle_by_index", |sim| {
        vpi_model::handle_by_index(sim, h, index as i64)
    })
    .flatten()
    {
        return r;
    }
    if h.kind != VpiKind::Memory {
        return std::ptr::null_mut();
    }
    // A multi-dimensional array (or a sub-array) indexes its leftmost
    // remaining dimension, exactly as one index of vpi_handle_by_multi_index.
    if let Some(r) = vpi_api::index_array_handle(h, index) {
        return r;
    }
    let full = h.full_name.clone();
    try_active_sim("vpi_handle_by_index", |sim| {
        let rel = vpi_strip_top(sim, &full).to_string();
        let elem = format!("{}[{}]", rel, index);
        match sim.signal_name_to_id.get(elem.as_str()) {
            Some(&id) => {
                let ty = vpi_type_of(sim, &elem, id);
                let mut selected = VpiHandle::signal(id, ty, &elem, &vpi_full_name(sim, &elem));
                selected.is_param = h.is_param;
                selected.into_raw()
            }
            None => std::ptr::null_mut(),
        }
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Traverse a one-to-one relationship. Only `vpiScope` is modelled.
///
/// `vpi_handle(vpiScope, NULL)` returns the top module. That is an xezim
/// extension — the standard route to the top is
/// `vpi_scan(vpi_iterate(vpiModule, NULL))` — but enough VPI code in the
/// wild spells it this way that supporting it is worth more than the
/// purity of returning NULL.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle(type_: libc::c_int, refh: *mut libc::c_void) -> *mut libc::c_void {
    // The currently executing $systf. A `NULL` reference is the idiomatic
    // spelling; the standard also allows passing the call handle itself.
    if type_ == vpi::SYS_TF_CALL {
        let Some(frame) = current_systf() else {
            vpi_error(
                vpi::ERROR,
                "vpi_handle(vpiSysTfCall): no $systf is executing".into(),
            );
            return std::ptr::null_mut();
        };
        let mut h = VpiHandle::systf_call(
            frame.id,
            &frame.name,
            frame.tf_type == vpi::SYS_FUNC,
            frame.ret_width,
        );
        h.signal_id = frame.site;
        return h.into_raw();
    }
    if type_ == vpi_api::vc::USER_SYSTF {
        return vpi_api::user_systf_of_call(refh);
    }
    if let Some(h) = vpi_lookup(refh).filter(|h| h.kind == VpiKind::Thread) {
        return vpi_threads::relation(type_, &h);
    }
    try_active_sim("vpi_handle", |sim| {
        let reference = vpi_lookup(refh);
        if type_ == vpi::SCOPE
            && !sim.root_is_multi_top()
            && let Some(h) = reference.as_deref()
            && let Some(index) = vpi_model::flat_module_index(sim, h)
        {
            return vpi_module_handle(sim, index);
        }
        // VPI object model (vpi_model.rs): the one-to-one relations.
        if let Some(r) = vpi_model::handle(sim, type_, reference.as_deref()) {
            return r;
        }
        if type_ != vpi::SCOPE {
            return std::ptr::null_mut();
        }
        let Some(h) = reference else {
            return vpi_module_handle(sim, -1);
        };
        let h = h.as_ref();
        match h.kind {
            // The scope containing a module is its parent.
            VpiKind::Module => {
                if h.inst_idx < 0 {
                    return std::ptr::null_mut(); // the top has no parent
                }
                let parent = sim.module.instances[h.inst_idx as usize].parent.clone();
                if parent.is_empty() && sim.root_is_multi_top() {
                    std::ptr::null_mut() // a top under the multi-top wrapper
                } else if parent.is_empty() {
                    vpi_module_handle(sim, -1)
                } else {
                    match sim.instance_index_by_path(&parent) {
                        Some(i) => vpi_module_handle(sim, i as isize),
                        None => std::ptr::null_mut(),
                    }
                }
            }
            // The scope containing an object is the instance it is declared in.
            _ => {
                let rel = vpi_strip_top(sim, &h.full_name).to_string();
                match rel.rsplit_once('.') {
                    Some((scope, _)) => match sim.instance_index_by_path(scope) {
                        Some(i) => vpi_module_handle(sim, i as isize),
                        None => vpi_module_handle(sim, -1),
                    },
                    None => vpi_module_handle(sim, -1),
                }
            }
        }
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Objects declared DIRECTLY in `scope` (no deeper dotted component), in
/// sorted order so iteration is deterministic.
pub(super) fn vpi_scope_members(sim: &Simulator, scope: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for (name, &id) in sim.signal_name_to_id.iter() {
        let name: &str = name;
        let leaf = if scope.is_empty() {
            if name.contains('.') {
                continue;
            }
            name
        } else {
            match name.strip_prefix(scope).and_then(|r| r.strip_prefix('.')) {
                Some(r) if !r.contains('.') => r,
                _ => continue,
            }
        };
        // Array words (`mem[0]`) are reached through their vpiMemory parent,
        // and an instance placeholder is not a signal.
        if leaf.contains('[')
            || vpi_is_instance_name(sim, name)
            || xezim_core::elaborate::is_delay_stage_net(name)
            || event_bits::is_edge_alias_net(name)
        {
            continue;
        }
        out.push((name.to_string(), id));
    }
    // Unpacked arrays have no whole-array signal; surface them as vpiMemory.
    for name in sim.module.arrays.keys() {
        let matches_scope = if scope.is_empty() {
            !name.contains('.')
        } else {
            name.strip_prefix(scope)
                .and_then(|r| r.strip_prefix('.'))
                .map(|r| !r.contains('.'))
                .unwrap_or(false)
        };
        if matches_scope && !out.iter().any(|(n, _)| n == name) {
            out.push((name.clone(), usize::MAX));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Iterate a one-to-many relationship. Returns NULL when the relationship
/// yields nothing, as the standard requires (callers test for it).
#[unsafe(no_mangle)]
pub extern "C" fn vpi_iterate(type_: libc::c_int, refh: *mut libc::c_void) -> *mut libc::c_void {
    // Module paths and timing checks come from the object model when it has
    // the sources; `vpi_api`'s view of the simulator's tables is the fallback
    // (a design loaded from a compiled artifact). The delay routines accept
    // either kind of handle.
    const MOD_PATH: libc::c_int = 31;
    const TCHK: libc::c_int = 61;
    if let Some(h) = vpi_lookup(refh).filter(|h| h.kind == VpiKind::Thread) {
        return vpi_threads::iterate(type_, &h);
    }
    if type_ == MOD_PATH || type_ == TCHK {
        if let Some(r) = try_active_sim("vpi_iterate", |sim| {
            vpi_model::iterate(sim, type_, vpi_lookup(refh).as_deref())
        })
        .flatten()
        {
            return r;
        }
    }
    if let Some(it) = vpi_api::iterate_extra(type_, refh) {
        return it;
    }
    // The arguments of a $systf call. Handled before the design traversal
    // below because it needs no simulator, only the call frame.
    if type_ == vpi::ARGUMENT {
        let Some(h) = vpi_lookup(refh) else {
            return std::ptr::null_mut();
        };
        let h = h.as_ref();
        if h.kind != VpiKind::SysTfCall {
            return std::ptr::null_mut();
        }
        let items = systf_frame(h.frame)
            .map(|f| f.args.clone())
            .unwrap_or_default();
        return vpi_make_iterator(items);
    }
    try_active_sim("vpi_iterate", |sim| {
        let scope_h = vpi_lookup(refh);
        // VPI object model (vpi_model.rs): the one-to-many relations.
        if let Some(r) = vpi_model::iterate(sim, type_, scope_h.as_deref()) {
            return r;
        }

        // A NULL reference means "the whole design": the only top-level
        // module is the one we elaborated.
        let scope_path = match scope_h.as_deref() {
            None => {
                if type_ == vpi::MODULE || type_ == vpi::INSTANCE {
                    // Under the multi-top wrapper the tops are its children.
                    let tops: Vec<isize> = if sim.root_is_multi_top() {
                        (0..sim.module.instances.len())
                            .filter(|&i| sim.module.instances[i].parent.is_empty())
                            .map(|i| i as isize)
                            .collect()
                    } else {
                        vec![-1]
                    };
                    let items = tops
                        .into_iter()
                        .map(|i| vpi_module_handle_val(sim, i))
                        .collect();
                    return vpi_make_iterator(items);
                }
                return std::ptr::null_mut();
            }
            Some(h) if h.kind == VpiKind::Module => vpi_scope_path(sim, h),
            Some(_) => return std::ptr::null_mut(),
        };

        // Child scopes / instances.
        if type_ == vpi::MODULE || type_ == vpi::INSTANCE || type_ == vpi::INTERNAL_SCOPE {
            let items: Vec<VpiHandle> = sim
                .module
                .instances
                .iter()
                .enumerate()
                .filter(|(_, i)| i.parent == scope_path)
                .map(|(idx, _)| vpi_module_handle_val(sim, idx as isize))
                .collect();
            return vpi_make_iterator(items);
        }

        // Declared objects, filtered by what the caller asked for.
        if type_ == vpi::PORT {
            // §37.16: ports are their own objects, one per direction-bearing
            // member of the scope, in name order.
            let items: Vec<VpiHandle> = vpi_scope_members(sim, &scope_path)
                .into_iter()
                .filter(|(_, id)| *id != usize::MAX)
                .filter_map(|(name, id)| {
                    let dir = sim.vpi_port_directions.get(name.as_str())?;
                    let leaf = name.rsplit('.').next().unwrap_or(&name).to_string();
                    let width = sim.signal_widths.get(id).copied().unwrap_or(1) as u32;
                    Some(VpiHandle::port(
                        id,
                        &leaf,
                        &vpi_full_name(sim, &name),
                        vpi_direction_code(*dir),
                        width,
                    ))
                })
                .collect();
            return vpi_make_iterator(items);
        }

        let want = |ty: libc::c_int| -> bool {
            match type_ {
                vpi::NET => ty == vpi::NET,
                vpi::REG => ty == vpi::REG || ty == vpi::BIT_VAR,
                vpi::PARAMETER => ty == vpi::PARAMETER,
                vpi::MEMORY => ty == vpi::MEMORY,
                vpi::VARIABLES => ty != vpi::NET && ty != vpi::PARAMETER && ty != vpi::MEMORY,
                _ => false,
            }
        };

        let mut items: Vec<VpiHandle> = Vec::new();
        for (name, id) in vpi_scope_members(sim, &scope_path) {
            if id == usize::MAX {
                if let Some(m) = vpi_memory_of(sim, &name) {
                    if want(vpi::MEMORY) {
                        items.push(m);
                    }
                }
                continue;
            }
            let ty = vpi_type_of(sim, &name, id);
            if want(ty) {
                let leaf = name.rsplit('.').next().unwrap_or(&name);
                let mut handle = VpiHandle::signal(id, ty, leaf, &vpi_full_name(sim, &name));
                handle.direction = vpi_direction_of(sim, &name);
                items.push(handle);
            }
        }
        vpi_make_iterator(items)
    })
    .unwrap_or(std::ptr::null_mut())
}

pub(super) fn vpi_make_iterator(items: Vec<VpiHandle>) -> *mut libc::c_void {
    if items.is_empty() {
        return std::ptr::null_mut();
    }
    VpiHandle {
        kind: VpiKind::Iterator,
        is_param: false,
        signal_id: 0,
        type_code: vpi::ITERATOR,
        direction: vpi::NO_DIRECTION,
        lsb: 0,
        width: 0,
        inst_idx: -1,
        name: String::new(),
        full_name: String::new(),
        def_name: String::new(),
        items,
        pos: 0,
        value: None,
        frame: 0,
        callback: None,
    }
    .into_raw()
}

/// Hand out the next object of an iterator. When the iterator is exhausted
/// it is FREED and NULL returned — the caller must not free it itself, per
/// IEEE 1800-2017 §38.32.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_scan(iter: *mut libc::c_void) -> *mut libc::c_void {
    let Ok(mut handles) = live_vpi_handles().lock() else {
        return std::ptr::null_mut();
    };
    let Some(h) = handles.get_mut(&iter.addr()) else {
        return std::ptr::null_mut();
    };
    if h.kind != VpiKind::Iterator {
        return std::ptr::null_mut();
    }
    if h.pos >= h.items.len() {
        handles.remove(&iter.addr());
        return std::ptr::null_mut();
    }
    let h = Arc::make_mut(h);
    let next = h.items[h.pos].clone();
    h.pos += 1;
    drop(handles);
    next.into_raw()
}

/// String-valued properties. The returned pointer addresses simulator-owned
/// storage valid until the next `vpi_get_str` call on this thread.
/// Spelling of a `vpiType` code, for `vpi_get_str(vpiType, h)`. Kept beside
/// the `vpi` constant block it mirrors so the two cannot drift.
fn vpi_type_name(code: libc::c_int) -> Option<&'static str> {
    Some(match code {
        vpi::CONSTANT => "vpiConstant",
        vpi::ITERATOR => "vpiIterator",
        vpi::INTEGER_VAR => "vpiIntegerVar",
        vpi::MEMORY => "vpiMemory",
        vpi::MODULE => "vpiModule",
        vpi::NET => "vpiNet",
        vpi::PORT => "vpiPort",
        vpi::PORT_BIT => "vpiPortBit",
        vpi::PARAMETER => "vpiParameter",
        vpi::PART_SELECT => "vpiPartSelect",
        vpi::REAL_VAR => "vpiRealVar",
        vpi::REG => "vpiReg",
        vpi::SCOPE => "vpiScope",
        vpi::SYS_FUNC_CALL => "vpiSysFuncCall",
        vpi::SYS_TASK_CALL => "vpiSysTaskCall",
        vpi::TIME_VAR => "vpiTimeVar",
        vpi::INTERNAL_SCOPE => "vpiInternalScope",
        vpi::LONG_INT_VAR => "vpiLongIntVar",
        vpi::SHORT_INT_VAR => "vpiShortIntVar",
        vpi::INT_VAR => "vpiIntVar",
        vpi::SHORT_REAL_VAR => "vpiShortRealVar",
        vpi::BYTE_VAR => "vpiByteVar",
        vpi::STRING_VAR => "vpiStringVar",
        vpi::ENUM_VAR => "vpiEnumVar",
        vpi::STRUCT_VAR => "vpiStructVar",
        vpi::UNION_VAR => "vpiUnionVar",
        vpi::BIT_VAR => "vpiBitVar",
        vpi_cb::VPI_CALLBACK => "vpiCallback",
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_str(
    property: libc::c_int,
    handle: *mut libc::c_void,
) -> *mut libc::c_char {
    if handle.is_null() && property == vpi_save::SAVE_RESTART_LOCATION {
        return vpi_save::location()
            .map_or(std::ptr::null_mut(), |path| vpi_model::str_result(&path));
    }
    let Some(h) = vpi_lookup(handle) else {
        return std::ptr::null_mut();
    };
    let h = h.as_ref();
    if h.kind == VpiKind::Thread {
        return match property {
            vpi::TYPE => vpi_model::str_result("vpiThread"),
            _ => std::ptr::null_mut(),
        };
    }
    // VPI object model (vpi_model.rs): names, files and type names.
    let model = match vpi_model::get_str_static(property, h) {
        Some(r) => Some(r),
        None if !matches!(
            h.kind,
            VpiKind::SysTfCall | VpiKind::UserSystf | VpiKind::Constant | VpiKind::Iterator
        ) =>
        {
            try_active_sim("vpi_get_str", |sim| vpi_model::get_str(sim, property, h)).flatten()
        }
        None => None,
    };
    if let Some(r) = model {
        return match r {
            Some(s) => vpi_model::str_result(&s),
            None => std::ptr::null_mut(),
        };
    }
    let s = match property {
        vpi::NAME => h.name.clone(),
        vpi::FULL_NAME => h.full_name.clone(),
        vpi::DEF_NAME if h.kind == VpiKind::Module => h.def_name.clone(),
        // §33.7: library.cell binding of a module instance.
        vpi::LIBRARY if h.kind == VpiKind::Module => "work".to_string(),
        vpi::CELL if h.kind == VpiKind::Module => h.def_name.clone(),
        vpi::CONFIG if h.kind == VpiKind::Module => String::new(),
        // §38.38: the STRING spelling of the object's type, which must agree
        // with the code `vpi_get(vpiType, h)` reports. Clients print this in
        // diagnostics — cocotb logs a warning for every object whose type it
        // cannot name.
        vpi::TYPE => match vpi_type_name(h.type_code) {
            Some(n) => n.to_string(),
            None => {
                vpi_error(
                    vpi::WARNING,
                    format!("vpi_get_str: no name for vpiType {}", h.type_code),
                );
                return std::ptr::null_mut();
            }
        },
        _ => {
            vpi_error(
                vpi::WARNING,
                format!("vpi_get_str: property {} not modelled", property),
            );
            return std::ptr::null_mut();
        }
    };
    VPI_STR2_SCRATCH.with(|cell| {
        let mut pool = cell.borrow_mut();
        let slot = pool.0;
        pool.0 = (slot + 1) % 8;
        let buf = &mut pool.1[slot];
        buf.clear();
        buf.extend_from_slice(s.as_bytes());
        buf.push(0);
        buf.as_mut_ptr() as *mut libc::c_char
    })
}

/// Register a system task or function implemented in a VPI module.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn vpi_register_systf(data: *mut s_vpi_systf_data) -> *mut libc::c_void {
    if data.is_null() {
        return std::ptr::null_mut();
    }
    let d = unsafe { &*data };
    if d.tfname.is_null() || d.calltf.is_null() {
        vpi_error(
            vpi::ERROR,
            "vpi_register_systf: tfname and calltf are required".into(),
        );
        return std::ptr::null_mut();
    }
    let name = unsafe { std::ffi::CStr::from_ptr(d.tfname) }
        .to_string_lossy()
        .trim()
        .to_string();
    if !name.starts_with('$') {
        vpi_error(
            vpi::ERROR,
            format!("vpi_register_systf: tfname '{}' must start with '$'", name),
        );
        return std::ptr::null_mut();
    }
    if d.type_ != vpi::SYS_TASK && d.type_ != vpi::SYS_FUNC {
        vpi_error(
            vpi::ERROR,
            format!(
                "vpi_register_systf: '{}' has type {}, expected vpiSysTask or vpiSysFunc",
                name, d.type_
            ),
        );
        return std::ptr::null_mut();
    }
    let entry = VpiSystf {
        calltf: d.calltf as usize,
        compiletf: d.compiletf as usize,
        sizetf: d.sizetf as usize,
        user_data: d.user_data as usize,
        tf_type: d.type_,
        func_type: d.sysfunctype,
    };
    with_vpi_systfs("vpi_register_systf", |state| {
        vpi_api::register_systf(state, &name, entry);
        vpi_api::user_systf_handle(&name).into_raw()
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Call a registered `$systf`. Returns false when `name` is not registered,
/// so the caller can fall through to its own diagnostic.
/// Width of a system function's return value, per its `sysfunctype`.
/// `vpiSizedFunc` asks the module via `sizetf`.
fn vpi_sysfunc_width(entry: &VpiSystf) -> u32 {
    type TfFn = extern "C" fn(*mut libc::c_char) -> libc::c_int;
    match entry.func_type {
        vpi::REAL_FUNC => 64,
        vpi::TIME_FUNC => 64,
        vpi::SIZED_FUNC | vpi::SIZED_SIGNED_FUNC if entry.sizetf != 0 => {
            let f: TfFn = unsafe { std::mem::transmute(entry.sizetf as *const ()) };
            let w = f(entry.user_data as *mut libc::c_char);
            if w > 0 { w as u32 } else { 32 }
        }
        _ => 32,
    }
}

/// Invoke a registered `$systf` with a frame carrying its arguments, so the
/// C side can reach them through `vpi_handle(vpiSysTfCall, NULL)` and
/// `vpi_iterate(vpiArgument, ..)`, and deposit a return value.
///
/// Returns the function's return value; `None` for a task, or when `name` is
/// not registered (so the caller can fall through to its own diagnostic).
impl Simulator {
    pub(super) fn vpi_call_systf(
        &mut self,
        name: &str,
        args: &[Expression],
        span: crate::ast::Span,
    ) -> Option<Value> {
        let entry = self.vpi_systf_entry(name)?;
        // The call instance this invocation belongs to (its user data lives
        // there, and its compiletf runs once).
        let (site, first_call) = vpi_api::systf_site(self, name, span);

        let is_func = entry.tf_type == vpi::SYS_FUNC;
        let ret_width = if is_func {
            let _active = ActiveSimGuard::enter(self);
            vpi_sysfunc_width(&entry)
        } else {
            0
        };

        // Resolve the arguments BEFORE the frame is pushed: building a handle
        // evaluates expressions, which can itself invoke a nested $systf.
        let arg_handles: Vec<VpiHandle> = args.iter().map(|a| self.vpi_arg_handle(a)).collect();

        static NEXT_FRAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let frame = Arc::new(VpiSystfFrame {
            id: NEXT_FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            parent: ACTIVE_SYSTF.with(|slot| slot.borrow().clone()),
            name: name.to_string(),
            args: arg_handles,
            ret: Mutex::new(SystfReturn::Running(None)),
            ret_width,
            tf_type: entry.tf_type,
            func_type: entry.func_type,
            site,
        });
        let active_frame = ActiveSystf::enter(Arc::clone(&frame));

        // Foreign code may read what the design wrote to a file.
        self.flush_file_writes();
        let worker = self.vpi_worker_context();
        let sim = std::ptr::from_mut(self);
        let _active = ActiveSimGuard::enter(sim);
        // SAFETY: self is parked at sim until this loan is dropped, and
        // foreign entry points take the loan guard before borrowing it.
        let loan = unsafe { SimLoan::new(sim, worker) };
        type TfFn = extern "C" fn(*mut libc::c_char) -> libc::c_int;
        // compiletf runs once per call instance, just before that instance's
        // first calltf: xezim has no separate compile phase to run it in.
        if entry.compiletf != 0 && first_call {
            let f: TfFn = unsafe { std::mem::transmute(entry.compiletf as *const ()) };
            f(entry.user_data as *mut libc::c_char);
        }
        let f: TfFn = unsafe { std::mem::transmute(entry.calltf as *const ()) };
        f(entry.user_data as *mut libc::c_char);
        drop(loan);
        drop(active_frame);
        self.vpi_drain_worker_cb_requests();

        let result = std::mem::replace(
            &mut *frame.ret.lock().unwrap_or_else(|err| err.into_inner()),
            SystfReturn::Finished,
        );
        if !is_func {
            return None;
        }
        // A function that never deposited a value returns 0, as the LRM's own
        // system functions do.
        let mut v = match result {
            SystfReturn::Running(Some(value)) => value,
            _ => Value::zero(ret_width.max(1)),
        };
        if entry.func_type == vpi::REAL_FUNC {
            v.is_real = true;
        } else if entry.func_type == vpi::SIZED_SIGNED_FUNC {
            v.is_signed = true;
        }
        Some(v)
    }

    pub(super) fn vpi_systf_registered(&self, name: &str) -> bool {
        self.vpi_systf_entry(name).is_some()
    }

    pub(super) fn vpi_sysfunc_ret_width(&self, name: &str) -> u32 {
        self.vpi_systf_entry(name)
            .map_or(32, |entry| vpi_sysfunc_width(&entry))
    }

    pub(super) fn vpi_systf_is_func(&self, name: &str) -> bool {
        self.vpi_systf_entry(name)
            .is_some_and(|entry| entry.tf_type == vpi::SYS_FUNC)
    }

    fn vpi_systf_entry(&self, name: &str) -> Option<VpiSystf> {
        self.vpi_systfs
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .entries
            .get(name)
            .copied()
    }
}

pub fn vpi_systf_registered(name: &str) -> bool {
    ACTIVE_SIMULATOR.with(|cell| !cell.get().is_null())
        && with_vpi_systfs("vpi_systf_registered", |state| state.entries.contains_key(name))
            .unwrap_or(false)
}

pub fn vpi_sysfunc_ret_width(name: &str) -> u32 {
    let entry = with_vpi_systfs("vpi_sysfunc_ret_width", |state| {
        state.entries.get(name).copied()
    })
    .flatten();
    entry.map_or(32, |entry| vpi_sysfunc_width(&entry))
}

pub fn vpi_systf_is_func(name: &str) -> bool {
    ACTIVE_SIMULATOR.with(|cell| !cell.get().is_null())
        && with_vpi_systfs("vpi_systf_is_func", |state| {
            state.entries.get(name).is_some_and(|entry| entry.tf_type == vpi::SYS_FUNC)
        })
        .unwrap_or(false)
}

/// Mirror of `s_vpi_error_info` (IEEE 1800-2017 §38.4).
#[repr(C)]
pub struct s_vpi_error_info {
    state: libc::c_int,
    level: libc::c_int,
    message: *mut libc::c_char,
    product: *mut libc::c_char,
    code: *mut libc::c_char,
    file: *mut libc::c_char,
    line: libc::c_int,
}

/// Report the last VPI diagnostic, and clear it. Returns the severity level,
/// or 0 when nothing has gone wrong since the previous call.
///
/// `error_info_p` may be NULL — callers often use `vpi_chk_error(NULL)` purely
/// as a "did anything fail?" probe.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn vpi_chk_error(error_info_p: *mut s_vpi_error_info) -> libc::c_int {
    let taken = VPI_LAST_ERROR.with(|c| c.borrow_mut().take());
    let Some((level, msg)) = taken else { return 0 };
    if !error_info_p.is_null() {
        let info = unsafe { &mut *error_info_p };
        info.state = vpi::RUN_STATE;
        info.level = level;
        info.message = vpi_err_scratch(&msg);
        info.product = b"xezim\0".as_ptr() as *mut libc::c_char;
        info.code = b"\0".as_ptr() as *mut libc::c_char;
        // §38.3: every string field points at a string. An error has no
        // source file, so `file` is empty rather than NULL: cocotb logs
        // `file` and `product` as C strings, and a NULL `file` crashed it
        // on the first error it checked.
        info.file = b"\0".as_ptr() as *mut libc::c_char;
        info.line = 0;
    }
    level
}

fn vpi_err_scratch(s: &str) -> *mut libc::c_char {
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    BUF.with(|cell| {
        let mut b = cell.borrow_mut();
        b.clear();
        b.extend_from_slice(s.as_bytes());
        b.push(0);
        b.as_mut_ptr() as *mut libc::c_char
    })
}

/// Load each `--vpi-lib` and run its `vlog_startup_routines`, the standard
/// entry point for a VPI module (IEEE 1800-2017 §38.2).
pub(crate) fn vpi_run_startup_routines(libs: &mut Vec<Library>, paths: &[String]) {
    for path in paths {
        // SAFETY: loading a dynamic library is inherently unsafe; the handle
        // is kept alive for the simulator's lifetime.
        let lib = match unsafe { Library::new(path) } {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[VPI] failed to load '{}': {}", path, e);
                continue;
            }
        };
        type StartupFn = unsafe extern "C" fn();
        // `vlog_startup_routines` is a NULL-terminated array of function
        // pointers, not a function.
        let routines: *const Option<StartupFn> =
            match unsafe { lib.get::<*const Option<StartupFn>>(b"vlog_startup_routines\0") } {
                Ok(sym) => *sym,
                Err(_) => {
                    eprintln!(
                        "[VPI] '{}' has no vlog_startup_routines; nothing to register",
                        path
                    );
                    libs.push(lib);
                    continue;
                }
            };
        if routines.is_null() {
            libs.push(lib);
            continue;
        }
        let mut i = 0isize;
        loop {
            let slot = unsafe { *routines.offset(i) };
            match slot {
                Some(f) => unsafe { f() },
                None => break,
            }
            i += 1;
        }
        libs.push(lib);
    }
}

/// Free a VPI handle.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_free_object(handle: *mut libc::c_void) -> libc::c_int {
    // §38.24: 1 on SUCCESS, 0 on failure. This returned 0 unconditionally, so
    // every free reported failure even though the handle was released — which
    // is what made cocotb log "Attempting to free root iterator failed!" after
    // a perfectly good root scan.
    if VpiHandle::take_raw(handle).is_some() || is_one_shot_id(handle) {
        1
    } else {
        0
    }
}

/// Get a VPI property value. Returns `vpiUndefined` (-1) for a property
/// xezim does not model, rather than a plausible-looking 0.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_get(property: libc::c_int, handle: *mut libc::c_void) -> libc::c_int {
    // vpiTimeUnit / vpiTimePrecision are answered BEFORE the handle is
    // dereferenced: they are simulation-wide, and a NULL `obj` is the standard
    // way to ask for the whole simulation's value. Deref-first returned
    // `vpiUndefined` (-1) for them, and a consumer that reads the result as a
    // base-10 exponent then believes the timebase is 1e-1 s — which is exactly
    // how cocotb reported "simulator precision of 1e-1" and made every `Timer`
    // unrepresentable.
    if property == vpi::TIME_UNIT || property == vpi::TIME_PRECISION {
        // A module handle answers with that module's own timeunit /
        // timeprecision (#206); NULL, or any other object, with the
        // simulation's — the finest precision in the design.
        let module_def = vpi_lookup(handle)
            .filter(|h| h.kind == VpiKind::Module)
            .map(|h| h.def_name.clone());
        let exponents = with_vpi_worker_state(
            "vpi_get",
            |worker| worker.metadata.timescale(module_def.as_deref()),
            |sim| match &module_def {
                Some(def) => sim.reported_timescale_exp(def),
                None => {
                    let exp = secs_to_exp(sim.module.tick_s);
                    (exp, exp)
                }
            },
        );
        return exponents
            .map(|(unit, prec)| if property == vpi::TIME_UNIT { unit } else { prec })
            .unwrap_or(vpi::UNDEFINED);
    }
    if handle.is_null() && property == vpi_save::SAVE_RESTART_ID {
        return vpi_save::new_id();
    }
    if matches!(
        property,
        vpi_coverage::ASSERT_COVERAGE..=vpi_coverage::TOGGLE_COVERAGE
            | vpi_coverage::COVERED | vpi_coverage::COVERED_MAX | vpi_coverage::COVERED_COUNT
    ) {
        let resolved = vpi_lookup(handle);
        if !handle.is_null() && resolved.is_none() {
            return vpi::UNDEFINED;
        }
        return try_active_sim("vpi_get", |sim| {
            vpi_coverage::vpi_get_property(sim, property, resolved.as_deref())
        })
        .flatten()
        .unwrap_or(vpi::UNDEFINED);
    }
    let Some(h) = vpi_lookup(handle) else {
        // §36.10.1, §38.2, §38.6: an error returns vpiUndefined and is
        // reported by vpi_chk_error. (vpiTimeUnit/vpiTimePrecision and
        // vpiSaveRestartID above are the NULL-handle exceptions.)
        vpi_error(
            vpi::ERROR,
            format!("vpi_get({property}): null or invalid handle"),
        );
        return vpi::UNDEFINED;
    };
    let h = h.as_ref();
    if let VpiKind::SchedEvent(event) = h.kind {
        return match property {
            vpi::TYPE => vpi::SCHED_EVENT,
            vpi::SCHEDULED => with_vpi_worker_state(
                "vpi_get",
                |worker| event.is_pending(worker.owner, &worker.puts),
                |sim| event.is_pending(sim.vpi_model_id, &sim.vpi_puts),
            )
            .unwrap_or(false) as libc::c_int,
            _ => vpi::UNDEFINED,
        };
    }
    if h.kind == VpiKind::Thread {
        return vpi_threads::get(property, h);
    }
    // §37.3: this property is available for source and compiled designs.
    if property == vpi::DEF_NET_TYPE && h.kind == VpiKind::Module {
        return with_vpi_worker_state(
            "vpi_get",
            |worker| worker.metadata.default_net_type(h.inst_idx),
            |sim| vpi_model::default_net_type(&sim.module, h.inst_idx),
        )
        .flatten()
        .unwrap_or(vpi::UNDEFINED);
    }
    // VPI object model (vpi_model.rs): the properties of every object it
    // knows, including the declared type.
    let model = match vpi_model::get_static(property, h) {
        Some(v) => Some(v),
        None if !matches!(
            h.kind,
            VpiKind::SysTfCall | VpiKind::UserSystf | VpiKind::Constant | VpiKind::Iterator
        ) =>
        {
            try_active_sim("vpi_get", |sim| vpi_model::get(sim, property, h)).flatten()
        }
        None => None,
    };
    if let Some(v) = model {
        return v;
    }
    if property == vpi::TYPE {
        return h.type_code;
    }
    if property == vpi::DIRECTION {
        return h.direction;
    }
    // Properties of the objects `vpi_api` adds (systf, timing objects,
    // packed-arena memory words).
    if let Some(v) = vpi_api::get_property(property, h) {
        return v;
    }
    // vpiFuncType of a system function call is its `sysfunctype`.
    if h.kind == VpiKind::SysTfCall {
        return match property {
            vpi::SIZE => h.width as libc::c_int,
            vpi::FUNC_TYPE => systf_frame(h.frame)
                .map(|f| f.func_type)
                .unwrap_or(vpi::UNDEFINED),
            _ => vpi::UNDEFINED,
        };
    }
    if h.kind == VpiKind::Constant {
        let w = h.width as libc::c_int;
        return match property {
            vpi::SIZE => w,
            vpi::SIGNED => i32::from(h.value.as_ref().is_some_and(|v| v.is_signed)),
            vpi::SCALAR => i32::from(w == 1),
            vpi::VECTOR => i32::from(w > 1),
            _ => vpi::UNDEFINED,
        };
    }
    // A module or an iterator has no width, sign or scalar-ness.
    if property == vpi::DIRECTION {
        return match h.kind {
            VpiKind::Port | VpiKind::Signal => h.direction,
            _ => vpi::UNDEFINED,
        };
    }
    match h.kind {
        VpiKind::Module | VpiKind::Iterator | VpiKind::Callback => return vpi::UNDEFINED,
        // vpiSize of a memory is its number of words; of a slice, its bits.
        VpiKind::Memory | VpiKind::Slice if property == vpi::SIZE => return h.width as libc::c_int,
        _ => {}
    }
    let sig_id = h.signal_id;
    try_active_sim("vpi_get", |sim| {
        let width = sim.signal_widths.get(sig_id).copied().unwrap_or(32) as libc::c_int;
        match property {
            vpi::SIZE => width,
            vpi::SIGNED => i32::from(sim.signal_signed.get(sig_id).copied().unwrap_or(false)),
            vpi::SCALAR => i32::from(width == 1),
            vpi::VECTOR => i32::from(width > 1),
            _ => vpi::UNDEFINED,
        }
    })
    .unwrap_or(vpi::UNDEFINED)
}

/// Base-10 exponent of a seconds value, as VPI reports time unit/precision.
/// Mirrors `Simulator::secs_to_exp`, which is a private associated fn.
pub(super) fn secs_to_exp(s: f64) -> libc::c_int {
    if s <= 0.0 {
        -9
    } else {
        s.log10().round() as libc::c_int
    }
}

/// Store `s` into the thread-local string scratch as a NUL-terminated C
/// string and return a pointer to it.
pub(super) fn vpi_str_scratch(s: &str) -> *mut libc::c_char {
    VPI_STR_SCRATCH.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        buf.extend_from_slice(s.as_bytes());
        buf.push(0);
        buf.as_mut_ptr() as *mut libc::c_char
    })
}

/// Read the current simulation time.
///
/// For a pending `vpiSchedEvent`, xezim returns the due time in global
/// simulation units as an extension consistent with §38.13 time-queue queries.
/// `time_p->type` chooses the requested representation:
/// - `vpiSimTime`: fill `high`/`low` and also mirror into `real`
/// - `vpiScaledRealTime`: fill `real` and also mirror into `high`/`low`
#[unsafe(no_mangle)]
pub(crate) extern "C" fn vpi_get_time(object: *mut libc::c_void, time_p: *mut s_vpi_time) {
    if time_p.is_null() {
        return;
    }

    let event = if object.is_null() {
        None
    } else {
        vpi_lookup(object).and_then(|h| match h.kind {
            VpiKind::SchedEvent(event) => Some(event),
            _ => None,
        })
    };
    let now = with_vpi_worker_state(
        "vpi_get_time",
        |worker| {
            let tick = || worker.metadata.tick();
            match event {
                Some(event) => event.time_or(worker.owner, &worker.puts, tick),
                None => tick(),
            }
        },
        |sim| {
            event.map_or(sim.time, |event| {
                event.time_or(sim.vpi_model_id, &sim.vpi_puts, || sim.time)
            })
        },
    )
    .unwrap_or(0);
    let requested = unsafe { std::ptr::addr_of!((*time_p).type_).read_unaligned() };
    let type_ = match requested {
        vpi::SCALED_REAL_TIME | vpi::SIM_TIME | vpi::SUPPRESS_TIME => requested,
        _ => vpi::SIM_TIME,
    };
    unsafe {
        time_p.write_unaligned(s_vpi_time {
            type_,
            high: (now >> 32) as u32,
            low: now as u32,
            real: now as f64,
        });
    }
}

// ============================================================================
// VPI/DPI surface
// ============================================================================
// The functions below are the minimum subset of IEEE 1800 §35 (DPI) and
// §38 (VPI) needed for standard DPI/VPI libraries to compile and link
// against xezim. They are intentionally simple — each does exactly what
// the VPI/DPI interface specifies. Symbols not exercised are stubbed.
//
// Naming matches the C standard exactly; every function is `#[no_mangle]
// pub extern "C"` so it lands in the simulator's symbol table and is
// resolvable by `dlsym` when DPI imports fire.

// --- vpi_get_vlog_info ------------------------------------------------------
//
// VPI callers call this once at startup to discover the tool name + version.
// We hand back the argv stored by Simulator::set_args and static product and
// version strings. The argv table stays valid until set_args replaces it.
//
// `info_p` must be allocated by the caller; we fill it in place.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn vpi_get_vlog_info(info_p: *mut s_vpi_vlog_info) -> libc::c_int {
    if info_p.is_null() {
        return 0;
    }
    let args = with_vpi_worker_state(
        "vpi_get_vlog_info",
        |worker| (worker.argc, worker.argv.load(Ordering::Relaxed)),
        Simulator::vpi_arg_table,
    );
    let (argc, argv) = args.unwrap_or((0, std::ptr::null_mut()));
    // The caller may pass an uninitialized C output record.
    unsafe {
        info_p.write(s_vpi_vlog_info {
            argc,
            argv,
            product: c"xezim".as_ptr().cast_mut(),
            version: concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *mut libc::c_char,
        });
    }
    i32::from(args.is_some())
}

// --- vpi_release_handle -----------------------------------------------------
//
// Used by VPI code paths; semantically equivalent to `vpi_free_object`.
// We just delegate to the existing free function.
/// Release a VPI handle; semantically equivalent to [`vpi_free_object`].
#[unsafe(no_mangle)]
pub extern "C" fn vpi_release_handle(handle: *mut libc::c_void) -> libc::c_int {
    vpi_free_object(handle)
}

// --- svDpiVersion -----------------------------------------------------------
//
// Returns the DPI version string. Used for log banners and to
// decide which DPI features are available.
#[unsafe(no_mangle)]
pub extern "C" fn svDpiVersion() -> *const libc::c_char {
    // Static C string — no lifetime concerns.
    b"1800-2017\0".as_ptr() as *const libc::c_char
}

// --- svGetScopeFromName -----------------------------------------------------
//
// Returns an opaque handle to the named scope (a module, package, or
// interface instance). DPI code calls this with scope names (e.g. `pkg`,
// `top.dut`). We cache the handles in a HashMap so the same scope always
// returns the same pointer (svSetScope+svGetScope rely on this for equality).
//
// If the scope name is not found we still return a non-null handle
// with a new opaque ID — synthetic scopes work for round-tripping
// through `svGetNameFromScope`.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn svGetScopeFromName(name: *const libc::c_char) -> *mut libc::c_void {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    let name_str = unsafe { std::ffi::CStr::from_ptr(name) }
        .to_string_lossy()
        .trim()
        .to_string();

    try_active_dpi("svGetScopeFromName", |sim| {
        sim.dpi_scopes.get_or_insert(&name_str)
    })
    .unwrap_or(std::ptr::null_mut())
}

// --- svGetNameFromScope -----------------------------------------------------
//
// Recovers the scope name from a handle. DPI code round-trips scope handles
// through this when emitting diagnostics.
#[unsafe(no_mangle)]
pub extern "C" fn svGetNameFromScope(scope: *mut libc::c_void) -> *const libc::c_char {
    try_active_dpi("svGetNameFromScope", |sim| {
        let Some(name) = sim.dpi_scopes.name(scope) else {
            return std::ptr::null();
        };
        // UVM releases this C string with libc free.
        let bytes = name.as_bytes();
        let n = if bytes.contains(&0) { 0 } else { bytes.len() };
        // SAFETY: malloc gives owned storage of n + 1 bytes, including the NUL.
        unsafe {
            let buf = libc::malloc(n + 1).cast::<u8>();
            if buf.is_null() {
                return std::ptr::null();
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, n);
            *buf.add(n) = 0;
            buf.cast::<libc::c_char>()
        }
    })
    .unwrap_or(std::ptr::null())
}

// --- svGetScope -------------------------------------------------------------
//
// Returns the currently-active scope set by `svSetScope`. Used when an import
// is called and the DPI runtime needs to know "where am I?".
#[unsafe(no_mangle)]
pub extern "C" fn svGetScope() -> *mut libc::c_void {
    ACTIVE_SCOPE.with(|cell| cell.get())
}

// --- svSetScope -------------------------------------------------------------
//
// Updates the currently-active scope. xezim's exec_dpi_import_call
// sets the scope to the import's declaration site before invoking the
// C function, then restores the previous value on the way out.
#[unsafe(no_mangle)]
pub extern "C" fn svSetScope(scope: *mut libc::c_void) -> *mut libc::c_void {
    if !scope.is_null()
        && try_active_dpi("svSetScope", |sim| sim.dpi_scopes.name(scope).is_some()) != Some(true)
    {
        return std::ptr::null_mut();
    }
    ACTIVE_SCOPE.with(|cell| cell.replace(scope))
}

// --- svGetTime / svGetTimeUnit / svGetTimePrecision -------------------------
//
// The time queries for DPI code (#206). A scope naming a module definition or
// an instance path answers with that module's timescale; NULL answers with the
// simulation's (its finest precision). Exponents are powers of ten in seconds
// (-9 = 1 ns), as `vpi_get(vpiTimeUnit, ...)` reports them.

fn dpi_scope_timescale(sim: &Simulator, scope: *mut libc::c_void) -> Option<(i32, i32)> {
    if scope.is_null() {
        let exp = secs_to_exp(sim.module.tick_s);
        return Some((exp, exp));
    }
    let name = sim.dpi_scopes.name(scope)?;
    let rel = vpi_strip_top(sim, name);
    let def = if rel.is_empty() || name == sim.module.name {
        sim.module.name.clone()
    } else if let Some(inst) = sim.instance_by_path(&rel) {
        inst.def_name.to_string()
    } else if sim.module.module_timescale_exp.contains_key(name) {
        name.to_owned()
    } else {
        sim.module.name.clone()
    };
    Some(sim.reported_timescale_exp(&def))
}

#[unsafe(no_mangle)]
pub(crate) extern "C" fn svGetTimeUnit(
    scope: *mut libc::c_void,
    time_unit: *mut i32,
) -> libc::c_int {
    if time_unit.is_null() {
        return -1;
    }
    match try_active_dpi("svGetTimeUnit", |sim| dpi_scope_timescale(sim, scope)).flatten() {
        Some((u, _)) => {
            unsafe { *time_unit = u };
            0
        }
        None => -1,
    }
}

#[unsafe(no_mangle)]
pub(crate) extern "C" fn svGetTimePrecision(
    scope: *mut libc::c_void,
    time_precision: *mut i32,
) -> libc::c_int {
    if time_precision.is_null() {
        return -1;
    }
    match try_active_dpi("svGetTimePrecision", |sim| dpi_scope_timescale(sim, scope)).flatten() {
        Some((_, p)) => {
            unsafe { *time_precision = p };
            0
        }
        None => -1,
    }
}

/// Current simulation time. `time->type` selects the form: `vpiSimTime`
/// fills `high`/`low` with simulation ticks, `vpiScaledRealTime` fills
/// `real` in the scope's time unit.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn svGetTime(scope: *mut libc::c_void, time: *mut s_vpi_time) -> libc::c_int {
    if time.is_null() {
        return -1;
    }
    let Some((ticks, tick_s, unit)) = try_active_dpi("svGetTime", |sim| {
        dpi_scope_timescale(sim, scope).map(|(unit, _)| (sim.time, sim.module.tick_s, unit))
    })
    .flatten() else {
        return -1;
    };
    let type_ = unsafe { std::ptr::addr_of!((*time).type_).read_unaligned() };
    if type_ == vpi::SCALED_REAL_TIME {
        unsafe {
            std::ptr::addr_of_mut!((*time).real).write_unaligned(ticks as f64 * tick_s / 10f64.powi(unit));
        }
    } else {
        unsafe {
            std::ptr::addr_of_mut!((*time).type_).write_unaligned(vpi::SIM_TIME);
            std::ptr::addr_of_mut!((*time).high).write_unaligned((ticks >> 32) as u32);
            std::ptr::addr_of_mut!((*time).low).write_unaligned(ticks as u32);
        }
    }
    0
}

// --- Multichannel descriptors and output (#205) -----------------------------
//
// vpi_mcd_open/close/flush/name share the channel table `$fopen` uses, so a
// descriptor opened from C can be written from SystemVerilog and the other way
// round. vpi_mcd_printf is C-variadic, so it lives in vpi_printf_shim.c, which
// formats the text and hands the file channels to xezim_vpi_mcd_write.

#[unsafe(no_mangle)]
pub(crate) extern "C" fn vpi_mcd_open(name: *const libc::c_char) -> u32 {
    if name.is_null() {
        return 0;
    }
    let path = unsafe { std::ffi::CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    try_active_sim("vpi_mcd_open", |sim| {
        sim.open_file_path(&path, true, "w").to_u64().unwrap_or(0) as u32
    })
    .unwrap_or(0)
}

/// Closes the file channels in `mcd`; bit 0 (stdout) stays open. Returns 0.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_close(mcd: u32) -> u32 {
    let files = mcd & !1;
    if files == 0 {
        return 0;
    }
    try_active_sim("vpi_mcd_close", |sim| {
        sim.close_channels(files as i32);
        0
    })
    .unwrap_or(mcd)
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_flush(mcd: u32) -> libc::c_int {
    if mcd == 0 {
        return 0;
    }
    try_active_sim("vpi_mcd_flush", |sim| {
        sim.flush_channels(mcd as i32);
        0
    })
    .unwrap_or(1)
}

thread_local! {
    static VPI_MCD_NAME: RefCell<std::ffi::CString> = RefCell::new(std::ffi::CString::default());
}

/// The file name behind the lowest channel set in `cd` ("stdout" for bit 0),
/// or NULL for a channel that is not open. Valid until the next call.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_name(cd: u32) -> *mut libc::c_char {
    if cd == 0 {
        return std::ptr::null_mut();
    }
    let bit = cd.trailing_zeros() as i32;
    let name = if bit == 0 {
        Some("stdout".to_string())
    } else {
        try_active_sim("vpi_mcd_name", |sim| sim.mcd_names.get(&bit).cloned()).flatten()
    };
    match name {
        Some(n) => VPI_MCD_NAME.with(|c| {
            *c.borrow_mut() = std::ffi::CString::new(n).unwrap_or_default();
            c.borrow().as_ptr() as *mut libc::c_char
        }),
        None => std::ptr::null_mut(),
    }
}

/// Backend of `vpi_mcd_printf` for the file channels in `mcd` (the shim
/// prints bit 0 itself, next to `vpi_printf`).
#[unsafe(no_mangle)]
pub(crate) extern "C" fn xezim_vpi_mcd_write(
    mcd: u32,
    buf: *const libc::c_char,
    len: libc::c_int,
) -> libc::c_int {
    let files = mcd & !1;
    if buf.is_null() || len <= 0 || files == 0 {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(buf as *const u8, len as usize) };
    let text = String::from_utf8_lossy(bytes).into_owned();
    try_active_sim("vpi_mcd_printf", |sim| {
        sim.write_channels(files as i32, &text);
        len
    })
    .unwrap_or(0)
}

/// Flushes the simulator's output: stdout and every open file. Returns 0.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_flush() -> libc::c_int {
    try_active_sim("vpi_flush", |sim| {
        sim.flush_channels(0);
        0
    })
    .unwrap_or(0)
}

/// 1 when both handles refer to the same object, else 0.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_compare_objects(a: *mut libc::c_void, b: *mut libc::c_void) -> libc::c_int {
    if a.is_null() || b.is_null() {
        return 0;
    }
    if a == b {
        return 1;
    }
    let (Some(x), Some(y)) = (vpi_lookup(a), vpi_lookup(b)) else {
        return 0;
    };
    if x.kind == VpiKind::Iterator {
        return 0;
    }
    i32::from(
        x.kind == y.kind
            && x.signal_id == y.signal_id
            && x.inst_idx == y.inst_idx
            && x.lsb == y.lsb
            && x.width == y.width
            && x.full_name == y.full_name,
    )
}

/// `vpi_get` with a 64-bit result.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_get64(property: libc::c_int, handle: *mut libc::c_void) -> i64 {
    i64::from(vpi_get(property, handle))
}

#[cfg(test)]
mod vpi_safety_tests {
    use super::*;

    /// A parked nested callback lets workers read values and metadata and
    /// report errors while its outer callback holds a borrow (§38).
    #[test]
    fn worker_can_read_metadata_of_a_parked_nested_callback() {
        let mut sim = crate::simulate(
            "`default_nettype none\nmodule child; endmodule\n\
             `default_nettype tri0\nmodule top; child u(); logic [7:0] sample; endmodule",
            0,
        )
        .unwrap();
        sim.set_args(&["xezim".into(), "+worker_metadata".into()]);
        let top = vpi_module_handle(&sim, -1).addr();
        let child = vpi_module_handle(&sim, 0).addr();
        let signal_id = *sim.signal_name_to_id.get("sample").unwrap();
        let mut slice = VpiHandle::signal(signal_id, vpi::REG, "sample[7:4]", "top.sample[7:4]");
        slice.kind = VpiKind::Slice;
        slice.lsb = 4;
        slice.width = 4;
        let slice = slice.into_raw().addr();
        let packed_id = sim.packed.admit(1, 32, false, false, (31, 0)).unwrap();
        let packed = VpiHandle::signal(packed_id, vpi::REG, "packed[0]", "top.packed[0]")
            .into_raw()
            .addr();
        let worker_context = sim.vpi_worker_context();
        let sim_ptr = std::ptr::from_mut(&mut sim);
        // SAFETY: sim stays parked until the loan is dropped. The owner
        // takes the loan guard before touching it.
        let outer = unsafe { SimLoan::new(sim_ptr, worker_context) };
        let outer_use = LoanUse::own(sim_ptr).unwrap();

        // SAFETY: outer_use excludes other borrows during these updates.
        let sim_access = unsafe { &mut *sim_ptr };
        sim_access.set_sim_time(11);
        sim_access.vpi_mark_slot_started();
        sim_access.signal_table[signal_id] = Value::from_u64(0xa5, 8);
        let worker_context = sim_access.vpi_worker_context();
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let phase = try_vpi_worker_phase(|worker| {
                let tick = worker.metadata.tick();
                (tick, worker.metadata.slot_started(tick))
            });
            let mut info = s_vpi_vlog_info {
                argc: 0,
                argv: std::ptr::null_mut(),
                product: std::ptr::null_mut(),
                version: std::ptr::null_mut(),
            };
            let success = vpi_get_vlog_info(&mut info);
            let arg = (success == 1 && info.argc == 2 && !info.argv.is_null())
                .then(|| unsafe { std::ffi::CStr::from_ptr(*info.argv.add(1)).to_owned() });
            let net_type =
                |handle| vpi_get(vpi::DEF_NET_TYPE, std::ptr::without_provenance_mut(handle));
            let read_int = |handle| {
                let mut value = s_vpi_value {
                    format: vpi::INT_VAL,
                    value: s_vpi_value_union { integer: 0 },
                };
                unsafe {
                    vpi_get_value(std::ptr::without_provenance_mut(handle), &mut value);
                    (value.format == vpi::INT_VAL).then(|| value.value.integer)
                }
            };
            vpi_error(vpi::ERROR, "parked worker diagnostic".into());
            let error = vpi_chk_error(std::ptr::null_mut());
            let (mut value, mut delay) = (
                s_vpi_value {
                    format: vpi::INT_VAL,
                    value: s_vpi_value_union { integer: 6 },
                },
                s_vpi_time {
                    type_: vpi::SIM_TIME,
                    high: 0,
                    low: 4,
                    real: 0.0,
                },
            );
            let event = unsafe {
                vpi_put_value(
                    std::ptr::without_provenance_mut(packed),
                    &mut value,
                    &mut delay,
                    vpi::INERTIAL_DELAY | vpi::RETURN_EVENT,
                )
            };
            let pending = vpi_get(vpi::SCHEDULED, event);
            vpi_get_time(event, &mut delay);
            unsafe {
                vpi_put_value(
                    event,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    vpi::CANCEL_EVENT,
                );
            }
            sender
                .send((
                    phase,
                    arg,
                    net_type(top),
                    net_type(child),
                    error,
                    read_int(slice),
                    read_int(packed),
                    (pending, delay.low),
                ))
                .unwrap();
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let held = loans();
            if PHASE_WAITERS.load(Ordering::Relaxed) != 0 {
                break;
            }
            drop(held);
            assert!(
                std::time::Instant::now() < deadline,
                "worker did not wait for the phase"
            );
            std::thread::yield_now();
        }
        // SAFETY: the simulator is parked during the nested loan, and
        // reentry takes the loan guard.
        let nested = unsafe { SimLoan::new(sim_ptr, worker_context) };
        // This borrow must mark the inner invocation, even while the same
        // thread still holds its outer borrow.
        let nested_use = LoanUse::own(sim_ptr).unwrap();
        drop(nested_use);

        let result = receiver.recv_timeout(std::time::Duration::from_secs(5));
        drop(nested);
        drop(outer_use);
        drop(outer);
        worker.join().unwrap();
        vpi_free_object(std::ptr::without_provenance_mut(top));
        vpi_free_object(std::ptr::without_provenance_mut(child));
        vpi_free_object(std::ptr::without_provenance_mut(slice));
        vpi_free_object(std::ptr::without_provenance_mut(packed));
        assert_eq!(
            result.unwrap(),
            (
                Some((11, true)),
                Some(c"+worker_metadata".to_owned()),
                vpi_model::c::TRI0,
                vpi_model::c::NONE_NET,
                vpi::ERROR,
                Some(10),
                Some(31),
                (1, 15),
            )
        );
    }

    #[test]
    fn vpi_handle_rejects_double_free_and_stale_deref() {
        let raw = VpiHandle::constant(Value::from_u64(42, 32)).into_raw();
        assert!(VpiHandle::is_live(raw));
        let handle = vpi_lookup(raw).unwrap();
        assert_eq!(vpi_free_object(raw), 1);
        assert_eq!(handle.value.as_ref().and_then(Value::to_u64), Some(42));
        assert!(!VpiHandle::is_live(raw));
        assert!(vpi_lookup(raw).is_none());
        assert_eq!(vpi_free_object(raw), 0);
        assert!(vpi_scan(raw).is_null());
    }

    #[test]
    fn try_active_sim_rejects_reentrant_borrow_and_guard_restores_state() {
        let mut sim = crate::simulate("module tb; endmodule", 0).expect("elaborate");
        let sim_ptr = &mut sim as *mut Simulator;
        let _active = ActiveSimGuard::enter(sim_ptr);
        let outer = try_active_sim("outer", |sim| {
            let nested = try_active_sim("nested", |_| 123);
            assert!(nested.is_none());
            // A nested foreign call installing ActiveSimGuard resets borrow tracking.
            let _nested_guard = ActiveSimGuard::enter(sim as *mut Simulator);
            assert_eq!(try_active_sim("foreign_reentry", |_| 456), Some(456));
            789
        });
        assert_eq!(outer, Some(789));
        // After outer finishes, SimBorrowGuard has cleared ACTIVE_SIM_BORROWED.
        assert_eq!(try_active_sim("after", |_| 1), Some(1));
    }

    #[test]
    fn vpi_time_request_uses_only_the_selected_payload() {
        let mut time = s_vpi_time { type_: vpi::SIM_TIME, high: 1, low: 2, real: 3.5 };
        let ticks = unsafe { s_vpi_time::read_request(&time) }.unwrap();
        assert_eq!((ticks.type_, ticks.high, ticks.low, ticks.real), (vpi::SIM_TIME, 1, 2, 0.0));
        time.type_ = vpi::SCALED_REAL_TIME;
        let scaled = unsafe { s_vpi_time::read_request(&time) }.unwrap();
        assert_eq!(
            (scaled.type_, scaled.high, scaled.low, scaled.real),
            (vpi::SCALED_REAL_TIME, 0, 0, 3.5),
        );
    }

    #[test]
    fn nested_vpi_callback_keeps_worker_out_of_dpi_context() {
        let mut sim = crate::simulate("module tb; endmodule", 0).expect("elaborate");
        let ptr = &mut sim as *mut Simulator;
        let _active = ActiveSimGuard::enter(ptr);
        {
            let _worker = SimBorrowGuard::enter(true);
            let _nested = ActiveSimGuard::enter(ptr);
            assert_eq!(try_active_dpi("worker", |_| 42), None);
        }
        assert_eq!(try_active_dpi("owner", |_| 42), Some(42));
    }
}
