//! IEEE 1800-2017 §30.4/§30.5 module path delays.
//!
//! Each path-delayed net carries its module paths
//! (`ElaboratedModule::module_paths`): twelve transition delays, the input
//! terminals, and an optional `if` condition or `ifnone`. A driver of such a
//! net reaches `schedule_delayed_with_delay`, which picks the delay here:
//!
//! * a path is enabled when it is unconditional, its condition is true or
//!   x/z (§30.4.4.1), or — `ifnone` — no conditional path from one of its
//!   inputs is enabled; with no enabled path the net changes in the same
//!   time step;
//! * among the enabled paths, the one whose input changed most recently
//!   wins; inputs that changed together take the smallest delay (§30.4.4);
//! * each bit uses the delay of its own transition (§30.5.1 Table 30-3),
//!   so the bits of a bus that rise and fall together settle separately.
//!
//! Input change times come from `TcWatch` comb entries (the timing-check
//! watches), which run after the combinational logic of a settle — a
//! driver may schedule before the watch of the input that triggered it has
//! run, so an input whose value still differs from its watch's last-seen
//! value counts as changing now.
//!
//! The default inertial behavior rejects pulses narrower than the path
//! delay. An output with a pulse control (§30.7: `showcancelled`, or
//! `PATHPULSE$` limits with `+pathpulse`) goes through `schedule_pulse_path`.
use super::*;
use crate::ast::decl::{PULSE_ONDETECT, PULSE_SHOWCANCELLED};
use crate::compiler::sdf::SdfDelay;
use std::sync::atomic::{AtomicBool, Ordering};
use xezim_core::elaborate::InstanceExpr;

/// `+pathpulse`: apply the `PATHPULSE$` limits of specify blocks (§30.7.1).
/// Off by default, as in the reference simulator.
static PATH_PULSE: AtomicBool = AtomicBool::new(false);

pub fn set_path_pulse(v: bool) {
    PATH_PULSE.store(v, Ordering::Relaxed);
}

/// How the trailing edge of a pulse is filtered (§30.7), in ticks.
#[derive(Clone, Copy, Default)]
struct PulseRule {
    delay: u64,
    /// Narrower pulses vanish.
    reject: u64,
    /// Narrower pulses, down to `reject`, show as x.
    error: u64,
    style: u8,
}

/// The x level of `Value::get_bit_code`.
const X: u8 = 2;

/// §30.7: add the change to `to`, detected at `now`, to the pending `edges`
/// `(time, level)` of a bit that holds `level`. The change ends a pulse when
/// the edge before it is still pending; the limits of the trailing edge's
/// delay then filter it.
fn add_path_edge(edges: &mut Vec<(u64, u8)>, level: u8, to: u8, now: u64, rule: PulseRule) {
    let push = |edges: &mut Vec<(u64, u8)>, at: u64, to: u8| {
        if edges.last().map_or(level, |e| e.1) != to {
            edges.push((at, to));
        }
    };
    let at = now.saturating_add(rule.delay);
    let Some(&(lead, _)) = edges.last() else {
        push(edges, at, to);
        return;
    };
    let on_detect = rule.style & PULSE_ONDETECT != 0;
    if at < lead {
        // §30.7.4.2: the trailing edge comes first. The pulse is cancelled,
        // or shows as x between the two times.
        if rule.style & PULSE_SHOWCANCELLED != 0 {
            let from = if on_detect { now } else { at };
            edges.retain(|e| e.0 < from);
            push(edges, from, X);
            push(edges, lead, to);
        } else {
            edges.retain(|e| e.0 <= at);
            push(edges, at, to);
        }
        return;
    }
    let width = at - lead;
    if width < rule.error {
        edges.pop();
        if width >= rule.reject {
            // §30.7.4.1: x from the leading edge, or from now on.
            let from = if on_detect {
                edges.last().map_or(now, |e| e.0.max(now))
            } else {
                lead
            };
            push(edges, from, X);
        }
    }
    push(edges, at, to);
}

/// The design's module paths, resolved to signal ids.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ModulePaths {
    /// Path table index by destination signal id.
    dst: HashMap<usize, usize>,
    /// Output variables whose paths `path_output_connections` moved to the
    /// parent's signal: variable id to parent id.
    moved: HashMap<usize, usize>,
    tables: Vec<Vec<PathRt>>,
    /// Tables with a pulse control in effect, by index; empty without any.
    pulsed: Vec<bool>,
    srcs: Vec<PathSrc>,
    /// The condition evaluator, called through a pointer. A direct call from
    /// the delay-scheduling path into the expression evaluator changed how
    /// the optimizer inlined the hot settle loop — about 1% more
    /// instructions on a design with no specify paths at all.
    #[serde(skip, default = "cond_true_default")]
    cond_true: fn(&mut Simulator, &Option<Arc<Expression>>) -> bool,
}

fn cond_true_default() -> fn(&mut Simulator, &Option<Arc<Expression>>) -> bool {
    Simulator::timing_cond_true
}

/// One operand of a condition's `&&`: a one-bit signal, and the values that
/// make the operand a known 0.
#[derive(Clone, Copy)]
pub(super) struct CondTerm {
    pub(super) sig: u32,
    /// Bit `c` is set for the value `Value::get_bit_code` calls `c`.
    off: u8,
}

impl CondTerm {
    fn is_false(self, signal: &Value) -> bool {
        self.off >> signal.get_bit_code(0) & 1 != 0
    }

    /// Whether the operand is a known 1: it is for the other known value.
    pub(super) fn is_true(self, signal: &Value) -> bool {
        let code = signal.get_bit_code(0);
        code < 2 && self.off >> code & 1 == 0
    }
}

/// The enabling condition of a path, made when it is first evaluated.
#[derive(Clone)]
struct PathCond {
    /// The condition as written; `None` once restored from a checkpoint.
    source: Option<InstanceExpr>,
    /// The condition as terms, when it has that form. A gate-level design
    /// has millions of conditions such as `CP==1'b1 && D==1'b0`, too many to
    /// keep an expression for each.
    terms: std::cell::OnceCell<Option<Box<[CondTerm]>>>,
    /// The condition as an expression, when it is evaluated as one.
    enable: std::cell::OnceCell<Arc<Expression>>,
}

impl PathCond {
    /// `path_enable_expr` of the condition.
    fn enable(&self) -> Arc<Expression> {
        let make = || {
            let source = self.source.as_ref().expect("a source or an expression");
            path_enable_expr(source.flat())
        };
        Arc::clone(self.enable.get_or_init(make))
    }
}

impl serde::Serialize for PathCond {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.enable.get() {
            Some(e) => e.serialize(s),
            // Not kept: saving a checkpoint reads every condition.
            None => self.clone().enable().serialize(s),
        }
    }
}

