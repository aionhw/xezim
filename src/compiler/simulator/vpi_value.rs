//! VPI value access (IEEE 1800 §38.16 and §38.34).
use super::vpi_put_queue::{VpiPutQueue, VpiScheduledEvent};
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(super) struct PutTarget {
    id: usize,
    slice: Option<(u32, u32)>,
}

impl PutTarget {
    fn new(h: &VpiHandle) -> Self {
        Self {
            id: h.signal_id,
            slice: (h.kind == VpiKind::Slice).then_some((h.lsb, h.width)),
        }
    }

    fn splice(self, sim: &Simulator, value: Value) -> Option<Value> {
        match self.slice {
            Some((lsb, width)) => vpi_slice_write(sim, self.id, lsb, width, &value),
            None => Some(value),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct PendingPut {
    pub(super) target: PutTarget,
    value: Value,
    /// `XEZIM_DEPOSIT_STICKY`: this put is a deposit onto an `inout`/net, so
    /// the applied value stays as a pull-strength contribution.
    sticky: bool,
    pub(super) batch_with_zero_delay_puts: bool,
}

pub(super) struct VpiDelayedPut<'a> {
    pub(super) queue: &'a VpiPutQueue,
    pub(super) sequence: &'a mut u64,
    pub(super) owner: u64,
    pub(super) now: u64,
}

impl VpiDelayedPut<'_> {
    fn enqueue(
        self,
        target: PutTarget,
        value: Value,
        sticky: bool,
        due: u64,
        flags: libc::c_int,
        return_event: bool,
    ) -> *mut libc::c_void {
        // §38.34: limit cancellation to this target and the affected ticks.
        let first_tick = match flags {
            vpi::INERTIAL_DELAY => Some(0),
            vpi::TRANSPORT_DELAY => due.checked_add(1),
            _ => None,
        };
        let key = (due, *self.sequence);
        *self.sequence += 1;
        self.queue.insert(
            key,
            PendingPut {
                target,
                value,
                sticky,
                batch_with_zero_delay_puts: flags == vpi::INERTIAL_DELAY && due == self.now,
            },
            first_tick,
        );
        if !return_event {
            return std::ptr::null_mut();
        }
        let mut event = VpiHandle::signal(0, vpi::SCHED_EVENT, "", "");
        event.kind = VpiKind::SchedEvent(VpiScheduledEvent {
            owner: self.owner,
            key,
        });
        event.into_raw()
    }
}

impl Simulator {
    pub(super) fn restore_vpi_puts(&mut self, previous_seq: u64, live_queue: VpiPutQueue) {
        // A VPI library can still hold event handles across $restart.
        self.vpi_put_seq = self.vpi_put_seq.max(previous_seq);
        live_queue.restore_from(&self.vpi_puts, || {
            if let Some(clock) = &self.vpi_worker_metadata {
                clock.set_tick(self.time);
                clock.set_started_slot(self.vpi_slot_started);
                clock.set_read_only(self.vpi_in_read_only());
            }
        });
        self.vpi_puts = live_queue;
    }

    #[inline]
    pub(super) fn next_vpi_put_time(&self) -> Option<u64> {
        self.vpi_puts.next_time()
    }

    #[inline]
    pub(super) fn vpi_put_due(&self) -> bool {
        self.next_vpi_put_time().is_some_and(|tick| tick <= self.time)
    }

    pub(super) fn apply_due_vpi_puts(&mut self) -> bool {
        // At maturity these writes have no owning HDL process (§9.4.2).
        let was_no_writer = std::mem::replace(&mut self.edge_exec_no_writer, true);
        let mut applied = false;
        let first_new = self.vpi_put_seq;
        let mut rearmed = 0;
        while !self.finished
            && !self.zero_delay_defer_pending
            && let Some((key, put)) = self.vpi_puts.pop_due(self.time, None)
        {
            // Callbacks may schedule another pass at the same time.
            if key.1 >= first_new && !self.continue_vpi_put_pass(&mut rearmed) {
                break;
            }
            if !put.batch_with_zero_delay_puts {
                applied |= deposit_target(self, put.target, put.value, put.sticky);
                continue;
            }

            // A synchronisation callback can enqueue several zero-delay inertial
            // deposits at once. Commit that group before invoking any watcher.
            self.vpi_committing_put_batch = true;
            applied |= deposit_target(self, put.target, put.value, put.sticky);
            while let Some((key, put)) = self.vpi_puts.pop_due(self.time, Some(key.0)) {
                if key.1 >= first_new && !self.continue_vpi_put_pass(&mut rearmed) {
                    break;
                }
                applied |= deposit_target(self, put.target, put.value, put.sticky);
            }
            self.vpi_committing_put_batch = false;
            self.vpi_vc_after_put_batch();
        }
        self.edge_exec_no_writer = was_no_writer;
        applied
    }

