//! VPI save and restart: cbStartOfSave, cbEndOfSave, cbStartOfRestart and
//! cbEndOfRestart (IEEE 1800-2023 §38.36.3), with the application data of
//! `vpi_put_data` (§38.31) and `vpi_get_data` (§38.9).
//!
//! The data and the restart callbacks are part of the checkpoint file: the
//! run that restarts may be another process. A callback routine is written
//! as its library's contents digest with its offset there, and as its symbol
//! when it is exported; a restart looks for it in the libraries it loaded,
//! and reports and drops one it cannot find. `user_data` is written as the
//! number it holds, normally the id `vpi_get(vpiSaveRestartID, NULL)` gave.
use super::*;
use libc::{c_char, c_int, c_void};
use std::collections::BTreeMap;

pub(super) const SAVE_RESTART_ID: c_int = 62;
pub(super) const SAVE_RESTART_LOCATION: c_int = 63;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Idle,
    Save,
    Restart,
}

/// The save or restart in progress.
#[derive(Default)]
pub(super) struct VpiSaveState {
    phase: Phase,
    path: String,
    last_id: c_int,
    data: BTreeMap<c_int, Vec<u8>>,
    /// How much of each id's data a restart has read.
    read: HashMap<c_int, usize>,
}

/// The VPI part of a checkpoint file.
#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct SavedVpi {
    data: BTreeMap<c_int, Vec<u8>>,
    callbacks: Vec<SavedCallback>,
}

/// A cbStartOfRestart or cbEndOfRestart registration.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct SavedCallback {
    reason: c_int,
    user_data: u64,
    /// The routine's exported name, when it has one.
    symbol: Option<String>,
    library: String,
    /// `file_digest` of the library, and the routine's offset from its base.
    digest: u64,
    offset: u64,
}

/// Where a routine's code is.
struct Location {
    symbol: Option<String>,
    library: String,
    base: usize,
}

#[cfg(unix)]
fn locate(address: usize) -> Option<Location> {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: `dladdr` only compares the address with the loaded objects.
    let found = unsafe { libc::dladdr(address as *const c_void, &mut info) };
    if found == 0 || info.dli_fname.is_null() {
        return None;
    }
    // SAFETY: `dladdr` filled these with NUL-terminated strings of a loaded
    // object.
    let text = |p: *const c_char| {
        unsafe { std::ffi::CStr::from_ptr(p) }
            .to_string_lossy()
            .into_owned()
    };
    Some(Location {
        symbol: (!info.dli_sname.is_null() && info.dli_saddr as usize == address)
            .then(|| text(info.dli_sname)),
        library: text(info.dli_fname),
        base: info.dli_fbase as usize,
    })
}

#[cfg(not(unix))]
fn locate(_: usize) -> Option<Location> {
    None
}

fn file_digest(path: &str) -> Option<u64> {
    use std::hash::Hasher as _;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(&std::fs::read(path).ok()?);
    Some(h.finish())
}

/// The bases of the loaded libraries whose contents have a given digest.
struct Libraries(Vec<(String, usize, Option<u64>)>);

impl Libraries {
    fn base_of(&mut self, digest: u64) -> Option<usize> {
        self.0
            .iter_mut()
            .find_map(|(path, base, d)| {
                let d = *d.get_or_insert_with(|| file_digest(path).unwrap_or(0));
                (d == digest).then_some(*base)
            })
    }
}

/// An address inside `lib`, to find its path and base with.
fn anchor(lib: &Library, symbols: &[&str]) -> Option<usize> {
    symbols.iter().find_map(|name| {
        // SAFETY: the symbol's address is taken, never used as a value.
        unsafe { lib.get::<*const c_void>(format!("{name}\0").as_bytes()) }
            .ok()
            .map(|s| unsafe { *(&s as *const _ as *const *const c_void) } as usize)
    })
}