impl<'de> serde::Deserialize<'de> for PathCond {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(PathCond {
            source: None,
            terms: Default::default(),
            enable: Arc::<Expression>::deserialize(d)?.into(),
        })
    }
}

/// A module path into one net.
#[derive(serde::Serialize, serde::Deserialize)]
struct PathRt {
    /// Shared until annotated.
    delays: Arc<[u64; 12]>,
    /// Indices into `ModulePaths::srcs`.
    srcs: Arc<[u32]>,
    cond: Option<PathCond>,
    cond_text: Option<Arc<str>>,
    edge: Option<Arc<str>>,
    ifnone: bool,
    /// Reject and error limits, when they apply.
    pulse_limits: Option<[u64; 2]>,
    /// SDF PATHPULSEPERCENT limits, as percentages of each transition's
    /// delay; they replace `pulse_limits` (§30.7.3).
    #[serde(default)]
    pulse_percent: Option<[f64; 2]>,
    pulse_style: u8,
}

impl PathRt {
    /// The pulse rule of transition `t`. A limit above the delay counts as
    /// the delay (§32.8), which is also the default.
    fn pulse_rule(&self, t: usize) -> PulseRule {
        let delay = self.delays[t];
        let [reject, error] = match self.pulse_percent {
            Some(p) => p.map(|p| (delay as f64 * p / 100.0).round() as u64),
            None => self.pulse_limits.unwrap_or([delay; 2]),
        };
        PulseRule {
            delay,
            reject: reject.min(delay),
            error: error.min(delay),
            style: self.pulse_style,
        }
    }
}

/// A path input terminal: its signal, the watch stamping its changes, and
/// the time of its last change.
#[derive(serde::Serialize, serde::Deserialize)]
struct PathSrc {
    sig: usize,
    watch: usize,
    last: u64,
    transition: u16,
}

impl ModulePaths {
    pub(super) fn table_of(&self, id: usize) -> Option<usize> {
        self.dst.get(&id).copied()
    }

    /// The signal that carries the path delays of `id`. SDF names the cell's
    /// own output, whose paths may have moved to the parent's signal.
    fn delayed_signal(&self, id: usize) -> usize {
        self.moved.get(&id).copied().unwrap_or(id)
    }

    /// Path table of a net whose pulses are filtered by `schedule_pulse_path`.
    fn pulsed_table_of(&self, id: usize) -> Option<usize> {
        if self.pulsed.is_empty() {
            return None;
        }
        self.table_of(id).filter(|&k| self.pulsed[k])
    }

    pub(super) fn is_path_net(&self, id: usize) -> bool {
        self.dst.contains_key(&id)
    }

    /// Input `slot` changed at `now`.
    pub(super) fn stamp(&mut self, slot: u32, now: u64, transition: u16) {
        let src = &mut self.srcs[slot as usize];
        src.last = now;
        src.transition = transition;
    }

    /// VPI `vpiModPath` objects: every path-delayed net with the number of
    /// paths leading into it.
    pub(super) fn vpi_nets(&self) -> Vec<(usize, usize)> {
        self.dst
            .iter()
            .map(|(&id, &k)| (id, self.tables[k].len()))
            .collect()
    }

    /// The twelve transition delays of path `i` into net `id`.
    pub(super) fn vpi_delays(&self, id: usize, i: usize) -> Option<[u64; 12]> {
        let k = self.table_of(id)?;
        self.tables[k].get(i).map(|p| *p.delays)
    }

    /// `vpi_put_delays` on a `vpiModPath`: the delays the next change of the
    /// net schedules with.
    pub(super) fn vpi_set_delays(&mut self, id: usize, i: usize, d: [u64; 12]) -> bool {
        let Some(k) = self.table_of(id) else {
            return false;
        };
        match self.tables[k].get_mut(i) {
            Some(p) => {
                p.delays = Arc::new(d);
                true
            }
            None => false,
        }
    }
}

/// §30.4.4.1: a condition that is x or z enables its path, so the path is
/// on unless the condition is a known 0 — `(cond) !== 1'b0`, which the
/// timing-check condition evaluator (enabled only for a known nonzero)
/// then decides. The constant is one bit wide so that the condition keeps
/// its own width (§11.6.1): a 32-bit `0` extends the operand of `~b`, whose
/// inverted upper bits are never 0.
fn path_enable_expr(cond: Expression) -> Arc<Expression> {
    let span = cond.span;
    // §30.4.4.1: a concatenation keeps the condition self-determined
    // before comparison with zero, including for bitwise negation.
    let cond = Expression::new(ExprKind::Concatenation(vec![cond]), span);
    let zero = Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: Some(1),
            signed: false,
            base: NumberBase::Binary,
            value: "0".to_string(),
            cached_val: Default::default(),
        })),
        span,
    );
    Arc::new(Expression::new(
        ExprKind::Binary {
            op: BinaryOp::CaseNeq,
            left: Box::new(cond),
            right: Box::new(zero),
        },
        span,
    ))
}

fn normalize_sdf_condition(expr: &str) -> String {
    let term: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    term.replace("1'b", "")
        .replace("1'B", "")
        .trim_matches(['(', ')'])
        .to_owned()
}

fn annotate_path_delays(
    current: [u64; 12],
    values: &[Option<i64>],
    increment: bool,
) -> [u64; 12] {
    let get = |i: usize| values.get(i).copied().flatten();
    let min = |a: Option<i64>, b: Option<i64>| Some(a?.min(b?));
    let max = |a: Option<i64>, b: Option<i64>| Some(a?.max(b?));
    let (a, b, c, d, e, f) = match values.len() {
        1 => (get(0), get(0), get(0), get(0), get(0), get(0)),
        2 => (get(0), get(1), get(0), get(0), get(1), get(1)),
        3 => (get(0), get(1), get(2), get(0), get(2), get(1)),
        _ => (get(0), get(1), get(2), get(3), get(4), get(5)),
    };
    let patch = if values.len() == 12 {
        std::array::from_fn(get)
    } else {
        [
            a,
            b,
            c,
            d,
            e,
            f,
            min(a, c),
            max(a, d),
            min(b, e),
            max(b, f),
            max(c, e),
            min(d, f),
        ]
    };
    std::array::from_fn(|i| {
        apply_delay_mode(match patch[i] {
            None => current[i],
            Some(d) if increment => current[i].saturating_add_signed(d),
            Some(d) => d.max(0) as u64,
        })
    })
}