    pub(super) fn continue_vpi_put_pass(&mut self, passes: &mut u64) -> bool {
        if self.finished || self.zero_delay_defer_pending {
            return false;
        }
        *passes += 1;
        if self.stall_limit > 0 && *passes > self.stall_limit {
            eprintln!(
                "[xezim][error] simulation STALLED at time {} — delayed VPI puts keep re-arming (XEZIM_STALL_LIMIT={}).",
                self.time, self.stall_limit
            );
            self.abort_run();
        }
        !self.finished
    }
}

fn put_due_time(sim: &mut Simulator, h: &VpiHandle, time: &s_vpi_time) -> Option<u64> {
    let delay = match time.type_ {
        vpi::SIM_TIME => vpi_cb::time_to_ticks(time, 1.0),
        vpi::SCALED_REAL_TIME if time.real.is_finite() && time.real >= 0.0 => {
            let unit = vpi_model::put_timeunit(sim, h);
            let tick = secs_to_exp(sim.module.tick_s);
            let ticks = crate::elaborate::scale_pow10(time.real, unit - tick).round();
            if ticks >= u64::MAX as f64 {
                return None;
            }
            ticks as u64
        }
        _ => return None,
    };
    sim.time.checked_add(delay)
}

/// Read a signal value via VPI.
///
/// On any failure — bad handle, out-of-range signal, or a format xezim
/// cannot supply — sets `value_p->format` to `vpiSuppressVal` and writes
/// nothing else. IEEE 1800-2017 §38.16 makes that the caller's only way
/// to detect the failure, and `vpi_get_value` returns `void`, so there is
/// nowhere else to say so.
///
/// This used to handle exactly two formats and silently ignore the rest.
/// `vpiVectorVal` was among the ignored ones, which is the format
/// HDL backdoor read routines use: `vpi_get_value` returned success having
/// written nothing into the caller's buffer.
/// Read a VPI object's value (§38.16).
///
/// # Safety
/// `handle` must be NULL or a live `VpiHandle` pointer; `value_p` must be
/// NULL or point to a writable `s_vpi_value`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vpi_get_value(handle: *mut libc::c_void, value_p: *mut s_vpi_value) {
    if value_p.is_null() {
        return;
    }
    let vp = unsafe { &mut *value_p };
    let Some(h) = vpi_lookup(handle) else {
        vpi_error(vpi::ERROR, "vpi_get_value: null handle".into());
        vp.format = vpi::SUPPRESS_VAL;
        return;
    };
    let h = h.as_ref();
    // VPI object model (vpi_model.rs): expressions, constants, and the
    // objects that have no value.
    if matches!(h.kind, VpiKind::Obj | VpiKind::Scope) || h.type_code == vpi_model::c::NAMED_EVENT {
        let _ = try_active_sim("vpi_get_value", |sim| vpi_model::get_value(sim, h, vp));
        return;
    }
    // A constant argument carries its own value and needs no simulator.
    if h.kind == VpiKind::Constant {
        let ok = match &h.value {
            Some(v) => fill_vpi_value(v, 0, Some(h.type_code), vp),
            None => false,
        };
        if !ok {
            vpi_error(
                vpi::ERROR,
                format!(
                    "vpi_get_value: cannot supply format {} for a constant",
                    vp.format
                ),
            );
            vp.format = vpi::SUPPRESS_VAL;
        }
        return;
    }
    // Modules, memories, iterators and call handles have no readable value.
    if matches!(
        h.kind,
        VpiKind::Module
            | VpiKind::Iterator
            | VpiKind::Memory
            | VpiKind::SysTfCall
            | VpiKind::UserSystf
            | VpiKind::ModPath
            | VpiKind::Tchk
            | VpiKind::InterModPath
            | VpiKind::Thread
            | VpiKind::Callback
            | VpiKind::SchedEvent(_)
    ) {
        vpi_error(
            vpi::ERROR,
            "vpi_get_value: this object has no readable value".into(),
        );
        vp.format = vpi::SUPPRESS_VAL;
        return;
    }
    let sig_id = h.signal_id;

    // A flat handle already identifies its storage. Strength queries also
    // need driver metadata, and a name-only handle still needs resolution.
    let worker_read = if sig_id != usize::MAX && vp.format != vpi_api::vc::STRENGTH_VAL {
        try_vpi_worker_cell(sig_id).map(|(value, now)| {
            value.is_some_and(|value| {
                let value = if h.kind == VpiKind::Slice {
                    vpi_slice_value(&value, h)
                } else {
                    value
                };
                fill_vpi_value(&value, now, Some(h.type_code), vp)
            })
        })
    } else {
        None
    };
    let ok = worker_read
        .or_else(|| {
            try_active_sim("vpi_get_value", |sim| {
                let val = if h.kind == VpiKind::Slice {
                    match vpi_slice_read(sim, h) {
                        Some(v) => v,
                        None => return false,
                    }
                } else if sig_id == usize::MAX {
                    let rel = vpi_strip_top(sim, &h.full_name);
                    match sim.get_signal_value_by_name(rel) {
                        Some(v) => v,
                        None => return false,
                    }
                } else {
                    match vpi_api::cell_value(sim, sig_id) {
                        Some(v) => v,
                        None => return false,
                    }
                };
                let current_time = sim.time;
                // vpiStrengthVal reports the driving strength of a net.
                if sig_id != usize::MAX {
                    vpi_api::set_strength_hint(sim, sig_id, h.type_code, vp.format);
                }
                let ok = fill_vpi_value(&val, current_time, Some(h.type_code), vp);
                vpi_api::clear_strength_hint();
                ok
            })
        })
        .unwrap_or(false);