impl Simulator {
    /// The restart callbacks and data to write with a checkpoint.
    fn vpi_saved(&self) -> SavedVpi {
        let mut digests: HashMap<String, Option<u64>> = HashMap::default();
        let mut callbacks = Vec::new();
        for (reason, rtn, user_data) in self.vpi_restart_cbs() {
            let saved = locate(rtn).and_then(|at| {
                let digest = *digests
                    .entry(at.library.clone())
                    .or_insert_with(|| file_digest(&at.library));
                Some(SavedCallback {
                    reason,
                    user_data: user_data as u64,
                    symbol: at.symbol,
                    digest: digest?,
                    library: at.library,
                    offset: (rtn - at.base) as u64,
                })
            });
            match saved {
                Some(cb) => callbacks.push(cb),
                None => vpi_error(
                    vpi::ERROR,
                    "a restart callback is not in a loaded library; it is not saved".into(),
                ),
            }
        }
        SavedVpi {
            data: self.vpi_cb.save.data.clone(),
            callbacks,
        }
    }

    /// Begin a save: cbStartOfSave, whose routines may call `vpi_put_data`.
    pub(super) fn vpi_save_start(&mut self, path: &str) {
        *self.vpi_cb.save = VpiSaveState {
            phase: Phase::Save,
            path: path.to_string(),
            ..Default::default()
        };
        self.vpi_fire_plain(vpi_cb::CB_START_OF_SAVE);
    }

    /// What the VPI adds to the checkpoint so far.
    pub(super) fn vpi_save_state(&self) -> SavedVpi {
        self.vpi_saved()
    }

    /// The checkpoint is written: cbEndOfSave. Returns what the VPI adds to
    /// the checkpoint when the routines changed it.
    pub(super) fn vpi_save_written(&mut self, written: &SavedVpi) -> Option<SavedVpi> {
        self.vpi_fire_plain(vpi_cb::CB_END_OF_SAVE);
        let now = self.vpi_saved();
        (now != *written).then_some(now)
    }

    /// The save has ended, or failed.
    pub(super) fn vpi_save_end(&mut self) {
        *self.vpi_cb.save = VpiSaveState::default();
    }

    /// Begin a restart from a checkpoint already read: register its restart
    /// callbacks and run cbStartOfRestart.
    pub(super) fn vpi_restart_start(&mut self, path: &str, saved: SavedVpi) {
        *self.vpi_cb.save = VpiSaveState {
            phase: Phase::Restart,
            path: path.to_string(),
            data: saved.data,
            ..Default::default()
        };
        self.vpi_register_restart_cbs(saved.callbacks);
        self.vpi_fire_plain(vpi_cb::CB_START_OF_RESTART);
    }

    /// The state is the checkpoint's: only the restart callbacks stay
    /// registered (§38.36.3), then cbEndOfRestart runs.
    pub(super) fn vpi_restart_done(&mut self) {
        self.vpi_remove_cbs_for_restart();
        self.vpi_fire_plain(vpi_cb::CB_END_OF_RESTART);
        *self.vpi_cb.save = VpiSaveState::default();
    }

    fn vpi_register_restart_cbs(&mut self, callbacks: Vec<SavedCallback>) {
        if callbacks.is_empty() {
            return;
        }
        let symbols: Vec<&str> = callbacks
            .iter()
            .filter_map(|c| c.symbol.as_deref())
            .chain(["vlog_startup_routines"])
            .collect();
        let mut libraries = Libraries(
            self.dpi_libraries
                .iter()
                .filter_map(|lib| locate(anchor(lib, &symbols)?))
                .map(|at| (at.library, at.base, None))
                .collect(),
        );
        let have = self.vpi_restart_cbs();
        for cb in &callbacks {
            let by_name = || {
                let name = cb.symbol.as_deref()?;
                self.dpi_libraries.iter().find_map(|l| anchor(l, &[name]))
            };
            let rtn = libraries
                .base_of(cb.digest)
                .map(|base| base + cb.offset as usize)
                .or_else(by_name);
            let Some(rtn) = rtn else {
                vpi_error(
                    vpi::ERROR,
                    format!(
                        "restart callback {} of '{}' was not found in a loaded library; it is dropped",
                        cb.symbol.as_deref().unwrap_or("routine"),
                        cb.library
                    ),
                );
                continue;
            };
            let user_data = cb.user_data as usize;
            if !have.contains(&(cb.reason, rtn, user_data)) {
                self.vpi_add_restart_cb(cb.reason, rtn, user_data);
            }
        }
    }
}