impl Simulator {
    /// §30.4: delay a procedurally written output variable at its output
    /// connection, preserving immediate reads of the variable inside the
    /// driving module. A plain output connection can drive a net or a
    /// variable in the parent.
    fn path_output_connections(&self, dsts: &[&String]) -> Vec<(String, String)> {
        let vars: HashMap<&str, usize> = dsts
            .iter()
            .filter(|d| !self.module.nets.contains(d.as_str()))
            .enumerate()
            .map(|(i, d)| (d.as_str(), i))
            .collect();
        if vars.is_empty() {
            return Vec::new();
        }
        // Per variable: (continuously driven, its whole-output connections).
        let mut seen: Vec<(bool, Vec<String>)> = vec![(false, Vec::new()); vars.len()];
        for ca in &self.module.continuous_assigns {
            if let Some(lhs) = ca.lhs_ident_name()
                && let Some(&i) = vars.get(lhs.as_ref())
            {
                seen[i].0 = true;
            }
            // Elaboration emits PlainLink with rhs_parent_scoped=false
            // for a whole-signal output port connection.
            if let Some((lhs, rhs, false)) = ca.as_plain_link()
                && let Some(&i) = vars.get(rhs.as_str())
            {
                seen[i].1.push(lhs.to_string());
            }
        }
        let mut moved = Vec::new();
        for (dst, i) in vars {
            let (driven, readers) = &seen[i];
            if !driven
                && let [parent] = readers.as_slice()
            {
                moved.push((dst.to_string(), parent.clone()));
            }
        }
        moved
    }

    /// Resolve specify module paths to their runtime nets and watches.
    pub(super) fn build_module_paths(&mut self, map_delay: impl Fn(u64) -> u64) {
        let dsts: Vec<&String> = self.module.module_paths.keys().collect();
        let moved = self.path_output_connections(&dsts);
        let mut paths = std::mem::take(&mut self.module.module_paths);
        // Annex E: before the outputs move up, while each path is named by
        // an output of its own instance.
        for (dst, list) in paths.iter_mut() {
            let mode = self.directive_delay_mode(dst);
            if mode != 0 {
                for p in list {
                    let map = |d| super::delay_mode_directives::mode_delay(mode, d);
                    p.delays = p.delays.map(map).into();
                    p.pulse_limits = p.pulse_limits.map(|l| l.map(map));
                }
            }
        }
        let mut moved_ids = HashMap::default();
        for (dst, parent) in moved {
            if let Some(p) = paths.remove(&dst) {
                paths.entry(parent.clone()).or_default().extend(p);
            }
            if let (Some(&from), Some(&to)) = (
                self.signal_name_to_id.get(dst.as_str()),
                self.signal_name_to_id.get(parent.as_str()),
            ) {
                moved_ids.insert(from, to);
                if from < self.sdf_delays.len() && to < self.sdf_delays.len() {
                    self.sdf_delays[to] = self.sdf_delays[to].max(self.sdf_delays[from]);
                    // A destination already merged with its parent net
                    // keeps the delay: zeroing it would let a fused or
                    // compiled driver bypass the path (§30.4).
                    if from != to {
                        self.sdf_delays[from] = 0;
                    }
                }
            }
        }
        let mut names: Vec<&String> = paths.keys().collect();
        names.sort();
        let mut mp = ModulePaths {
            dst: HashMap::default(),
            moved: moved_ids,
            tables: Vec::new(),
            pulsed: Vec::new(),
            srcs: Vec::new(),
            cond_true: Simulator::timing_cond_true,
        };
        // `usize` values: a new `HashMap<usize, u32>::insert` caller changed
        // how that map's hot users in the NBA path were inlined.
        let mut src_of: HashMap<usize, usize> = HashMap::default();
        // The mapped delays and the resolved terminals of the last path,
        // which the paths of a cell repeat.
        let mut last_delays: Option<(Arc<[u64; 12]>, Arc<[u64; 12]>)> = None;
        let mut last_srcs: Option<(Arc<[String]>, Arc<[u32]>)> = None;
        let use_limits = PATH_PULSE.load(Ordering::Relaxed);
        for name in names {
            let Some(&id) = self.signal_name_to_id.get(name.as_str()) else {
                continue;
            };
            let mut rts = Vec::new();
            for p in &paths[name] {
                let srcs = match &last_srcs {
                    Some((of, srcs)) if Arc::ptr_eq(of, &p.srcs) => Arc::clone(srcs),
                    _ => {
                        let mut srcs = Vec::new();
                        for s in p.srcs.iter() {
                            let Some(&sig) = self.signal_name_to_id.get(s.as_str()) else {
                                continue;
                            };
                            let slot = match src_of.get(&sig) {
                                Some(&k) => k as u32,
                                None => {
                                    let k = mp.srcs.len() as u32;
                                    let watch = self.path_source_watch(sig, k);
                                    mp.srcs.push(PathSrc {
                                        sig,
                                        watch,
                                        last: 0,
                                        transition: 0,
                                    });
                                    src_of.insert(sig, k as usize);
                                    k
                                }
                            };
                            srcs.push(slot);
                        }
                        Arc::from(srcs)
                    }
                };
                last_srcs = Some((Arc::clone(&p.srcs), Arc::clone(&srcs)));
                let delays = match &last_delays {
                    Some((of, delays)) if **of == *p.delays => Arc::clone(delays),
                    _ => Arc::new(p.delays.map(&map_delay)),
                };
                last_delays = Some((Arc::clone(&p.delays), Arc::clone(&delays)));
                rts.push(PathRt {
                    delays,
                    srcs,
                    cond: p.cond.clone().map(|c| PathCond {
                        source: Some(c),
                        terms: Default::default(),
                        enable: Default::default(),
                    }),
                    cond_text: p.cond_text.clone(),
                    edge: p.edge.clone(),
                    ifnone: p.ifnone,
                    pulse_limits: p
                        .pulse_limits
                        .filter(|_| use_limits)
                        .map(|l| l.map(&map_delay)),
                    pulse_percent: None,
                    pulse_style: p.pulse_style,
                });
            }
            mp.dst.insert(id, mp.tables.len());
            mp.pulsed.push(rts.iter().any(|p| {
                p.pulse_limits.is_some() || p.pulse_style & PULSE_SHOWCANCELLED != 0
            }));
            mp.tables.push(rts);
        }
        if !mp.pulsed.contains(&true) {
            mp.pulsed.clear();
        }
        if !mp.tables.is_empty() {
            self.module_paths = Some(Box::new(mp));
        }
    }