    if !ok {
        // vpiSuppressVal is the only failure channel this function has, and a
        // caller that never checks `format` needs vpi_chk_error to notice.
        vpi_error(
            vpi::ERROR,
            format!("vpi_get_value: cannot supply format {}", vp.format),
        );
        vp.format = vpi::SUPPRESS_VAL;
    }
}

/// Render `val` into `vp` using `vp.format`. Returns false when the
/// format cannot be supplied; the caller then sets `vpiSuppressVal`.
///
/// Shared by `vpi_get_value` and the value-change dispatcher, so a
/// callback sees its trigger object's value in exactly the format a
/// direct read would have produced.
pub(super) fn fill_vpi_value(
    val: &Value,
    _current_time: u64,
    obj_type_code: Option<libc::c_int>,
    vp: &mut s_vpi_value,
) -> bool {
    {
        // vpiObjTypeVal: the simulator picks the object's natural format
        // and reports which one it chose in `format` (§38.15).
        let mut format = vp.format;
        if format == vpi::OBJ_TYPE_VAL {
            format = vpi_api::obj_type_format(val, obj_type_code);
            vp.format = format;
        }
        // §38.15: a real object is converted to an integer, rounded as
        // §6.12.2 specifies, for every format but vpiRealVal and vpiStringVal.
        let rounded;
        let val = if val.is_real && !vpi_api::format_keeps_real(format) {
            rounded = vpi_api::real_to_integer(val);
            &rounded
        } else {
            val
        };

        match format {
            vpi::INT_VAL => {
                // PLI_INT32: the low 32 bits, X/Z read as 0, a signed value
                // sign-extended. Callers that need the full width must use
                // vpiVectorVal; vpiSize tells them whether they do.
                let n = if val.is_signed {
                    val.to_i64().unwrap_or(0) as u64
                } else {
                    val.to_u64().unwrap_or(0)
                };
                vp.value.integer = (n & 0xFFFF_FFFF) as u32 as libc::c_int;
            }
            vpi::REAL_VAL => vp.value.real = val.to_f64(),
            vpi::SCALAR_VAL => {
                vp.value.scalar = match val.get_bit_code(0) {
                    0 => vpi::SCALAR_0,
                    1 => vpi::SCALAR_1,
                    2 => vpi::SCALAR_X,
                    _ => vpi::SCALAR_Z,
                };
            }
            vpi::VECTOR_VAL => {
                let ptr = VPI_VEC_SCRATCH.with(|cell| {
                    let mut buf = cell.borrow_mut();
                    value_to_vecval(val, &mut buf);
                    buf.as_mut_ptr()
                });
                vp.value.vector = ptr;
            }
            vpi::BIN_STR_VAL => vp.value.str = vpi_str_scratch(&vpi_radix_string(val, 1)),
            vpi::OCT_STR_VAL => vp.value.str = vpi_str_scratch(&vpi_api::radix_string_xz(val, 3)),
            vpi::HEX_STR_VAL => vp.value.str = vpi_str_scratch(&vpi_api::radix_string_xz(val, 4)),
            vpi::DEC_STR_VAL => vp.value.str = vpi_str_scratch(&val.to_dec_string()),
            vpi::STRING_VAL if val.is_real => {
                vp.value.str = vpi_str_scratch(&vpi_api::real_string(val.to_f64()))
            }
            vpi::STRING_VAL => vp.value.str = vpi_str_scratch(&val.to_sv_string()),
            vpi::TIME_VAL => {
                let t = val.to_u64().unwrap_or(0);
                let ptr = VPI_TIME_SCRATCH.with(|cell| {
                    let mut slot = cell.borrow_mut();
                    *slot = s_vpi_time {
                        type_: vpi::SIM_TIME,
                        high: (t >> 32) as u32,
                        low: (t & 0xFFFF_FFFF) as u32,
                        // §37 vpiTimeVal: `.real` must describe the SAME value
                        // as high/low (the value being read, `t`), not the sim
                        // clock. Using `current_time` made the record
                        // self-inconsistent (a `time` var holding 42 read at
                        // tick 5 reported real=5).
                        real: t as f64,
                    };
                    cell.as_ptr()
                });
                vp.value.time = ptr;
            }
            vpi::SUPPRESS_VAL => {} // caller explicitly wants no value
            // vpiStrengthVal, the short/long/shortreal formats and the raw
            // formats; false for anything unknown.
            other => return vpi_api::fill_extra_format(val, obj_type_code, other, vp),
        }
        true
    }
}