/// `vpi_get(vpiSaveRestartID, NULL)`: a new id for one application's data.
/// `vpiUndefined` outside a save.
pub(super) fn new_id() -> c_int {
    try_active_sim("vpi_get", |sim| {
        let s = &mut sim.vpi_cb.save;
        if s.phase != Phase::Save {
            return None;
        }
        s.last_id += 1;
        Some(s.last_id)
    })
    .flatten()
    .unwrap_or_else(|| {
        vpi_error(
            vpi::ERROR,
            "vpi_get(vpiSaveRestartID): only available while a save is in progress".into(),
        );
        vpi::UNDEFINED
    })
}

/// `vpi_get_str(vpiSaveRestartLocation, NULL)`: the checkpoint file.
pub(super) fn location() -> Option<String> {
    try_active_sim("vpi_get_str", |sim| {
        let s = &sim.vpi_cb.save;
        (s.phase != Phase::Idle).then(|| s.path.clone())
    })
    .flatten()
}

/// §38.31: add data to the checkpoint being written. Callable only from a
/// cbStartOfSave or cbEndOfSave routine, with an id `vpi_get` returned in
/// this save. Returns the number of bytes written, 0 on an error.
///
/// # Safety
/// `data_loc` must point at `num_bytes` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vpi_put_data(
    id: c_int,
    data_loc: *mut c_char,
    num_bytes: c_int,
) -> c_int {
    let done = try_active_sim("vpi_put_data", |sim| -> Result<c_int, &'static str> {
        let s = &mut sim.vpi_cb.save;
        if s.phase != Phase::Save {
            return Err("only callable from a cbStartOfSave or cbEndOfSave routine");
        }
        if !(1..=s.last_id).contains(&id) {
            return Err("the id is not one vpi_get(vpiSaveRestartID, NULL) returned in this save");
        }
        if data_loc.is_null() || num_bytes <= 0 {
            return Err("needs a data address and a byte count above 0");
        }
        // SAFETY: the caller's contract.
        let bytes =
            unsafe { std::slice::from_raw_parts(data_loc.cast::<u8>(), num_bytes as usize) };
        s.data.entry(id).or_default().extend_from_slice(bytes);
        Ok(num_bytes)
    });
    report("vpi_put_data", id, done)
}

/// §38.9: read data back from the checkpoint a restart uses, each call going
/// on where the last one for `id` ended. Callable only from a
/// cbStartOfRestart or cbEndOfRestart routine. Asking for more than is left
/// is a warning: the rest of the buffer is filled with 0. Returns the number
/// of saved bytes read, 0 on an error.
///
/// # Safety
/// `data_loc` must point at `num_bytes` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vpi_get_data(
    id: c_int,
    data_loc: *mut c_char,
    num_bytes: c_int,
) -> c_int {
    let mut short = false;
    let done = try_active_sim("vpi_get_data", |sim| -> Result<c_int, &'static str> {
        let s = &mut *sim.vpi_cb.save;
        if s.phase != Phase::Restart {
            return Err("only callable from a cbStartOfRestart or cbEndOfRestart routine");
        }
        let Some(data) = s.data.get(&id) else {
            return Err("the checkpoint holds no data for this id");
        };
        if data_loc.is_null() || num_bytes <= 0 {
            return Err("needs a data address and a byte count above 0");
        }
        let at = s.read.entry(id).or_default();
        let wanted = num_bytes as usize;
        let left = &data[*at..];
        let n = wanted.min(left.len());
        // SAFETY: the caller's contract; `n <= wanted`.
        unsafe {
            std::ptr::copy_nonoverlapping(left.as_ptr(), data_loc.cast::<u8>(), n);
            std::ptr::write_bytes(data_loc.cast::<u8>().add(n), 0, wanted - n);
        }
        *at += n;
        short = n < wanted;
        Ok(n as c_int)
    });
    if short {
        vpi_error(
            vpi::WARNING,
            format!("vpi_get_data(id {id}): fewer bytes are left than were asked for"),
        );
    }
    report("vpi_get_data", id, done)
}

fn report(routine: &str, id: c_int, done: Option<Result<c_int, &'static str>>) -> c_int {
    match done {
        Some(Ok(n)) => n,
        Some(Err(msg)) => {
            vpi_error(vpi::ERROR, format!("{routine}(id {id}): {msg}"));
            0
        }
        None => 0,
    }
}