    /// Resolve SDF cell paths below the annotation scope (§32.9).
    pub(crate) fn resolve_sdf(
        &self,
        mut sdf: crate::compiler::sdf::SdfFile,
        select: crate::compiler::sdf::DelaySelect,
        scope: Option<&str>,
    ) -> crate::compiler::sdf::ResolvedSdf {
        let base = scope
            .map(|s| self.instance_relative_scope(s))
            .unwrap_or_else(|| {
                if self.root_is_multi_top() && self.instance_by_path(&sdf.design).is_some() {
                    sdf.design.clone()
                } else {
                    String::new()
                }
            });
        let prefix = if base.is_empty() {
            String::new()
        } else {
            format!("{base}.")
        };
        // §32.4.1: constructs read and not annotated (`PATHPULSE`, a `DEVICE`
        // without a port, ...) leave the design's own values in place.
        let mut skipped: Vec<&str> = Vec::new();
        for kw in sdf.cells.iter().flat_map(|c| &c.skipped) {
            if !skipped.contains(&kw.as_str()) {
                skipped.push(kw);
            }
        }
        if !skipped.is_empty() {
            eprintln!(
                "Warning: SDF constructs not annotated: {}",
                skipped.join(", ")
            );
        }
        let mut unmatched = 0;
        let mut missed: Vec<String> = Vec::new();
        sdf.cells = sdf
            .cells
            .into_iter()
            .flat_map(|mut cell| {
                if cell.instance == "*" {
                    let paths: Vec<_> = self
                        .module
                        .instances
                        .iter()
                        .filter(|i| i.def_name == cell.cell_type && i.path.starts_with(&prefix))
                        .map(|i| i.path.as_str())
                        .chain(
                            self.instance_by_path(&base)
                                .map_or(
                                    base.is_empty() && self.module.name == cell.cell_type,
                                    |i| i.def_name == cell.cell_type,
                                )
                                .then_some(base.as_str()),
                        )
                        .collect();
                    if paths.is_empty() {
                        unmatched += 1;
                        keep_sdf_example(&mut missed, format!("* ({})", cell.cell_type));
                    }
                    paths
                        .into_iter()
                        .map(|path| {
                            let mut entry = cell.clone();
                            entry.instance = path.to_owned();
                            entry
                        })
                        .collect::<Vec<_>>()
                } else {
                    let path = if cell.instance.is_empty() {
                        base.clone()
                    } else if scope.is_none()
                        && self.root_is_multi_top()
                        && self.instance_by_path(&cell.instance).is_some()
                    {
                        cell.instance.clone()
                    } else {
                        format!("{prefix}{}", self.instance_relative_scope(&cell.instance))
                    };
                    let matches = if path.is_empty() {
                        cell.cell_type == self.module.name
                    } else {
                        self.instance_by_path(&path)
                            .is_some_and(|inst| inst.def_name == cell.cell_type)
                    };
                    if matches {
                        cell.instance = path;
                        vec![cell]
                    } else {
                        unmatched += 1;
                        keep_sdf_example(&mut missed, format!("{} ({})", path, cell.cell_type));
                        Vec::new()
                    }
                }
            })
            .collect();
        if unmatched != 0 {
            eprintln!(
                "[SDF] {unmatched} CELL entries matched no instance: {}",
                sdf_examples(&missed)
            );
        }
        crate::compiler::sdf::ResolvedSdf::new(sdf, self.tick_s, select)
    }