/// Decode a C value for a signal of the specified width and signedness.
/// The caller ensures the selected payload is available for the format.
unsafe fn decode_put_value(
    vp: &s_vpi_value,
    w: u32,
    is_signed: bool,
    dest_real: bool,
) -> Result<Value, String> {
    // §38.34 disallows vpiStringVal on real variables and real nets.
    if vp.format == vpi::STRING_VAL && dest_real {
        return Err("vpi_put_value: vpiStringVal is illegal on a real target".into());
    }
    // A format we cannot decode writes NOTHING. The old code fell
    // through to "read the current value and write it back", which
    // looks like a successful no-op and hides the unsupported format.
    let value = match vp.format {
        vpi::INT_VAL => {
            // PLI_INT32 is signed; widen through i64 so a negative
            // integer sign-extends into a wider signal.
            let ival = unsafe { vp.value.integer } as i64;
            let mut v = Value::from_u64(ival as u64, w);
            v.is_signed = is_signed;
            v
        }
        vpi::REAL_VAL => Value::from_f64(unsafe { vp.value.real }),
        vpi::SCALAR_VAL => {
            let mut v = Value::zero(w);
            let code = match unsafe { vp.value.scalar } {
                // vpiL / vpiH are the weak 0 / 1 levels.
                vpi::SCALAR_0 | vpi_api::vc::SCALAR_L => 0,
                vpi::SCALAR_1 | vpi_api::vc::SCALAR_H => 1,
                vpi::SCALAR_X => 2,
                vpi::SCALAR_Z => 3,
                other => {
                    return Err(format!(
                        "vpi_put_value: unsupported vpiScalarVal code {}",
                        other
                    ));
                }
            };
            v.set_bit_code(0, code);
            v.is_signed = is_signed;
            v
        }
        vpi::VECTOR_VAL => {
            // Every word of the signal's width, and both aval and
            // bval, so X and Z survive a deposit. The old code read
            // only `vec[0].aval` for a signal of 64 bits or fewer —
            // dropping the upper word of anything wider than 32 —
            // masked X/Z away as `aval & !bval`, and capped the wide
            // path at four words (128 bits).
            let vec_ptr = unsafe { vp.value.vector };
            if vec_ptr.is_null() {
                return Err("vpi_put_value: vpiVectorVal with a null vector; ignored".into());
            }
            let num_words = (w as usize).div_ceil(32);
            let vec = unsafe { std::slice::from_raw_parts(vec_ptr, num_words) };
            vecval_to_value(vec, w, is_signed)
        }
        // §38.16 string payloads. cocotb writes 4-state values this way
        // (a `LogicArray` carrying x/z has no lossless integer form), so
        // without these every cocotb drive of a clock or reset was
        // rejected here and silently never reached the signal.
        vpi::BIN_STR_VAL
        | vpi::OCT_STR_VAL
        | vpi::HEX_STR_VAL
        | vpi::DEC_STR_VAL
        | vpi::STRING_VAL => {
            let sp = unsafe { vp.value.str };
            if sp.is_null() {
                return Err(format!(
                    "vpi_put_value: null string for format {}; ignored",
                    vp.format
                ));
            }
            let text = match unsafe { std::ffi::CStr::from_ptr(sp) }.to_str() {
                Ok(t) => t.trim(),
                Err(_) => {
                    return Err("vpi_put_value: string payload is not valid UTF-8; ignored".into());
                }
            };
            let mut v = match vp.format {
                vpi::BIN_STR_VAL => vpi_value_from_radix_str(text, 1, w),
                vpi::OCT_STR_VAL => vpi_value_from_radix_str(text, 3, w),
                vpi::HEX_STR_VAL => vpi_value_from_radix_str(text, 4, w),
                vpi::DEC_STR_VAL => match text.parse::<i64>() {
                    Ok(n) => Value::from_u64(n as u64, w),
                    Err(_) => {
                        return Err(format!(
                            "vpi_put_value: '{}' is not a decimal; ignored",
                            text
                        ));
                    }
                },
                // vpiStringVal: the payload is CHARACTERS, packed
                // right-aligned one byte per 8 bits.
                _ => {
                    let mut sv = Value::zero(w);
                    for (i, byte) in text.as_bytes().iter().rev().enumerate() {
                        for k in 0..8u32 {
                            let bit = i as u32 * 8 + k;
                            if bit >= w {
                                break;
                            }
                            sv.set_bit_code(bit as usize, ((byte >> k) & 1) as u8);
                        }
                    }
                    sv
                }
            };
            v.is_signed = is_signed;
            v
        }
        // vpiTimeVal, vpiStrengthVal, the short/long/shortreal formats and
        // the raw formats.
        other => match vpi_api::decode_extra_put(vp, other, w, is_signed) {
            Ok(v) => v,
            Err(msg) => {
                return Err(format!("vpi_put_value: {} (nothing written)", msg));
            }
        },
    };
    // §6.12.2 converts the value to the destination's real or integral type.
    Ok(vpi_api::fit_put_value(value, w, is_signed, dest_real))
}

const READ_ONLY_WRITE: &str =
    "vpi_put_value: writes are not allowed in the read-only synch region; ignored";

unsafe fn schedule_worker_put(
    h: &VpiHandle,
    value_p: *const s_vpi_value,
    time_p: *const s_vpi_time,
    flags: libc::c_int,
    return_event: bool,
) -> Option<Result<*mut libc::c_void, String>> {
    if !matches!(h.kind, VpiKind::Signal | VpiKind::Port | VpiKind::Slice)
        || h.type_code == vpi_model::c::NAMED_EVENT
        || h.signal_id == usize::MAX
    {
        return None;
    }
    try_vpi_worker_delay(h, |site, (width, signed, real), read_only| {
        let time = unsafe { s_vpi_time::read_request(time_p) }?;
        // Scaled times need the declaration's enclosing scope.
        if time.type_ != vpi::SIM_TIME {
            return None;
        }
        let sticky = vpi_api::sticky_net_deposits();
        // A sticky slice needs the parent port direction.
        if sticky && h.kind == VpiKind::Slice {
            return None;
        }
        Some((|| {
            if read_only {
                return Err(READ_ONLY_WRITE.into());
            }
            let vp = unsafe { value_p.as_ref() }
                .ok_or("vpi_put_value: null value_p with a write flag; ignored")?;
            let width = if h.kind == VpiKind::Slice {
                h.width
            } else {
                width
            };
            let value =
                unsafe { decode_put_value(vp, width, signed, real && h.kind != VpiKind::Slice) }?;
            let due = site
                .now
                .checked_add(vpi_cb::time_to_ticks(&time, 1.0))
                .ok_or("vpi_put_value: invalid delay time")?;
            Ok(site.enqueue(
                PutTarget::new(h),
                value,
                sticky && h.direction == vpi::INOUT,
                due,
                flags,
                return_event,
            ))
        })())
    })
    .flatten()
}

