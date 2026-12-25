//! §31.9 negative timing checks, with `+neg_tchk`.
//!
//! A negative limit of `$setuphold` / `$recrem` moves the violation window
//! past one of the two edges, so a model that samples the data at the
//! reference edge captures a value the window says is not the latched one.
//! The standard has the simulator delay copies of the reference and data
//! signals until every window straddles the delayed reference edge, drive
//! the `delayed_reference` / `delayed_data` nets with those copies, and
//! evaluate the checks (all but the skew checks) on them.
//!
//! The delays of the signals of one instance are the least values that keep
//! each limit, adjusted by the two delays of its check, at least one
//! precision unit (the values of the standard's §31.9.2 example). Limits
//! with no solution lose their smallest negative limit, with a warning, until
//! there is one.
//!
//! §31.9.4: this needs the option. Without it the delayed nets are copies
//! of their sources with no delay and the windows are evaluated around the
//! undelayed edges.
use super::timing_checks::ROLE_DATA;
use super::*;

/// `+neg_tchk`: delay the signals of negative timing checks.
static NEG_TCHK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_neg_tchk(v: bool) {
    NEG_TCHK.store(v, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn neg_tchk() -> bool {
    NEG_TCHK.load(std::sync::atomic::Ordering::Relaxed)
}

/// How one check is evaluated on delayed signals.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct NegCheck {
    /// Delay of the reference and of the data signal.
    pub delay: [u64; 2],
    /// Data delay minus reference delay, for a check whose limits move with
    /// it. 0 for `$setuphold` / `$recrem`: their delays keep both adjusted
    /// limits positive, so the original limits on the undelayed times
    /// decide the same.
    pub shift: i64,
    /// The setup-side and hold-side limits (`$nochange`: start and end)
    /// after the adjustment.
    pub limits: [i64; 2],
}

/// A check event waiting for the delay of its signal: (due, time of the
/// undelayed event, check, role).
type WaitingEvent = (u64, u64, u32, u8);

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct NegTiming {
    /// By signal id: a delayed copy (`delayed_reference` / `delayed_data`).
    /// Empty when no signal is delayed.
    nets: Vec<bool>,
    events: Vec<WaitingEvent>,
}

/// One `$setuphold` / `$recrem`: signals `r` and `d` (indices into the
/// group's signals) with the limits on the setup and hold side.
#[derive(Clone, Debug)]
struct Window {
    r: usize,
    d: usize,
    limits: [i64; 2],
}

/// The least delays that satisfy every window, or `None`.
fn solve(windows: &[Window], signals: usize, margin: i64) -> Option<Vec<i64>> {
    // `limit + delay(to) - delay(from)` stays at least `margin`; a limit of 0
    // may stay 0.
    let need = |limit: i64| if limit == 0 { 0 } else { margin - limit };
    let mut delay = vec![0i64; signals];
    for _ in 0..=signals {
        let mut changed = false;
        for w in windows {
            let r = delay[w.d] + need(w.limits[0]);
            if r > delay[w.r] {
                delay[w.r] = r;
                changed = true;
            }
            let d = delay[w.r] + need(w.limits[1]);
            if d > delay[w.d] {
                delay[w.d] = d;
                changed = true;
            }
        }
        if !changed {
            return Some(delay);
        }
    }
    None
}

/// Solve `windows`, setting the smallest negative limit to 0 until they have
/// a solution. Returns the delays and the (window, side, limit) dropped.
fn relax(windows: &mut [Window], signals: usize) -> (Vec<i64>, Vec<(usize, usize, i64)>) {
    let mut dropped = Vec::new();
    loop {
        // A common end of windows that only touch is a solution too.
        let delay = solve(windows, signals, 1).or_else(|| solve(windows, signals, 0));
        if let Some(delay) = delay {
            return (delay, dropped);
        }
        let smallest = windows
            .iter()
            .enumerate()
            .flat_map(|(k, w)| [(k, 0, w.limits[0]), (k, 1, w.limits[1])])
            .filter(|&(_, _, limit)| limit < 0)
            .max_by_key(|&(k, side, limit)| (limit, std::cmp::Reverse((k, side))));
        let Some((k, side, limit)) = smallest else {
            return (vec![0; signals], dropped);
        };
        windows[k].limits[side] = 0;
        dropped.push((k, side, limit));
    }
}

/// Split `windows` into groups that share no signal (indices into it).
fn components(windows: &[Window], signals: usize) -> Vec<Vec<usize>> {
    fn root(of: &mut [usize], mut k: usize) -> usize {
        while of[k] != k {
            of[k] = of[of[k]];
            k = of[k];
        }
        k
    }
    let mut of: Vec<usize> = (0..signals).collect();
    for w in windows {
        let (a, b) = (root(&mut of, w.r), root(&mut of, w.d));
        of[a.max(b)] = a.min(b);
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (k, w) in windows.iter().enumerate() {
        groups.entry(root(&mut of, w.r)).or_default().push(k);
    }
    groups.into_values().collect()
}

impl Simulator {
    /// Compute the delays of the negative checks and apply them to the
    /// checks and to the delayed nets. Runs again when an SDF file or a VPI
    /// routine changes the limits.
    pub(super) fn apply_negative_timing(&mut self) {
        if !neg_tchk() || self.timing_checks.is_empty() {
            return;
        }
        for (id, on) in std::mem::take(&mut self.neg_timing.nets)
            .into_iter()
            .enumerate()
        {
            if on {
                self.sdf_delays[id] = 0;
            }
        }
        let mut by_instance: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
        for idx in 0..self.timing_checks.len() {
            self.timing_checks[idx].set_neg(None);
            let scope = self.timing_checks[idx].scope().to_string();
            by_instance.entry(scope).or_default().push(idx);
        }
        let mut warnings = Vec::new();
        let mut nets: Vec<(usize, u64)> = Vec::new();
        for checks in by_instance.values() {
            self.delay_instance_checks(checks, &mut nets, &mut warnings);
        }
        for w in warnings.iter().take(20) {
            eprintln!("Warning: {}", w);
        }
        if warnings.len() > 20 {
            eprintln!(
                "Warning: {} more negative timing check warnings",
                warnings.len() - 20
            );
        }
        if nets.is_empty() {
            return;
        }
        if self.sdf_delays.len() != self.signal_table.len() {
            self.sdf_delays.resize(self.signal_table.len(), 0);
        }
        self.neg_timing.nets = vec![false; self.signal_table.len()];
        for (id, delay) in nets {
            self.neg_timing.nets[id] = true;
            self.sdf_delays[id] = delay;
        }
        self.comb_dep_edges.clear();
        self.demote_delayed_copies();
    }

    /// The checks of one instance: the delay of each signal, the adjusted
    /// limits of each check, and the delayed nets.
    fn delay_instance_checks(
        &mut self,
        checks: &[usize],
        nets: &mut Vec<(usize, u64)>,
        warnings: &mut Vec<String>,
    ) {
        let mut signals: HashMap<usize, usize> = HashMap::default();
        let mut windows: Vec<Window> = Vec::new();
        let mut owner: Vec<usize> = Vec::new();
        for &idx in checks {
            let Some((r, d, limits)) = self.timing_checks[idx].two_limit_window() else {
                continue;
            };
            // A window under two precision units wide has no violation
            // (§31.9.1), so it constrains nothing.
            if limits[0].min(limits[1]) < 0 && limits[0] + limits[1] < 2 {
                continue;
            }
            let mut node = |sig: usize| {
                let next = signals.len();
                *signals.entry(sig).or_insert(next)
            };
            let (r, d) = (node(r), node(d));
            if r != d {
                windows.push(Window { r, d, limits });
                owner.push(idx);
            }
        }
        if !windows
            .iter()
            .any(|w| w.limits[0] < 0 || w.limits[1] < 0)
        {
            return;
        }
        let mut delay = vec![0i64; signals.len()];
        for group in components(&windows, signals.len()) {
            let mut part: Vec<Window> = group.iter().map(|&k| windows[k].clone()).collect();
            let (found, dropped) = relax(&mut part, signals.len());
            for (at, &k) in group.iter().enumerate() {
                windows[k].limits = part[at].limits;
                for sig in [part[at].r, part[at].d] {
                    delay[sig] = found[sig];
                }
            }
            for (at, _, limit) in dropped {
                warnings.push(format!(
                    "{}: negative limit {} taken as 0; the negative limits of this instance \
                     admit no common signal delays",
                    self.timing_checks[owner[group[at]]].what(),
                    self.timing_fmt(limit)
                ));
            }
        }
        let delay_of = |sig: usize| signals.get(&sig).map_or(0, |&n| delay[n]);
        let mut window_of = owner.iter().zip(&windows).peekable();
        for &idx in checks {
            let solved = window_of
                .next_if(|(own, _)| **own == idx)
                .map(|(_, w)| w.limits);
            let rt = &self.timing_checks[idx];
            let (neg, clamped) = rt.delayed_by(solved, delay_of);
            if clamped {
                warnings.push(format!(
                    "{}: the limit adjusted by the delays of its signals is not positive; \
                     taken as 0",
                    rt.what()
                ));
            }
            for (net, sig) in rt.delayed_nets() {
                let d = delay_of(sig);
                if d > 0 {
                    nets.push((net, d as u64));
                }
            }
            self.timing_checks[idx].set_neg(neg);
        }
    }

    /// Is `id` a delayed copy (§31.9.1) with a delay?
    #[inline]
    pub(super) fn neg_delayed_net(&self, id: usize) -> bool {
        !self.neg_timing.nets.is_empty() && self.neg_timing.nets.get(id) == Some(&true)
    }

    /// Schedule `val` on a delayed copy. A copy keeps every change of its
    /// source, however short, so nothing pending is cancelled.
    #[inline(never)]
    pub(super) fn schedule_neg_delayed_net(&mut self, id: usize, val: Value) {
        let due = self.time + self.sdf_delays[id];
        let last = self
            .delayed_updates
            .iter()
            .rposition(|(_, sid, _, _)| *sid == id);
        match last {
            Some(k) if self.delayed_updates[k].0 == due => {
                *self.delayed_updates.value_mut(k) = val;
            }
            Some(k) if self.delayed_updates[k].2 == val => {}
            None if self.signal_table[id] == val => {}
            _ => self.delayed_updates.push((due, id, val, None)),
        }
    }

    /// Hold back the event of a check whose signal is delayed. Returns
    /// false when the event is to be taken now.
    #[inline]
    pub(super) fn hold_neg_event(&mut self, idx: u32, role: u8) -> bool {
        let Some(neg) = self.timing_checks[idx as usize].neg() else {
            return false;
        };
        let delay = neg.delay[usize::from(role == ROLE_DATA)];
        if delay > 0 {
            self.neg_timing
                .events
                .push((self.time + delay, self.time, idx, role));
        }
        delay > 0
    }

    pub(super) fn next_neg_event(&self) -> Option<u64> {
        self.neg_timing.events.iter().map(|e| e.0).min()
    }

    /// Take the held events that are due. The delayed nets of this time have
    /// settled, so a condition that reads them is current (§31.9.2).
    pub(super) fn run_neg_events(&mut self) {
        if self.neg_timing.events.is_empty() {
            return;
        }
        let now = self.time;
        let (due, rest): (Vec<WaitingEvent>, Vec<WaitingEvent>) =
            std::mem::take(&mut self.neg_timing.events)
                .into_iter()
                .partition(|e| e.0 <= now);
        self.neg_timing.events = rest;
        for (_, at, idx, role) in due {
            self.timing_role_event(idx as usize, role, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(r: usize, d: usize, setup: i64, hold: i64) -> Window {
        Window {
            r,
            d,
            limits: [setup, hold],
        }
    }

    /// The §31.9.2 example, in units of its 0.01 precision: CP, D, TI, TE.
    #[test]
    fn delays_of_the_standards_example() {
        let windows = [
            window(0, 1, -1000, 2000),
            window(0, 2, 2000, -1000),
            window(0, 3, -400, 800),
        ];
        assert_eq!(solve(&windows, 4, 1), Some(vec![1001, 0, 2002, 202]));
    }

    #[test]
    fn positive_limits_need_no_delay() {
        assert_eq!(solve(&[window(0, 1, 10, 20)], 2, 1), Some(vec![0, 0]));
        assert_eq!(solve(&[window(0, 1, 0, 20)], 2, 1), Some(vec![0, 0]));
    }

    /// The §31.9.1 example: no delay lies inside both windows, 3 to 8 and 7
    /// to 13, in units of the precision, so the reference moves to an end.
    #[test]
    fn windows_that_only_touch_take_their_common_end() {
        let mut windows = [window(0, 1, -3, 8), window(0, 1, -7, 13)];
        assert_eq!(relax(&mut windows, 2), (vec![7, 0], vec![]));
    }

    /// One check wants the reference at least 11 after the data, the other
    /// the data at least 5 after the reference. The smaller negative limit
    /// goes first; as a limit of 0 it still keeps the reference from being
    /// the later one, so the other goes too.
    #[test]
    fn inconsistent_limits_lose_the_smallest_negative_one_first() {
        let mut windows = [window(0, 1, -10, 20), window(0, 1, 20, -4)];
        let (delay, dropped) = relax(&mut windows, 2);
        assert_eq!(dropped, vec![(1, 1, -4), (0, 0, -10)]);
        assert_eq!(windows[0].limits, [0, 20]);
        assert_eq!(windows[1].limits, [20, 0]);
        assert_eq!(delay, vec![0, 0]);
    }

    #[test]
    fn components_do_not_share_signals() {
        let windows = [
            window(0, 1, -1, 5),
            window(2, 3, -1, 5),
            window(1, 4, -1, 5),
        ];
        assert_eq!(components(&windows, 5), vec![vec![0, 2], vec![1]]);
    }
}