    /// Apply annotations to individual specify arcs. A missing selected value
    /// leaves that transition alone. Increment entries add to the current path
    /// delay so successive annotation calls compose in file order.
    pub(super) fn apply_sdf_path_delays(&mut self) {
        // Put back below: the timing checks take their limits from it too.
        let Some(ann) = self.sdf_annotation.take() else {
            return;
        };
        // The annotated names, as signal id and one more than the bit.
        let mut matched: HashSet<(usize, usize)> = HashSet::default();
        let mut matched_loads: HashSet<(usize, usize)> = HashSet::default();
        let mut unmatched = 0;
        let mut missed: Vec<String> = Vec::new();
        let missed_name = |missed: &mut Vec<String>, name: &str| {
            if !missed.iter().any(|m| m == name) {
                keep_sdf_example(missed, name.to_string());
            }
        };
        let full_name = |scope: &str, terminal: &str| {
            if scope.is_empty() {
                terminal.to_owned()
            } else {
                format!("{scope}.{terminal}")
            }
        };
        // Annotated paths often get equal delays; they share them.
        let mut delay_sets: HashMap<[u64; 12], Arc<[u64; 12]>> = HashMap::default();
        for cell in &ann.cells {
            let same_output = |a: &SdfDelay, b: &SdfDelay| {
                matches!(
                    (a, b),
                    (SdfDelay::IoPath { output: a, .. }, SdfDelay::IoPath { output: b, .. })
                        if a == b
                )
            };
            for arcs in cell.delays.chunk_by(same_output) {
                let SdfDelay::IoPath { output, .. } = &arcs[0] else {
                    continue;
                };
                let name = full_name(&cell.instance, output);
                let Some(&named) = self.signal_name_to_id.get(name.as_str()) else {
                    unmatched += arcs.len();
                    missed_name(&mut missed, &name);
                    continue;
                };
                matched.insert((named, 0));

                // Resolve a wrapper-level SDF destination through the
                // elaborator's formal -> actual port aliases. Only accept
                // descendants that own a specify path table.
                let instance_prefix = format!("{}.", cell.instance);

                let mut resolved_scope = None;
                let resolved_id = self.module_paths.as_ref().and_then(|mp| {
                    use std::collections::VecDeque;

                    let mut queue = VecDeque::from([named]);
                    let mut visited = HashSet::default();

                    while let Some(current) = queue.pop_front() {
                        if !visited.insert(current) {
                            continue;
                        }

                        let current = mp.delayed_signal(current);

                        let current_name = self.signal_name_to_id
                            .iter()
                            .find_map(|(signal, &id)| {
                                (id == current).then(|| signal.clone())
                            });

                        // Use the existing specify path table as the
                        // endpoint. Do not invent or reconstruct signal IDs.
                        if mp.table_of(current).is_some() {
                            resolved_scope = current_name
                                .as_deref()
                                .and_then(|signal| signal.rsplit_once('.'))
                                .map(|(scope, _)| scope.to_owned());

                            return Some(current);
                        }

                        let Some(current_name) = current_name else {
                            continue;
                        };

                        // Follow existing formal -> actual aliases
                        // from the parent output toward child outputs.
                        for (formal, actual) in self.module.port_aliases.iter() {
                            if actual.as_str() != current_name.as_ref()
                                || !formal.starts_with(&instance_prefix)
                            {
                                continue;
                            }

                            if let Some(&next) =
                                self.signal_name_to_id.get(formal.as_str())
                            {

                                queue.push_back(next);
                            }
                        }
                    }

                    None
                });

                // Keep the original destination-level fallback when no
                // descendant specify table can be resolved.
                let id = resolved_id.unwrap_or_else(|| {
                    self.module_paths
                        .as_ref()
                        .map_or(named, |mp| mp.delayed_signal(named))
                });

                let mut paths = self
                    .module_paths
                    .as_mut()
                    .and_then(|mp| mp.table_of(id).map(|table| (mp, table)));
                for arc in arcs {
                    let SdfDelay::IoPath {
                        input,
                        values,
                        increment,
                        ifnone,
                        ..
                    } = arc
                    else {
                        continue;
                    };
                    let values: Vec<_> = values.iter().map(|t| ann.ticks(t)).collect();
                    let Some((mp, table)) = &mut paths else {
                        // Xezim also accepts annotations on designs with no specify
                        // paths. Retain that destination-level compatibility path.
                        self.sdf_delays[id] =
                            annotate_path_delays([self.sdf_delays[id]; 12], &values, *increment)
                                .into_iter()
                                .max()
                                .unwrap_or(0);
                        continue;
                    };
                    // §32.4.1: a DEVICE delay names no input, and delays every
                    // path into the output.
                    let any_src = input.port.is_empty();
                    let port = if any_src {
                        String::new()
                    } else {
                        full_name(&cell.instance, &input.port)
                    };
                    // Resolve the SDF source to the same child scope as
                    // the destination. Alias chains are followed to their
                    // common root; this avoids choosing a sibling port that
                    // happens to share the same top-level actual.
                    let src = if any_src {
                        None
                    } else if let Some(scope) = resolved_scope.as_deref() {
                        let mut source_root = port.clone();
                        for _ in 0..64 {
                            let next = self.module.port_aliases.iter()
                                .find(|(formal, _)| formal.as_str() == source_root)
                                .map(|(_, actual)| actual.to_string());
                            match next {
                                Some(next) if next != source_root => source_root = next,
                                _ => break,
                            }
                        }

                        let scope_prefix = format!("{scope}.");
                        let mut candidate = None;

                        for (formal, actual) in self.module.port_aliases.iter() {
                            if !formal.starts_with(&scope_prefix) {
                                continue;
                            }

                            let mut root = actual.to_string();
                            for _ in 0..64 {
                                let next = self.module.port_aliases.iter()
                                    .find(|(alias, _)| alias.as_str() == root)
                                    .map(|(_, value)| value.to_string());
                                match next {
                                    Some(next) if next != root => root = next,
                                    _ => break,
                                }
                            }

                            if root == source_root {
                                candidate = self.signal_name_to_id
                                    .get(formal.as_str())
                                    .copied();
                                if candidate.is_some() {
                                    break;
                                }
                            }
                        }

                        candidate.or_else(|| {
                            self.signal_name_to_id.get(port.as_str()).copied()
                        })
                    } else {
                        self.signal_name_to_id.get(port.as_str()).copied()
                    };

                    let cond = input.cond.as_deref().map(normalize_sdf_condition);
                    let mut hit = false;
                    for path in &mut mp.tables[*table] {
                        if !any_src
                            && src.is_none_or(|src| {
                                !path.srcs.iter().any(|&i| mp.srcs[i as usize].sig == src)
                            })
                            || input
                                .edge
                                .as_deref()
                                .is_some_and(|e| path.edge.as_deref() != Some(e))
                            || path.ifnone != *ifnone
                            || cond.as_ref().is_some_and(|c| {
                                path.cond_text
                                    .as_ref()
                                    .is_none_or(|p| *c != normalize_sdf_condition(p))
                            })
                        {
                            continue;
                        }
                        hit = true;
                        let delays = annotate_path_delays(*path.delays, &values, *increment);
                        path.delays = Arc::clone(
                            delay_sets
                                .entry(delays)
                                .or_insert_with(|| Arc::new(delays)),
                        );
                    }
                    if !hit {
                        unmatched += 1;
                        keep_sdf_example(&mut missed, format!("{port} -> {name}"));
                    }
                }
                if let Some((mp, table)) = paths {
                    self.sdf_delays[id] = mp.tables[table]
                        .iter()
                        .flat_map(|p| *p.delays)
                        .max()
                        .unwrap_or(0);
                }
            }
        }
        drop(delay_sets);
        // After the paths: an interconnect delay adds to the delay of its load.
        for cell in &ann.cells {
            for delay in &cell.delays {
                let SdfDelay::Interconnect {
                    source,
                    dest,
                    values,
                    increment,
                } = delay
                else {
                    continue;
                };
                let name = full_name(&cell.instance, dest);
                let Some((id, bit)) = self.sdf_interconnect_terminal(&name) else {
                    unmatched += 1;
                    missed_name(&mut missed, &name);
                    continue;
                };
                // §32.4.4: PORT and NETDELAY name no source; the delay is from
                // every source on the net.
                if !source.is_empty() {
                    let source = full_name(&cell.instance, source);
                    if self
                        .sdf_interconnect_terminal(&source)
                        .is_none_or(|(src, _)| src == id)
                    {
                        unmatched += 1;
                        keep_sdf_example(&mut missed, format!("{source} -> {name}"));
                        continue;
                    }
                }
                let values: Vec<_> = values.iter().map(|t| ann.ticks(t)).collect();
                // §32.4.4: preserve both edge delays across INCREMENT annotations.
                let rise = self.interconnect_rise(id, self.sdf_delays[id]);
                let mut current = [rise; 12];
                current[1] = self.gate_fall_delay_by_id.get(&id).copied().unwrap_or(rise);
                if let Some(bit) = bit {
                    let bits = self.sdf_interconnect_bits.entry(id).or_default();
                    let delay = Arc::make_mut(bits).entry(bit).or_insert(current);
                    *delay = annotate_path_delays(*delay, &values, *increment);
                } else {
                    let delays = annotate_path_delays(current, &values, *increment);
                    self.sdf_delays[id] = delays.into_iter().max().unwrap_or(0);
                    if delays[0] != self.sdf_delays[id] {
                        self.sdf_interconnect_rise.insert(id, delays[0]);
                    } else {
                        self.sdf_interconnect_rise.remove(&id);
                    }
                    self.gate_fall_delay_by_id.insert(id, delays[1]);
                }
                matched_loads.insert((id, bit.map_or(0, |b| b + 1)));
            }
        }
        let (pulsed, missed_pulse) = self.apply_sdf_pulse_limits(&ann.pulse_limits());
        unmatched += missed_pulse.len();
        for m in missed_pulse {
            keep_sdf_example(&mut missed, m);
        }
        let matched = matched.len() + matched_loads.len() + pulsed;
        let no_checks = !ann
            .cells
            .iter()
            .flat_map(|c| &c.delays)
            .any(|d| matches!(d, SdfDelay::TimingCheck { .. }));
        self.sdf_annotation = Some(ann);
        eprintln!("[SDF] annotated {matched} signals with delays");
        if unmatched != 0 {
            eprintln!(
                "[SDF] {unmatched} delay entries matched no path: {}",
                sdf_examples(&missed)
            );
        }
        // IEEE 1497: an SDF file that matches nothing leaves every delay at
        // its specify value. Say so plainly, as the run otherwise looks like
        // an annotated one. A file of TIMINGCHECK entries alone carries no
        // delays to apply.
        if matched == 0 && (unmatched != 0 || no_checks) {
            eprintln!(
                "Warning: SDF annotation applied no delays: no delay entry matched the design. Check the annotation scope, and that the SDF instance and signal names and its DIVIDER match the netlist"
            );
        }
    }