/// Write, force, release or schedule a deposit via VPI (§38.34).
///
/// # Safety
/// `handle` must be NULL or a live `VpiHandle` pointer; `value_p` and
/// `time_p` must be NULL or valid pointers for the requested operation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vpi_put_value(
    handle: *mut libc::c_void,
    value_p: *mut s_vpi_value,
    time_p: *mut s_vpi_time,
    flags: libc::c_int,
) -> *mut libc::c_void {
    let return_event = flags & vpi::RETURN_EVENT != 0;
    let flags = flags & !vpi::RETURN_EVENT;
    let delayed = matches!(
        flags,
        vpi::INERTIAL_DELAY | vpi::TRANSPORT_DELAY | vpi::PURE_TRANSPORT_DELAY
    );
    if handle.is_null() {
        if delayed || flags == vpi::CANCEL_EVENT {
            vpi_error(vpi::ERROR, "vpi_put_value: null handle".into());
        }
        return std::ptr::null_mut();
    }

    // Depositing into the call handle sets a system function's return value
    // (IEEE 1800-2017 §38.33). Handled before the simulator lookup because it
    // touches only the call frame.
    let Some(h) = vpi_lookup(handle) else {
        return std::ptr::null_mut();
    };
    let h = h.as_ref();
    if flags == vpi::CANCEL_EVENT {
        if let VpiKind::SchedEvent(event) = h.kind {
            match vpi_cancel_scheduled_event(event) {
                Some(true) => {
                    vpi_free_object(handle);
                }
                Some(false) => vpi_error(
                    vpi::ERROR,
                    "vpi_put_value: scheduled event belongs to another simulation".into(),
                ),
                None => {}
            }
        } else {
            vpi_error(vpi::ERROR, "vpi_put_value: expected a vpiSchedEvent".into());
        }
        return std::ptr::null_mut();
    }
    if h.kind == VpiKind::SysTfCall {
        if delayed {
            vpi_error(
                vpi::ERROR,
                "vpi_put_value: a $systf return value cannot be delayed".into(),
            );
            return std::ptr::null_mut();
        }
        if value_p.is_null() {
            vpi_error(
                vpi::ERROR,
                "vpi_put_value: null value on a $systf call".into(),
            );
            return std::ptr::null_mut();
        }
        let w = h.width.max(1);
        let vp = unsafe { &*value_p };
        let v = match vp.format {
            vpi::INT_VAL => Value::from_u64(unsafe { vp.value.integer } as i64 as u64, w),
            vpi::REAL_VAL => Value::from_f64(unsafe { vp.value.real }),
            vpi::VECTOR_VAL => {
                let ptr = unsafe { vp.value.vector };
                if ptr.is_null() {
                    vpi_error(
                        vpi::ERROR,
                        "vpi_put_value: null vector on a $systf call".into(),
                    );
                    return std::ptr::null_mut();
                }
                let words = (w as usize).div_ceil(32);
                vecval_to_value(unsafe { std::slice::from_raw_parts(ptr, words) }, w, false)
            }
            other => {
                vpi_error(
                    vpi::ERROR,
                    format!(
                        "vpi_put_value: format {} unsupported on a $systf call",
                        other
                    ),
                );
                return std::ptr::null_mut();
            }
        };
        vpi_put_systf_return(h.frame, v);
        return std::ptr::null_mut();
    }
    if h.kind == VpiKind::Constant {
        vpi_error(
            vpi::ERROR,
            "vpi_put_value: a vpiConstant argument is read-only".into(),
        );
        return std::ptr::null_mut();
    }

    if delayed
        && let Some(result) = unsafe { schedule_worker_put(h, value_p, time_p, flags, return_event) }
    {
        return result.unwrap_or_else(|error| {
            vpi_error(vpi::ERROR, error);
            std::ptr::null_mut()
        });
    }

    try_active_sim("vpi_put_value", |sim| {
        sim.vpi_drain_worker_cb_requests();
        // VPI object model (vpi_model.rs): objects with no writable value.
        if vpi_model::put_value_rejected(sim, h) {
            return std::ptr::null_mut();
        }
        if matches!(
            h.kind,
            VpiKind::Module
                | VpiKind::Iterator
                | VpiKind::Memory
                | VpiKind::Callback
                | VpiKind::SchedEvent(_)
        ) {
            vpi_error(
                vpi::ERROR,
                "vpi_put_value: this object has no value; ignored".into(),
            );
            return std::ptr::null_mut();
        }
        // §38.36.2: nothing may be written from a cbReadOnlySynch routine.
        if sim.vpi_in_read_only() {
            vpi_error(vpi::ERROR, READ_ONLY_WRITE.into());
            return std::ptr::null_mut();
        }
        let sig_id = h.signal_id;
        if matches!(
            h.kind,
            VpiKind::UserSystf
                | VpiKind::ModPath
                | VpiKind::Tchk
                | VpiKind::InterModPath
                | VpiKind::Thread
        ) {
            vpi_error(
                vpi::ERROR,
                "vpi_put_value: this object has no value; ignored".into(),
            );
            return std::ptr::null_mut();
        }

        if flags == vpi::RELEASE_FLAG && is_packed_id(sig_id) {
            // Nothing can force a packed-arena word, so there is nothing to release.
            return std::ptr::null_mut();
        }
        if flags == vpi::RELEASE_FLAG {
            // §4.4.2.2: this may end a loop that the late rounds stopped
            // (`note_late_overrides`).
            sim.override_stmts += 1;
            // §38.36.1 cbRelease, once the net has been re-driven.
            if sim.vpi_cb_mask != 0 {
                sim.vpi_queue_release(vpi_cb::CB_RELEASE, Some(sig_id));
            }
            let target = PutTarget::new(h);
            // Whole-net restoration overwrites deposits on unrelated bits.
            // A selected release handles its peers in c_release_bits.
            let names = sim.forced_net_names(sig_id);
            // Drop the deposited contribution on this port or selected bits.
            if !sim.sticky_net_deposits.is_empty() {
                let peers = vpi_api::port_net_peers(sim, sig_id);
                for &id in peers.as_deref().unwrap_or(std::slice::from_ref(&sig_id)) {
                    let changed = if let Some((lsb, width)) = target.slice {
                        sim.sticky_net_deposits.get_mut(&id).is_some_and(|dep| {
                            dep.copy_bits_from(lsb as usize, &Value::all_z(width), 0, width as usize)
                        })
                    } else {
                        sim.sticky_net_deposits.remove(&id).is_some()
                    };
                    if changed && id != sig_id {
                        sim.redrive_released_signal(id);
                    }
                }
            }
            // §10.6.2: the release of a select lifts those bits only, under
            // each name of the net. One that leaves no bit forced, of a
            // signal nothing forced or of a net nothing drives, goes on
            // below as a release of the whole signal.
            let part = target
                .slice
                .and_then(|slice| sim.c_release_bits(sig_id, slice));
            if part == Some(false) {
                sim.redrive_released_signal(sig_id);
                sim.dirty_any = true;
                return std::ptr::null_mut();
            }
            // Release: lift the force and trigger settle.
            if part.is_none() {
                lift_net_force(sim, sig_id);
            } else {
                forget_force(sim, sig_id);
            }
            // Re-evaluate the continuous drivers of the released net.
            sim.redrive_released_signal(sig_id);
            // Release invalidates the event-edge assumption that a flop's
            // output still reflects its last sampled inputs. Re-arm only the
            // blocks whose clock/data/output depends on the released signal.
            sim.invalidate_edge_blocks_for_release(Some(sig_id));
            sim.dirty_any = true;
            if let Some(slice) = target.slice {
                sim.restore_undriven_bits(&names, slice);
            } else {
                sim.redrive_net_names(&names);
            }
            sim.resume_proc_assign(sig_id);
            return std::ptr::null_mut();
        }

        if value_p.is_null() {
            vpi_error(
                vpi::ERROR,
                "vpi_put_value: null value_p with a write flag; ignored".into(),
            );
            return std::ptr::null_mut();
        }
        let vp = unsafe { &*value_p };
        if delayed && vpi_api::cell_width(sim, sig_id).is_none() {
            vpi_error(vpi::ERROR, "vpi_put_value: invalid delayed target".into());
            return std::ptr::null_mut();
        }
        // A slice decodes at its own width, then splices back into its parent.
        let w = if h.kind == VpiKind::Slice {
            h.width
        } else {
            vpi_api::cell_width(sim, sig_id).unwrap_or(32)
        };
        let is_signed = vpi_api::cell_signed(sim, sig_id);

        let dest_real = h.kind != VpiKind::Slice && vpi_api::cell_real(sim, sig_id);
        let value = match unsafe { decode_put_value(vp, w, is_signed, dest_real) } {
            Ok(value) => value,
            Err(error) => {
                vpi_error(vpi::ERROR, error);
                return std::ptr::null_mut();
            }
        };
        // §38.34 lets a net's drivers take a deposit back. A testbench
        // modelling a board pin deposits onto an `inout` pad and expects the
        // level to survive while the design drives the other bits of the same
        // vector; with XEZIM_DEPOSIT_STICKY=1 the deposit stays as a
        // pull-strength contribution on the net. Only `inout` ports: an
        // internal net or a one-way port is a value the design owns, and a
        // deposit there must stay a plain overlapping write.
        let sticky = vpi_api::sticky_net_deposits()
            && (h.direction == vpi::INOUT
                || (h.kind == VpiKind::Slice
                    && vpi_direction_of(sim, &sim.name_for_id(sig_id)) == vpi::INOUT));
        let target = PutTarget::new(h);
        if delayed {
            let Some(due) = (unsafe { s_vpi_time::read_request(time_p) })
                .and_then(|t| put_due_time(sim, h, &t))
            else {
                vpi_error(vpi::ERROR, "vpi_put_value: invalid delay time".into());
                return std::ptr::null_mut();
            };
            return VpiDelayedPut {
                queue: &sim.vpi_puts,
                sequence: &mut sim.vpi_put_seq,
                owner: sim.vpi_model_id,
                now: sim.time,
            }
            .enqueue(target, value, sticky, due, flags, return_event);
        }

        if flags != vpi::FORCE_FLAG {
            if sim.sticky_dbg {
                eprintln!(
                    "[deposit] '{}' type={} dir={} sticky={}",
                    h.full_name, h.type_code, h.direction, sticky
                );
            }
            deposit_target(sim, target, value, sticky);
            return std::ptr::null_mut();
        }
        sim.override_stmts += 1;
        sim.note_late_override_hit(sig_id);
        // §10.6.2: a force of a select holds those bits only: the value to
        // publish is the signal's, with those bits forced.
        let part = match target.slice {
            Some(slice) if !is_packed_id(sig_id) => sim.c_force_bits(sig_id, slice, &value),
            _ => None,
        };
        let whole = part.is_none();
        let Some(value) = part.or_else(|| target.splice(sim, value)) else {
            return std::ptr::null_mut();
        };
        if is_packed_id(sig_id) {
            vpi_error(
                vpi::ERROR,
                "vpi_put_value: an element of a packed-arena memory cannot be forced".into(),
            );
            return std::ptr::null_mut();
        }

        // §6.12 and §38.34: a force uses the destination's shortreal precision.
        let value = if value.is_real && sim.shortreal_signals.contains(&sig_id) {
            sim.fit_value_to_signal(sig_id, &value)
        } else {
            value
        };
        if whole {
            lift_net_force(sim, sig_id);
            sim.force_active_ids.insert(sig_id);
        }
        // Record the force before publishing the write so sticky deposits
        // cannot fill any high-impedance bits of the forced value.
        sim.forced_signals.insert(sig_id, value.clone());
        // Write directly to signal_table (write_sig! skips forced signals).
        if sig_id < sim.signal_table.len() {
            // §10.6.2: what reads the signal takes the forced value.
            if sim.signal_table[sig_id] != value {
                sim.mark_dirty_id(sig_id);
                sim.dirty_any = true;
            }
            sim.signal_table[sig_id] = value.clone();
            sim.sync_mirror(sig_id);
            if sig_id < sim.signal_has_xz.len() {
                sim.signal_has_xz[sig_id] = if value.raw_bits().1 != 0 { 1u8 } else { 0u8 };
            }
            if sig_id < sim.signal_inline_bits.len() {
                let (v, x) = value.raw_bits();
                sim.signal_inline_bits[sig_id] = [v, x];
            }
            sim.after_signal_write(sig_id);
            // `--vpi-start-sampled-defaults`: a write before the time-0 slot.
            if let Some(w) = sim.start_of_simulation_writes.as_mut() {
                w.push((sig_id, target.slice));
            }
        }
        sim.ctl_note_external_write(sig_id);
        // §38.36.1 cbForce.
        if sim.vpi_cb_mask != 0 {
            sim.vpi_notify_override(vpi_cb::CB_FORCE, Some(sig_id));
        }

        std::ptr::null_mut()
    })
    .unwrap_or(std::ptr::null_mut())
}

