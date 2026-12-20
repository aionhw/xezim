//! Simulation time and immutable elaboration metadata available to VPI workers.
use super::*;
use std::sync::atomic::AtomicU64;

pub(super) struct VpiWorkerMetadata {
    tick: AtomicU64,
    started_slot: AtomicU64,
    read_only: AtomicBool,
    design_tick_s: f64,
    design_exp: i32,
    module_exp: HashMap<String, (i32, i32)>,
    top_net_type: i32,
    instance_net_types: Vec<i32>,
}

impl VpiWorkerMetadata {
    pub(super) fn new(sim: &Simulator) -> Self {
        Self {
            tick: AtomicU64::new(sim.time),
            started_slot: AtomicU64::new(sim.vpi_slot_started),
            read_only: AtomicBool::new(sim.vpi_in_read_only()),
            design_tick_s: sim.module.tick_s,
            design_exp: secs_to_exp(sim.module.tick_s),
            module_exp: sim.module.module_timescale_exp.clone(),
            top_net_type: vpi_model::definition_net_type(&sim.module, None),
            instance_net_types: sim
                .module
                .instances
                .iter()
                .map(|inst| vpi_model::definition_net_type(&sim.module, Some(&inst.def_name)))
                .collect(),
        }
    }

    pub(super) fn set_tick(&self, tick: u64) {
        self.tick.store(tick, Ordering::Relaxed);
    }

    pub(super) fn tick(&self) -> u64 {
        self.tick.load(Ordering::Relaxed)
    }

    pub(super) fn set_started_slot(&self, tick: u64) {
        self.started_slot.store(tick, Ordering::Relaxed);
    }

    pub(super) fn slot_started(&self, tick: u64) -> bool {
        self.started_slot.load(Ordering::Relaxed) == tick
    }

    pub(super) fn set_read_only(&self, active: bool) {
        self.read_only.store(active, Ordering::Relaxed);
    }

    pub(super) fn read_only(&self) -> bool {
        self.read_only.load(Ordering::Relaxed)
    }

    pub(super) fn timescale(&self, module: Option<&str>) -> (i32, i32) {
        match module {
            Some(def) => self.module_exp.get(def).copied().unwrap_or((-9, -9)),
            None => (self.design_exp, self.design_exp),
        }
    }

    pub(super) fn default_net_type(&self, instance: isize) -> Option<i32> {
        if instance < 0 {
            Some(self.top_net_type)
        } else {
            self.instance_net_types.get(instance as usize).copied()
        }
    }

    pub(super) fn ticks_per_unit(&self, module: Option<&str>) -> f64 {
        ticks_per_vpi_unit(
            self.design_tick_s,
            module.map(|def| self.timescale(Some(def)).0),
        )
    }
}

pub(super) fn ticks_per_vpi_unit(tick_s: f64, unit: Option<i32>) -> f64 {
    match unit {
        Some(unit) if tick_s > 0.0 => (10f64.powi(unit) / tick_s).max(1.0),
        _ => 1.0,
    }
}

impl Simulator {
    #[inline]
    pub(super) fn set_sim_time(&mut self, tick: u64) {
        self.time = tick;
        if let Some(clock) = &self.vpi_worker_metadata {
            clock.set_tick(tick);
        }
    }

    #[inline]
    pub(super) fn vpi_mark_slot_started(&mut self) {
        self.vpi_slot_started = self.time;
        if let Some(clock) = &self.vpi_worker_metadata {
            clock.set_started_slot(self.time);
        }
    }
}
