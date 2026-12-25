//! VPI threads (IEEE 1800-2023 §37.44): cbStartOfThread and cbEndOfThread
//! (§38.36.1) and the `vpiThread` handles they pass.
//!
//! A thread is a process the scheduler knows by a process id: an initial
//! procedure, an always procedure that runs as a process, or a branch of a
//! fork. An always procedure xezim compiled into its edge or combinational
//! tables has no process of its own and so no thread object.
//!
//! A thread has one handle, made when a callback first reports it and freed
//! after its cbEndOfThread routines have returned: the standard makes every
//! handle to an ended thread invalid.
use super::*;
use libc::{c_int, c_void};

pub(super) const VPI_THREAD: c_int = 647;
const VPI_PARENT: c_int = 81;
const VPI_ACTIVE: c_int = 49;

/// A new handle for thread `pid`.
fn thread_handle(pid: usize) -> *mut c_void {
    let mut h = VpiHandle::signal(pid, VPI_THREAD, "", "");
    h.kind = VpiKind::Thread;
    h.into_raw()
}

/// `vpi_get` of a thread.
pub(super) fn get(property: c_int, h: &VpiHandle) -> c_int {
    match property {
        vpi::TYPE => VPI_THREAD,
        VPI_ACTIVE => try_active_sim("vpi_get", |sim| c_int::from(sim.current_pid == h.signal_id))
            .unwrap_or(vpi::UNDEFINED),
        _ => vpi::UNDEFINED,
    }
}

/// `vpi_handle` from a thread: `vpiParent` is the thread that forked it.
pub(super) fn relation(type_: c_int, h: &VpiHandle) -> *mut c_void {
    if type_ != VPI_PARENT {
        return std::ptr::null_mut();
    }
    try_active_sim("vpi_handle", |sim| {
        sim.process_parents.get(&h.signal_id).copied()
    })
    .flatten()
    .map_or(std::ptr::null_mut(), thread_handle)
}

/// `vpi_iterate(vpiThread, thread)`: the live threads it forked.
pub(super) fn iterate(type_: c_int, h: &VpiHandle) -> *mut c_void {
    if type_ != VPI_THREAD {
        return std::ptr::null_mut();
    }
    let children = try_active_sim("vpi_iterate", |sim| {
        let mut c = sim
            .parent_children
            .get(&h.signal_id)
            .cloned()
            .unwrap_or_default();
        c.sort_unstable();
        c
    })
    .unwrap_or_default();
    if children.is_empty() {
        return std::ptr::null_mut();
    }
    vpi_make_iterator(
        children
            .into_iter()
            .map(|pid| {
                let mut c = VpiHandle::signal(pid, VPI_THREAD, "", "");
                c.kind = VpiKind::Thread;
                c
            })
            .collect(),
    )
}

impl Simulator {
    /// cbStartOfThread for the procedures that exist when simulation starts.
    pub(super) fn vpi_static_threads_started(&mut self) {
        let pids: Vec<usize> = self.process_origin.keys().copied().collect();
        self.vpi_threads_started(pids);
    }

    /// cbStartOfThread for the processes just created, in creation order.
    #[cold]
    #[inline(never)]
    pub(super) fn vpi_threads_started(&mut self, pids: impl IntoIterator<Item = usize>) {
        let mut pids: Vec<usize> = pids.into_iter().collect();
        pids.sort_unstable();
        for pid in pids {
            self.vpi_thread_event(vpi_cb::CB_START_OF_THREAD, pid);
        }
    }

    /// cbEndOfThread for the live processes of `pids`, before their state is
    /// released: the routine can still ask for the thread's parent.
    #[cold]
    #[inline(never)]
    pub(super) fn vpi_threads_ended(&mut self, pids: impl IntoIterator<Item = usize>) {
        let mut pids: Vec<usize> = pids
            .into_iter()
            .filter(|pid| {
                !self.finished_pids.contains(pid)
                    && !self.killed_pids.contains(pid)
                    && (self.process_parents.contains_key(pid)
                        || self.process_origin.contains_key(pid))
            })
            .collect();
        pids.sort_unstable();
        for pid in pids {
            self.vpi_thread_event(vpi_cb::CB_END_OF_THREAD, pid);
            if let Some(raw) = self.vpi_cb.thread_handles.remove(&pid) {
                VpiHandle::take_raw(std::ptr::with_exposed_provenance_mut(raw));
                self.vpi_cb_sync_mask();
            }
        }
    }

    fn vpi_thread_event(&mut self, reason: c_int, pid: usize) {
        if !self.vpi_cb_wants_thread(reason, pid) {
            return;
        }
        let raw = match self.vpi_cb.thread_handles.get(&pid) {
            Some(&raw) => std::ptr::with_exposed_provenance_mut(raw),
            None => {
                let raw = thread_handle(pid);
                self.vpi_cb
                    .thread_handles
                    .insert(pid, raw.expose_provenance());
                self.vpi_cb_sync_mask();
                raw
            }
        };
        self.vpi_fire_thread(reason, pid, raw);
    }
}