/// §10.6.2, §23.3.3.7: lift the force on signal `id`, for a force or a
/// release from C code, and release those made through the other names of its
/// net, which a port connection joins to it.
pub(super) fn lift_net_force(sim: &mut Simulator, id: usize) {
    for &peer in vpi_api::port_net_peers(sim, id).as_deref().unwrap_or_default() {
        if peer != id && sim.forced_signals.contains_key(&peer) {
            let name = sim.name_for_id(peer).to_string();
            sim.release_override(Some((&name, Some(peer))));
        }
    }
    forget_force(sim, id);
}

/// Lift the force on signal `id`, whole or in part, with its records.
fn forget_force(sim: &mut Simulator, id: usize) {
    sim.unforce_cell(id);
    sim.partial_forces.remove(&id);
    sim.force_active_ids.remove(&id);
    let name = sim.name_for_id(id).to_string();
    sim.remove_active_force_expr(&name);
}

/// §38.34: a deposit changes the value without adding a driver.
///
/// `sticky` (see `vpi_api::sticky_net_deposits`) keeps the deposited level as
/// a pull-strength contribution on the net: the design's strong drivers still
/// win on every bit they drive, but a bit they leave tri-stated keeps the
/// deposited value instead of falling to `z`. That is how a testbench models a
/// board that holds a pad low; §38.34's weaker "until a driver changes"
/// reading stays the default.
pub(super) fn deposit(sim: &mut Simulator, sig_id: usize, value: Value) {
    deposit_target(sim, PutTarget { id: sig_id, slice: None }, value, false);
}