    /// §30.7.3: PATHPULSE and PATHPULSEPERCENT set the reject and error
    /// limits of the matching paths, over their `PATHPULSE$` values and the
    /// pulse options, and turn the pulse model on for those outputs. Returns
    /// the outputs annotated and the entries that matched no path.
    fn apply_sdf_pulse_limits(
        &mut self,
        entries: &[crate::compiler::sdf::SdfPulseLimit],
    ) -> (usize, Vec<String>) {
        let mut missed = Vec::new();
        let mut outputs: HashSet<usize> = HashSet::default();
        let Some(mp) = self.module_paths.as_deref_mut() else {
            missed.extend(entries.iter().map(|e| format!("PATHPULSE {}", e.instance)));
            return (0, missed);
        };
        for e in entries {
            let mut hit = false;
            let prefix = if e.instance.is_empty() { String::new() } else { format!("{}.", e.instance) };
            let src = self.signal_name_to_id.get(e.input.as_str()).copied();
            // The cell's own names: a path output may be known by the name
            // of the net it drives above.
            let cell: HashSet<usize> = if e.output.is_empty() {
                self.signal_name_to_id
                    .iter()
                    .filter(|(n, _)| {
                        n.strip_prefix(prefix.as_str()).is_some_and(|rest| !rest.contains('.'))
                    })
                    .map(|(_, &id)| id)
                    .collect()
            } else {
                self.signal_name_to_id.get(e.output.as_str()).copied().into_iter().collect()
            };
            for (&id, &table) in &mp.dst {
                if !cell.contains(&id) {
                    continue;
                }
                for path in &mut mp.tables[table] {
                    if !e.input.is_empty()
                        && src.is_none_or(|s| !path.srcs.iter().any(|&i| mp.srcs[i as usize].sig == s))
                    {
                        continue;
                    }
                    hit = true;
                    if e.percent {
                        let old = path.pulse_percent.unwrap_or([100.0; 2]);
                        path.pulse_percent = Some([0, 1].map(|k| e.limits[k].unwrap_or(old[k])));
                    } else {
                        let own = path.pulse_limits.unwrap_or([u64::MAX; 2]);
                        path.pulse_limits = Some([0, 1].map(|k| {
                            e.limits[k].map_or(own[k], |v| v.max(0.0) as u64)
                        }));
                        path.pulse_percent = None;
                    }
                    outputs.insert(id);
                }
            }
            if !hit {
                missed.push(format!("PATHPULSE {} -> {}", e.input, e.output));
            }
        }
        if !outputs.is_empty() {
            mp.pulsed.resize(mp.tables.len(), false);
            for id in &outputs {
                let table = mp.dst[id];
                mp.pulsed[table] = true;
            }
        }
        (outputs.len(), missed)
    }

    /// A selected SDF terminal identifies a storage bit of the vector
    /// (§32.4.4). Declared indices may start above zero or ascend.
    fn sdf_interconnect_terminal(&self, terminal: &str) -> Option<(usize, Option<usize>)> {
        if let Some(id) = self.resolve_signal_id(terminal) {
            return Some((id, None));
        }
        let (base, select) = terminal.strip_suffix(']')?.rsplit_once('[')?;
        let base = base.strip_suffix('\\').unwrap_or(base);
        let label = select
            .strip_suffix('\\')
            .unwrap_or(select)
            .parse::<i64>()
            .ok()?;
        let id = self.resolve_signal_id(base)?;
        if self.signal_real[id] {
            return None;
        }
        let (left, right) =
            super::event_bits::vector_decl_dim(&self.module, base, self.signal_widths[id])?;
        (left.min(right)..=left.max(right))
            .contains(&label)
            .then(|| (id, Some(label.abs_diff(right) as usize)))
    }

    pub(super) fn is_annotatable_vector_port(&self, id: usize) -> bool {
        self.preserve_sdf_wiring
            && self.signal_widths[id] > 1
            && self.name_opt(id).is_some_and(|name| {
                matches!(
                    self.vpi_port_directions.get(name),
                    Some(PortDirection::Input | PortDirection::Inout)
                )
            })
    }

    pub(super) fn interconnect_rise(&self, id: usize, fallback: u64) -> u64 {
        self.sdf_interconnect_rise.get(&id).copied().unwrap_or(fallback)
    }

    pub(super) fn has_sdf_interconnect_bits(&self, id: usize) -> bool {
        !self.sdf_interconnect_bits.is_empty() && self.sdf_interconnect_bits.contains_key(&id)
    }

    /// Keep the per-bit transition delay and the pending pulse state independent
    /// for each bit. The same scheduler handles transitions of a specify path.
    pub(super) fn schedule_sdf_interconnect_bits(&mut self, id: usize, value: Value) {
        let rise = self.interconnect_rise(id, self.sdf_delays[id]);
        let fall = self.gate_fall_delay_by_id.get(&id).copied().unwrap_or(rise);
        let delays = self.sdf_interconnect_bits[&id].clone();
        self.schedule_transition_bits(id, value, |bit, transition| {
            delays.get(&bit).map_or_else(
                || if transition == 1 { fall } else { rise },
                |bit_delays| bit_delays[transition],
            )
        });
    }

    /// When the path's inputs last changed on a qualifying edge.
    fn path_input_time(&self, mp: &ModulePaths, path: &PathRt) -> Option<u64> {
        use crate::ast::decl::{TIMING_NEGEDGE, TIMING_POSEDGE};
        let mask = match path.edge.as_deref() {
            Some("posedge") => TIMING_POSEDGE,
            Some("negedge") => TIMING_NEGEDGE,
            Some("edge") => TIMING_POSEDGE | TIMING_NEGEDGE,
            _ => {
                return Some(
                    path.srcs
                        .iter()
                        .map(|&s| {
                            let src = &mp.srcs[s as usize];
                            if self.timing_watch_stale(src.watch, src.sig) {
                                self.time
                            } else {
                                src.last
                            }
                        })
                        .max()
                        .unwrap_or(0),
                );
            }
        };
        path.srcs
            .iter()
            .filter_map(|&s| {
                let src = &mp.srcs[s as usize];
                let (at, transition) = if self.timing_watch_stale(src.watch, src.sig) {
                    (self.time, self.timing_watch_transition(src.watch, src.sig))
                } else {
                    (src.last, src.transition)
                };
                (mask & transition != 0).then_some(at)
            })
            .max()
    }

