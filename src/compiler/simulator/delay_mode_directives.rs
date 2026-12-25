//! IEEE 1800-2023 Annex E.6, E.7: `` `delay_mode_unit `` and
//! `` `delay_mode_zero `` set the delay mode of the modules declared after
//! them, as `+delay_mode_unit` and `+delay_mode_zero` set it for the whole
//! design: in each instance of such a module every structural delay (of a
//! gate, a continuous assignment or net, or a module path) becomes 1 when it
//! is not 0, or 0. A run-time `+delay_mode_*` option overrides the
//! directives. `` `delay_mode_distributed `` and `` `delay_mode_path `` (E.4,
//! E.5) are accepted without effect.
use super::Simulator;
use super::run_options::configured_delay_mode;

/// Directive codes of `sv_parser::DELAY_MODE_DIRECTIVES` that change delays.
const ZERO: u8 = 1;
const UNIT: u8 = 2;

/// `delay` in delay mode `mode` (0 when the instance has no directive).
pub(super) fn mode_delay(mode: u8, delay: u64) -> u64 {
    match mode {
        ZERO => 0,
        UNIT => u64::from(delay > 0),
        _ => delay,
    }
}

impl Simulator {
    /// Map every instance (by its path below the top, `""` for the top) to
    /// the delay mode of its definition, when some definition has one.
    pub(super) fn build_instance_delay_modes(&mut self) {
        let modes = &self.module.module_delay_modes;
        let changes = |def: &str| modes.get(def).copied().filter(|m| matches!(*m, ZERO | UNIT));
        if configured_delay_mode().is_some() || !modes.values().any(|m| matches!(*m, ZERO | UNIT)) {
            return;
        }
        let mut map: std::collections::HashMap<String, u8> = self
            .module
            .instances
            .iter()
            .map(|i| (i.path.to_string(), changes(&i.def_name).unwrap_or(0)))
            .collect();
        map.insert(String::new(), changes(&self.module.name).unwrap_or(0));
        self.instance_delay_modes = map;
    }

    /// The directive's delay mode of the instance that holds `name`, a flat
    /// signal name or an instance scope, with or without the top's name; 0
    /// without one.
    pub(super) fn directive_delay_mode(&self, name: &str) -> u8 {
        if self.instance_delay_modes.is_empty() {
            return 0;
        }
        let top = self.module.name.as_str();
        let mut scope = if name == top {
            ""
        } else {
            name.strip_prefix(top)
                .and_then(|rest| rest.strip_prefix('.'))
                .unwrap_or(name)
        };
        loop {
            if let Some(&mode) = self.instance_delay_modes.get(scope) {
                return mode;
            }
            if scope.is_empty() {
                return 0;
            }
            scope = scope.rsplit_once('.').map_or("", |(outer, _)| outer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_and_unit_modes() {
        assert_eq!(mode_delay(ZERO, 7), 0);
        assert_eq!(mode_delay(UNIT, 7), 1);
        assert_eq!(mode_delay(UNIT, 0), 0);
        assert_eq!(mode_delay(0, 7), 7);
        assert_eq!(mode_delay(3, 7), 7);
    }
}