fn deposit_target(sim: &mut Simulator, target: PutTarget, value: Value, sticky: bool) -> bool {
    let sig_id = target.id;
    let (value, contribution) = match target.slice {
        Some(_) => {
            let Some(spliced) = target.splice(sim, value.clone()) else {
                return false;
            };
            (spliced, sticky.then_some(value))
        }
        None => {
            let contribution = sticky.then(|| value.clone());
            (value, contribution)
        }
    };
    if is_packed_id(sig_id) {
        sim.cell_write(sig_id, &value);
        return true;
    }
    let peers = vpi_api::port_net_peers(sim, sig_id);
    let targets = peers.as_deref().unwrap_or(std::slice::from_ref(&sig_id));
    // A force through any name applies to the port-connected net as a whole.
    if targets.iter().any(|id| sim.forced_signals.contains_key(id)) {
        return true;
    }

    // Callbacks on a port-connected net must see the update on every name.
    let callbacks = (targets.len() > 1 && !sim.dpi_value_change_cbs.is_empty())
        .then(|| std::mem::take(&mut sim.dpi_value_change_cbs));
    for &id in targets {
        if let Some(deposited) = &contribution {
            let width = sim.signal_widths[id];
            if let Some((lsb, count)) = target.slice {
                let dep = sim.sticky_net_deposits.entry(id).or_insert_with(|| Value::all_z(width));
                dep.copy_bits_from(lsb as usize, deposited, 0, count as usize);
            } else {
                sim.sticky_net_deposits.insert(id, deposited.resize_for_assign(width));
            }
        }
        write_sig!(sim, id, value.clone());
        sim.ctl_note_external_write(id);
        // No HDL driver stands behind an external write.
        sim.after_signal_write(id);
        if id < sim.dirty_signals.len() && !sim.dirty_signals[id] {
            sim.dirty_signals[id] = true;
            sim.dirty_list.push(id);
        }
    }
    // `--vpi-start-sampled-defaults`: a write before the time-0 slot.
    if let Some(w) = sim.start_of_simulation_writes.as_mut() {
        w.extend(targets.iter().map(|&id| (id, target.slice)));
    }
    sim.dirty_any = true;
    if let Some(callbacks) = callbacks {
        sim.dpi_value_change_cbs = callbacks;
        for &id in targets {
            vpi_cb::vpi_vc_written(sim, id);
        }
    }
    true
}