    fn path_cond_terms(&self, cond: &PathCond) -> Option<Box<[CondTerm]>> {
        match (&cond.source, cond.enable.get().map(|e| &e.kind)) {
            (Some(source), _) => self.cond_terms(&source.flat()),
            // `path_enable_expr` of the condition, restored.
            (None, Some(ExprKind::Binary { left, .. })) => self.cond_terms(left),
            _ => None,
        }
    }

    /// `e` as terms, when it is an `&&` of one-bit signals, `!signal`, and
    /// signals compared with `1'b0` or `1'b1`. It is a known 0, which disables
    /// a module path (§30.4.4.1), exactly when an operand is, and a known 1,
    /// which enables a timing check (§31.7), exactly when all are.
    pub(super) fn cond_terms(&self, e: &Expression) -> Option<Box<[CondTerm]>> {
        let mut terms = Vec::new();
        self.add_cond_terms(e, &mut terms)?;
        Some(terms.into())
    }

    fn add_cond_terms(&self, e: &Expression, terms: &mut Vec<CondTerm>) -> Option<()> {
        const ZERO: u8 = 1 << 0;
        const ONE: u8 = 1 << 1;
        const UNKNOWN: u8 = 1 << 2 | 1 << 3;
        let bit_signal = |e: &Expression| {
            let ExprKind::Ident(name) = &e.kind else {
                return None;
            };
            if name.path.iter().any(|part| !part.selects.is_empty()) {
                return None;
            }
            let sig = self.resolve_ident_id(name, None)?;
            let one_bit = self.signal_widths[sig] == 1
                && self.signal_table[sig].width == 1
                && !self.signal_real[sig];
            one_bit.then_some(sig as u32)
        };
        // An unsigned literal, so the comparison is unsigned as well.
        let bit_literal = |e: &Expression| match &e.kind {
            ExprKind::Number(n) => match &**n {
                NumberLiteral::Integer {
                    size: Some(1),
                    signed: false,
                    value,
                    ..
                } => match value.as_str() {
                    "0" => Some(false),
                    "1" => Some(true),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let e = super::timing_checks::strip_parens(e);
        let (sig, off) = match &e.kind {
            ExprKind::Binary { op, left, right } => {
                if matches!(op, BinaryOp::LogAnd) {
                    self.add_cond_terms(left, terms)?;
                    return self.add_cond_terms(right, terms);
                }
                let left = super::timing_checks::strip_parens(left);
                let right = super::timing_checks::strip_parens(right);
                let (sig, one) = match bit_literal(right) {
                    Some(one) => (bit_signal(left)?, one),
                    None => (bit_signal(right)?, bit_literal(left)?),
                };
                let other = if one { ZERO } else { ONE };
                match op {
                    BinaryOp::Eq => (sig, other),
                    BinaryOp::CaseEq => (sig, other | UNKNOWN),
                    _ => return None,
                }
            }
            ExprKind::Unary { op, operand } if matches!(op, UnaryOp::LogNot) => {
                (bit_signal(super::timing_checks::strip_parens(operand))?, ONE)
            }
            ExprKind::Ident(_) => (bit_signal(e)?, ZERO),
            _ => return None,
        };
        terms.push(CondTerm { sig, off });
        Some(())
    }

    /// The paths of table `k` that apply to the next change of its net:
    /// enabled, and with the latest input change, with the time of that
    /// change; `None` when there is none.
    fn active_module_paths(&mut self, k: usize) -> Option<(Vec<usize>, u64)> {
        let mp = self.module_paths.as_ref()?;
        let cond_true = mp.cond_true;
        let n = mp.tables[k].len();
        let mut enabled = vec![false; n];
        // The conditions to evaluate as expressions.
        let mut exprs: Vec<(usize, Arc<Expression>)> = Vec::new();
        for (i, path) in mp.tables[k].iter().enumerate() {
            enabled[i] = match &path.cond {
                _ if path.ifnone => false,
                None => true,
                Some(cond) => match cond.terms.get_or_init(|| self.path_cond_terms(cond)) {
                    Some(terms) => !terms
                        .iter()
                        .any(|t| t.is_false(&self.signal_table[t.sig as usize])),
                    None => {
                        exprs.push((i, cond.enable()));
                        false
                    }
                },
            };
        }
        for (i, expr) in exprs {
            enabled[i] = cond_true(self, &Some(expr));
        }
        let mp = self.module_paths.as_ref()?;
        let paths = &mp.tables[k];
        for i in 0..n {
            if paths[i].ifnone {
                enabled[i] = !(0..n).any(|j| {
                    enabled[j]
                        && paths[j].cond.is_some()
                        && paths[j].srcs.iter().any(|s| paths[i].srcs.contains(s))
                });
            }
        }
        let times: Vec<Option<u64>> = (0..n)
            .map(|i| {
                enabled[i]
                    .then(|| self.path_input_time(mp, &paths[i]))
                    .flatten()
            })
            .collect();
        let latest = times.iter().copied().flatten().max()?;
        Some(((0..n).filter(|&i| times[i] == Some(latest)).collect(), latest))
    }

    /// The per-transition delays that apply to the next change of the net
    /// with path table `k`, from now; `None` when no path is enabled.
    ///
    /// §30.6: the path delay counts from the input change, so the
    /// distributed delays inside the module that the change has already
    /// taken count towards it, and the larger of the two applies.
    fn module_path_delays(&mut self, k: usize) -> Option<[u64; 12]> {
        let (active, input_time) = self.active_module_paths(k)?;
        let elapsed = self.time.saturating_sub(input_time);
        let paths = &self.module_paths.as_ref()?.tables[k];
        let mut out = [u64::MAX; 12];
        for i in active {
            for (o, d) in out.iter_mut().zip(*paths[i].delays) {
                *o = (*o).min(d);
            }
        }
        Some(out.map(|d| d.saturating_sub(elapsed)))
    }

    /// Schedule `val` onto the path-delayed net `id` (path table `k`): each
    /// bit after the delay of its own transition. Inertial per bit: a bit
    /// already on its way to the same value keeps its pending time, any other
    /// pending change of the net is replaced, and a bit with no delay is
    /// queued for the current time step.
    ///
    /// Out of line so `schedule_delayed_with_delay` stays as small as it was
    /// for designs without module paths.
    #[inline(never)]
    pub(super) fn schedule_module_path(&mut self, id: usize, k: usize, val: Value) {
        if self.pulsed_path_net(id) {
            self.schedule_pulse_path(id, k, &val);
            return;
        }
        let delays = self.module_path_delays(k);
        self.schedule_transition_bits(id, val, |_, transition| {
            delays.map_or(0, |delays| delays[transition])
        });
    }

    /// Whether §30.7 pulse controls filter the changes of net `id`.
    #[inline]
    pub(super) fn pulsed_path_net(&self, id: usize) -> bool {
        self.module_paths
            .as_ref()
            .is_some_and(|mp| mp.pulsed_table_of(id).is_some())
    }

    /// The driver of a pulse-controlled net is back at the net's own value:
    /// the end of a pulse, not a plain cancellation.
    #[inline(never)]
    pub(super) fn end_path_pulse(&mut self, id: usize) {
        if let Some(k) = self.module_paths.as_ref().and_then(|mp| mp.table_of(id)) {
            let val = self.signal_table[id].clone();
            self.schedule_pulse_path(id, k, &val);
        }
    }

    /// `schedule_module_path` for a net with pulse controls (§30.7). Unlike
    /// the plain inertial schedule, a bit can have several changes pending.
    fn schedule_pulse_path(&mut self, id: usize, k: usize, val: &Value) {
        let old = self.signal_table[id].clone();
        let mut pending: Vec<(u64, Value)> = self
            .delayed_updates
            .iter()
            .filter(|(_, sid, _, _)| *sid == id)
            .map(|(t, _, v, _)| (*t, v.clone()))
            .collect();
        pending.sort_by_key(|(t, _)| *t);
        let last = pending.last().map_or(&old, |(_, v)| v);
        let width = (old.width as usize).min(val.width as usize);
        if (0..width).all(|b| last.get_bit_code(b) == val.get_bit_code(b)) {
            return;
        }
        let (active, input_time) = self.active_module_paths(k).unwrap_or((Vec::new(), self.time));
        let elapsed = self.time.saturating_sub(input_time);
        // (when, bit, level) of every pending change of the net.
        let mut changes: Vec<(u64, usize, u8)> = Vec::new();
        for b in 0..width {
            let level = old.get_bit_code(b);
            let mut edges: Vec<(u64, u8)> = Vec::new();
            for (t, v) in &pending {
                let to = v.get_bit_code(b);
                if edges.last().map_or(level, |e| e.1) != to {
                    edges.push((*t, to));
                }
            }
            let to = val.get_bit_code(b);
            let from = edges.last().map_or(level, |e| e.1);
            if let Some(t) = xezim_core::elaborate::path_transition_index(from, to) {
                // The shortest delay of the paths that apply; none: no delay.
                let mut rule = active
                    .iter()
                    .filter_map(|&i| Some(self.module_paths.as_ref()?.tables[k][i].pulse_rule(t)))
                    .min_by_key(|r| r.delay)
                    .unwrap_or_default();
                // §30.6: count time spent inside the module once. Keep the
                // pulse limits based on the full path delay (§30.7.3).
                rule.delay = rule.delay.saturating_sub(elapsed);
                add_path_edge(&mut edges, level, to, self.time, rule);
            }
            changes.extend(edges.into_iter().map(|(t, to)| (t, b, to)));
        }
        self.delayed_updates.cancel(id);
        // Stable: two changes of a bit at one time keep their order.
        changes.sort_by_key(|&(t, _, _)| t);
        let mut cur = old;
        let mut steps: Vec<(u64, Value)> = Vec::new();
        for group in changes.chunk_by(|a, b| a.0 == b.0) {
            for &(_, b, to) in group {
                cur.set_bit_code(b, to);
            }
            steps.push((group[0].0, cur.clone()));
        }
        // Latest first, as in `schedule_transition_bits`.
        for (at, v) in steps.into_iter().rev() {
            self.delayed_updates.push((at, id, v, None));
        }
    }

    fn schedule_transition_bits(
        &mut self,
        id: usize,
        val: Value,
        delay: impl Fn(usize, usize) -> u64,
    ) {
        let old = self.signal_table[id].clone();
        // The net's queued updates, oldest first; each carries every bit
        // changed by the ones before it.
        let mut pending: Vec<(u64, Value)> = Vec::new();
        if self.delayed_updates.count_of(id) != 0 {
            pending = self
                .delayed_updates
                .iter()
                .filter(|(_, sid, _, _)| *sid == id)
                .map(|(t, _, v, _)| (*t, v.clone()))
                .collect();
            pending.sort_by_key(|(t, _)| *t);
            self.delayed_updates.cancel(id);
        }
        let width = (old.width as usize).min(val.width as usize);
        // (when, bit) for every bit that changes.
        let mut when: Vec<(u64, usize)> = Vec::new();
        for b in 0..width {
            let (from, to) = (old.get_bit_code(b), val.get_bit_code(b));
            let Some(t) = xezim_core::elaborate::path_transition_index(from, to) else {
                continue;
            };
            let in_flight = pending
                .last()
                .filter(|(_, v)| v.get_bit_code(b) == to)
                .and_then(|_| pending.iter().find(|(_, v)| v.get_bit_code(b) == to))
                .map(|(t, _)| *t);
            let at = in_flight.unwrap_or_else(|| self.time.saturating_add(delay(b, t)));
            when.push((at, b));
        }
        when.sort_unstable_by_key(|&(t, b)| (t, b));
        let mut cur = old;
        let mut steps: Vec<(u64, Value)> = Vec::new();
        let mut i = 0;
        while i < when.len() {
            let at = when[i].0;
            while i < when.len() && when[i].0 == at {
                let b = when[i].1;
                cur.set_bit_code(b, val.get_bit_code(b));
                i += 1;
            }
            let v = if i == when.len() {
                val.clone()
            } else {
                cur.clone()
            };
            steps.push((at, v));
        }
        // Latest first: `schedule_delayed_slice` and UDP outputs compose
        // onto the FIRST queued update of a net, which must be the one that
        // leaves it at its final value. A bit with no delay (no enabled path)
        // is queued at the current time; the scheduler applies it in the
        // next delta of this time step.
        for (at, v) in steps.into_iter().rev() {
            self.delayed_updates.push((at, id, v, None));
        }
    }
}

/// Keep the first three examples in lexical order and one overflow marker.
fn keep_sdf_example(missed: &mut Vec<String>, example: String) {
    let slot = missed.partition_point(|s| s < &example);
    if slot < 4 {
        missed.insert(slot, example);
        missed.truncate(4);
    }
}

fn sdf_examples(missed: &[String]) -> String {
    let mut text = missed[..missed.len().min(3)].join(", ");
    if missed.len() > 3 {
        text.push_str(", ...");
    }
    text
}
