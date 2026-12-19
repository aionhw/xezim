//! Time and delayed-event queries that a VPI worker can answer without
//! entering the simulator.
use super::*;
use std::sync::MutexGuard;
use std::sync::atomic::AtomicU64;

pub(super) struct VpiWorkerTime {
    tick: AtomicU64,
    design_exp: i32,
    module_exp: HashMap<String, (i32, i32)>,
    pending_puts: Mutex<BTreeSet<(u64, u64)>>,
}

impl VpiWorkerTime {
    pub(super) fn new(sim: &Simulator) -> Self {
        Self {
            tick: AtomicU64::new(sim.time),
            design_exp: secs_to_exp(sim.module.tick_s),
            module_exp: sim.module.module_timescale_exp.clone(),
            pending_puts: Mutex::new(sim.vpi_puts.keys().copied().collect()),
        }
    }

    pub(super) fn set_tick(&self, tick: u64) {
        self.tick.store(tick, Ordering::Relaxed);
    }

    pub(super) fn pending_puts(&self) -> MutexGuard<'_, BTreeSet<(u64, u64)>> {
        self.pending_puts
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }

    pub(super) fn time(&self, event: Option<(u64, u64)>) -> u64 {
        if let Some(key) = event {
            let pending = self.pending_puts();
            return if pending.contains(&key) {
                key.0
            } else {
                self.tick.load(Ordering::Relaxed)
            };
        }
        self.tick.load(Ordering::Relaxed)
    }

    pub(super) fn timescale(&self, module: Option<&str>) -> (i32, i32) {
        match module {
            Some(def) => self.module_exp.get(def).copied().unwrap_or((-9, -9)),
            None => (self.design_exp, self.design_exp),
        }
    }
}

impl Simulator {
    #[inline]
    pub(super) fn set_sim_time(&mut self, tick: u64) {
        self.time = tick;
        if let Some(clock) = &self.vpi_worker_time {
            clock.set_tick(tick);
        }
    }
}