#[cfg(test)]
mod scheduled_put_tests {
    use super::*;

    fn put() -> PendingPut {
        PendingPut {
            target: PutTarget { id: 0, slice: None },
            value: Value::from_u64(1, 1),
            sticky: false,
            batch_with_zero_delay_puts: false,
        }
    }

    #[test]
    fn cancellation_and_maturity_claim_a_delayed_write_once() {
        let queue = VpiPutQueue::default();
        let key = (12, 0);
        queue.insert(key, put(), None);
        let start = std::sync::Barrier::new(2);
        let (canceled, applied) = std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                start.wait();
                queue.cancel(key)
            });
            start.wait();
            let applied = queue.pop_due(12, None).is_some();
            (worker.join().unwrap(), applied)
        });
        assert_ne!(canceled, applied);
        assert!(queue.is_empty());
    }

    #[test]
    fn restored_delayed_writes_keep_existing_worker_queue() {
        let queue = VpiPutQueue::default();
        let worker = queue.clone();
        queue.insert((18, 1), put(), None);
        let saved = BTreeMap::from([((12_u64, 0_u64), put())]);
        let bytes = bincode::serde::encode_to_vec(saved, xezim_core::xez_bincode_config()).unwrap();
        let (decoded, _): (VpiPutQueue, _) =
            bincode::serde::decode_from_slice(&bytes, xezim_core::xez_bincode_decode_config())
                .unwrap();
        assert_eq!(
            bincode::serde::encode_to_vec(&decoded, xezim_core::xez_bincode_config()).unwrap(),
            bytes,
        );
        queue.restore_from(&decoded, || {});
        assert!(worker.contains((12, 0)));
        assert!(!worker.contains((18, 1)));

        // The decoded target index must participate in inertial replacement.
        queue.insert((19, 2), put(), Some(0));
        assert!(!worker.contains((12, 0)));
        assert_eq!(worker.next_time(), Some(19));
    }

    #[test]
    fn scheduled_event_handle_cannot_select_another_simulators_write() {
        let mut one = crate::simulate("module top; endmodule", 0).unwrap();
        let mut two = crate::simulate("module top; endmodule", 0).unwrap();
        let key = (12, 0);
        one.vpi_puts.insert(key, put(), None);
        two.vpi_puts.insert(key, put(), None);
        let mut handle = VpiHandle::signal(0, vpi::SCHED_EVENT, "", "");
        handle.kind = VpiKind::SchedEvent(VpiScheduledEvent {
            owner: one.vpi_model_id,
            key,
        });
        let handle = handle.into_raw();
        {
            let _active = ActiveSimGuard::enter(&mut two);
            assert_eq!(vpi_get(vpi::SCHEDULED, handle), 0);
            unsafe {
                vpi_put_value(
                    handle,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    vpi::CANCEL_EVENT,
                )
            };
            assert!(two.vpi_puts.contains(key));
        }
        {
            let _active = ActiveSimGuard::enter(&mut one);
            assert_eq!(vpi_get(vpi::SCHEDULED, handle), 1);
            unsafe {
                vpi_put_value(
                    handle,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    vpi::CANCEL_EVENT,
                )
            };
            assert!(one.vpi_puts.is_empty());
        }
        assert!(vpi_lookup(handle).is_none());
        assert!(two.vpi_puts.contains(key));
    }
}
