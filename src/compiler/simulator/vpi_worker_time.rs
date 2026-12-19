//! Live time and elaborated timescales available to VPI workers.
use super::*;
use std::sync::atomic::AtomicU64;

pub(super) struct VpiWorkerTime {
    tick: AtomicU64,
    design_exp: i32,
    module_exp: HashMap<String, (i32, i32)>,
}

impl VpiWorkerTime {
    pub(super) fn new(sim: &Simulator) -> Self {
        Self {
            tick: AtomicU64::new(sim.time),
            design_exp: secs_to_exp(sim.module.tick_s),
            module_exp: sim.module.module_timescale_exp.clone(),
        }
    }

    pub(super) fn set_tick(&self, tick: u64) {
        self.tick.store(tick, Ordering::Relaxed);
    }

    pub(super) fn tick(&self) -> u64 {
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
