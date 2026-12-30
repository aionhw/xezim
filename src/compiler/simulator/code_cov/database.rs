//! Native database payload for §40.3.2 save/merge and §19.9 group loads.
//! Never restore live handles, expressions or scheduler state from a report.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::hash::{Hash, Hasher};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Group {
    name: String,
    samples: u64,
    bins: BTreeMap<String, u64>,
    cross_bins: BTreeMap<String, u64>,
    points: BTreeMap<String, Vec<(Value, u64)>>,
    crosses: BTreeMap<String, Vec<(Vec<Value>, u64)>>,
}
#[derive(Serialize, Deserialize, Default)]
struct Database {
    design: u64,
    groups: Vec<Group>,
    // Counter layout is checked before any observations are applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    statements: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    states: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    toggles: Option<Vec<(u32, u32)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assertions: Option<BTreeMap<String, BTreeMap<usize, [u64; 2]>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    branches: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conditions: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expressions: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fsm_transitions: Option<Vec<u64>>,
}
fn add<K: Eq + Hash>(to: &mut HashMap<K, u64>, key: K, n: u64) {
    let v = to.entry(key).or_default();
    *v = v.saturating_add(n);
}
// The order within each group is shared by the writer and the loader.
impl CodeCov {
    fn branch_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.branches.iter().flat_map(|b| {
            b.entry
                .into_iter()
                .chain(b.arms.iter().filter_map(|a| a.counter))
        })
    }
    fn condition_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.conditions
            .iter()
            .flat_map(|c| [c.true_counter, c.false_counter])
    }
    fn expression_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.expressions
            .iter()
            .flat_map(|e| [e.true_counter, e.false_counter])
    }
    fn transition_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.fsms
            .iter()
            .flat_map(|f| f.arc.iter().copied().filter(|&id| id != u32::MAX))
    }
}

impl Simulator {
    // §19.9: imported counts contribute to type queries and subsequent
    // saves, but do not change a live object's get_inst_coverage().
    pub(in crate::compiler::simulator) fn cg_with_history<'a>(
        &self,
        id: usize,
        live: &'a CovergroupInstance,
    ) -> std::borrow::Cow<'a, CovergroupInstance> {
        let Some(rows) = self.coverage_control.loaded.get(&id) else {
            return std::borrow::Cow::Borrowed(live);
        };
        let mut g = live.clone();
        for row in rows.iter().cloned() {
            g.sample_count = g.sample_count.saturating_add(row.samples);
            for (k, n) in row.bins {
                add(&mut g.bin_hits, k, n);
            }
            for (k, n) in row.cross_bins {
                add(&mut g.cross_bin_hits, k, n);
            }
            for (k, hits) in row.points {
                let dest = g.point_hits.entry(k).or_default();
                for (v, n) in hits {
                    add(dest, v, n);
                }
            }
            for (k, hits) in row.crosses {
                let dest = g.cross_hits.entry(k).or_default();
                for (v, n) in hits {
                    add(dest, v, n);
                }
            }
        }
        std::borrow::Cow::Owned(g)
    }

    fn cov_signature(&self, extended: bool) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.module.name.hash(&mut h);
        self.module.source_texts.hash(&mut h);
        for inst in &self.module.instances {
            (&inst.path, &inst.def_name).hash(&mut h);
        }
        if let Some(c) = &self.code_cov {
            for s in &c.scopes {
                (&s.name, &s.unit).hash(&mut h);
            }
            for s in &c.stmts {
                (s.scope, s.span.start, s.span.end, s.kind).hash(&mut h);
            }
            if extended {
                for b in &c.branches {
                    (b.scope, b.span.start, b.span.end, b.kind, b.entry).hash(&mut h);
                    for arm in &b.arms {
                        (arm.span.start, arm.span.end, &arm.label, arm.counter).hash(&mut h);
                    }
                }
                for cond in &c.conditions {
                    (
                        cond.scope,
                        cond.span.start,
                        cond.span.end,
                        cond.kind,
                        cond.false_includes_true,
                    )
                        .hash(&mut h);
                }
                for expr in &c.expressions {
                    (expr.scope, expr.span.start, expr.span.end, expr.kind).hash(&mut h);
                }
            }
            for f in &c.fsms {
                (f.scope, &f.var, f.width).hash(&mut h);
                if extended {
                    f.arc.hash(&mut h);
                }
                for s in &f.states {
                    (&s.name, s.value).hash(&mut h);
                }
            }
            if let Some(t) = &c.toggle {
                (&t.names, &t.width).hash(&mut h);
            }
        }
        h.finish()
    }

    pub(in crate::compiler::simulator) fn native_coverage(
        &self,
        ty: Option<i64>,
    ) -> Result<String, serde_json::Error> {
        let mut db = Database {
            design: self.cov_signature(true),
            ..Database::default()
        };
        let requested = |t| ty.is_none() || ty == Some(t);
        if let Some(c) = &self.code_cov {
            let hit = |id: u32| self.code_cov_hits.get(id as usize).copied().unwrap_or(0);
            if requested(SV_COV_STATEMENT) && !c.stmts.is_empty() {
                db.statements = Some(c.stmts.iter().map(|s| hit(s.counter)).collect());
            }
            if requested(SV_COV_FSM_STATE) && !c.fsms.is_empty() {
                db.states = Some(
                    c.fsms
                        .iter()
                        .flat_map(|f| f.states.iter().map(|s| hit(s.counter)))
                        .collect(),
                );
            }
            if ty.is_none() {
                let nonempty = |counts: Vec<u64>| (!counts.is_empty()).then_some(counts);
                db.branches = nonempty(c.branch_ids().map(hit).collect());
                db.conditions = nonempty(c.condition_ids().map(hit).collect());
                db.expressions = nonempty(c.expression_ids().map(hit).collect());
                db.fsm_transitions = nonempty(c.transition_ids().map(hit).collect());
            }
            if requested(SV_COV_TOGGLE)
                && let Some(t) = &c.toggle
            {
                db.toggles = Some(t.rise.iter().copied().zip(t.fall.iter().copied()).collect());
            }
        }
        if requested(SV_COV_ASSERTION) && !self.coverage_control.attempts.is_empty() {
            db.assertions = Some(self.coverage_control.attempts.clone());
        }
        if ty.is_none() {
            for (id, g) in self.cg_heap.iter().enumerate() {
                let Some(g) = g else { continue };
                let g = self.cg_with_history(id, g);
                db.groups.push(Group {
                    name: g.cg_name.clone(),
                    samples: g.sample_count,
                    bins: g.bin_hits.iter().map(|(k, v)| (k.clone(), *v)).collect(),
                    cross_bins: g
                        .cross_bin_hits
                        .iter()
                        .map(|(k, v)| (k.clone(), *v))
                        .collect(),
                    points: g
                        .point_hits
                        .iter()
                        .map(|(k, v)| (k.clone(), v.iter().map(|(x, n)| (x.clone(), *n)).collect()))
                        .collect(),
                    crosses: g
                        .cross_hits
                        .iter()
                        .map(|(k, v)| (k.clone(), v.iter().map(|(x, n)| (x.clone(), *n)).collect()))
                        .collect(),
                });
            }
        }
        serde_json::to_string(&db)
    }
    pub(in crate::compiler::simulator) fn cov_save(&mut self, args: &[Expression]) -> Value {
        let [ty, name] = args else {
            return Self::cov_status(SV_COV_ERROR);
        };
        let ty = self.eval_expr(ty).to_i64().unwrap_or(-1);
        let name = self.eval_expr(name).to_sv_string();
        self.cov_save_raw(ty, &name)
    }

    pub(in crate::compiler::simulator) fn cov_save_raw(&mut self, ty: i64, name: &str) -> Value {
        let c = self.code_cov.as_ref();
        let exists = match ty {
            SV_COV_STATEMENT => c.is_some_and(|c| !c.stmts.is_empty()),
            SV_COV_FSM_STATE => c.is_some_and(|c| !c.fsms.is_empty()),
            SV_COV_TOGGLE => c.is_some_and(|c| c.toggle.is_some()),
            SV_COV_ASSERTION => !self.coverage_control.attempts.is_empty(),
            _ => return Self::cov_status(SV_COV_ERROR),
        };
        if !exists {
            return Self::cov_status(SV_COV_NOCOV);
        }
        let path = if name.is_empty() {
            coverage_db_path()
        } else {
            name.into()
        };
        Self::cov_status(if self.write_coverage_database(&path, Some(ty)) {
            SV_COV_OK
        } else {
            SV_COV_ERROR
        })
    }

    pub(in crate::compiler::simulator) fn cov_load(
        &mut self,
        name: &str,
        args: &[Expression],
    ) -> Value {
        let (ty, path) = match (name, args) {
            ("$load_coverage_db", [path]) => (None, path),
            ("$coverage_merge", [ty, path]) => {
                (Some(self.eval_expr(ty).to_i64().unwrap_or(-1)), path)
            }
            _ => return Self::cov_status(SV_COV_ERROR),
        };
        let path = self.eval_expr(path).to_sv_string();
        if path.is_empty() {
            self.warn_system_task_once(name, &format!("Warning: {name} requires a database name"));
            return Self::cov_status(SV_COV_ERROR);
        }
        let result = self.cov_load_raw(ty, &path);
        if ty.is_none() && result.to_i64() == Some(SV_COV_ERROR) {
            self.warn_system_task_once(name, &format!("Warning: {name}: cannot load '{path}'"));
        }
        result
    }

    // §19.9: distribute saved group rows by covergroup type name. Rows for
    // instances that already exist are attached immediately; rows for types
    // not yet constructed wait until a matching instance is created.
    fn queue_loaded_groups(&mut self, groups: Vec<Group>) {
        let mut pending: BTreeMap<String, VecDeque<Group>> = BTreeMap::new();
        for group in groups {
            pending
                .entry(group.name.clone())
                .or_default()
                .push_back(group);
        }
        for id in 0..self.cg_heap.len() {
            let Some(name) = self.cg_heap[id].as_ref().map(|g| g.cg_name.clone()) else {
                continue;
            };
            if let Some(row) = pending.get_mut(&name).and_then(|q| q.pop_front()) {
                self.coverage_control
                    .loaded
                    .entry(id)
                    .or_default()
                    .push(row);
            }
        }
        for (name, rows) in pending {
            if !rows.is_empty() {
                self.coverage_control
                    .pending
                    .entry(name)
                    .or_default()
                    .extend(rows);
            }
        }
    }

    pub(in crate::compiler::simulator) fn apply_pending_covergroup(
        &mut self,
        handle: usize,
        cg_name: &str,
    ) {
        let Some(rows) = self.coverage_control.pending.get_mut(cg_name) else {
            return;
        };
        if let Some(row) = rows.pop_front() {
            self.coverage_control
                .loaded
                .entry(handle)
                .or_default()
                .push(row);
        }
        if rows.is_empty() {
            self.coverage_control.pending.remove(cg_name);
        }
    }

    pub(in crate::compiler::simulator) fn cov_load_raw(
        &mut self,
        ty: Option<i64>,
        name: &str,
    ) -> Value {
        #[derive(Deserialize)]
        struct File {
            xezim_counts: Database,
        }
        let Ok(file) = std::fs::File::open(name) else {
            return Self::cov_status(SV_COV_ERROR);
        };
        let Ok(File { xezim_counts: db }) = serde_json::from_reader(std::io::BufReader::new(file))
        else {
            return Self::cov_status(SV_COV_ERROR);
        };
        // Older files predate the extra counter groups and their layout hash.
        let extended = db.branches.is_some()
            || db.conditions.is_some()
            || db.expressions.is_some()
            || db.fsm_transitions.is_some();
        let invalid = || Self::cov_status(SV_COV_ERROR);
        if db.design != self.cov_signature(true)
            && (extended || db.design != self.cov_signature(false))
        {
            return invalid();
        }
        let cov = self.code_cov.as_ref();
        match ty {
            None => {
                if !db
                    .groups
                    .iter()
                    .all(|g| self.module.covergroups.contains_key(&g.name))
                {
                    return invalid();
                }
            }
            Some(SV_COV_STATEMENT) if db.statements.is_some() && cov.is_some() => {}
            Some(SV_COV_FSM_STATE) if db.states.is_some() && cov.is_some() => {}
            Some(SV_COV_TOGGLE)
                if db.toggles.is_some() && cov.is_some_and(|c| c.toggle.is_some()) => {}
            Some(SV_COV_ASSERTION) if db.assertions.is_some() => {}
            Some(SV_COV_STATEMENT | SV_COV_FSM_STATE | SV_COV_TOGGLE | SV_COV_ASSERTION) => {
                return Self::cov_status(SV_COV_NOCOV);
            }
            _ => return invalid(),
        }
        // Validate the entire requested layout before changing any live counts.
        let requested = |t| ty.is_none() || ty == Some(t);
        let mut pending = Vec::new();
        let mut stage = |ids: &mut dyn Iterator<Item = u32>, values: Option<Vec<u64>>| {
            if let Some(values) = values {
                for count in values {
                    let Some(id) = ids.next() else { return false };
                    if id as usize >= self.code_cov_hits.len() {
                        return false;
                    }
                    pending.push((id, count));
                }
                if ids.next().is_some() {
                    return false;
                }
            }
            true
        };
        if requested(SV_COV_STATEMENT)
            && !stage(
                &mut cov
                    .into_iter()
                    .flat_map(|c| c.stmts.iter().map(|s| s.counter)),
                db.statements,
            )
        {
            return invalid();
        }
        if requested(SV_COV_FSM_STATE)
            && !stage(
                &mut cov.into_iter().flat_map(|c| {
                    c.fsms
                        .iter()
                        .flat_map(|f| f.states.iter().map(|s| s.counter))
                }),
                db.states,
            )
        {
            return invalid();
        }
        if ty.is_none()
            && (!stage(
                &mut cov.into_iter().flat_map(|c| c.branch_ids()),
                db.branches,
            ) || !stage(
                &mut cov.into_iter().flat_map(|c| c.condition_ids()),
                db.conditions,
            ) || !stage(
                &mut cov.into_iter().flat_map(|c| c.expression_ids()),
                db.expressions,
            ) || !stage(
                &mut cov.into_iter().flat_map(|c| c.transition_ids()),
                db.fsm_transitions,
            ))
        {
            return invalid();
        }
        if requested(SV_COV_TOGGLE)
            && let Some(values) = db.toggles
        {
            let Some(t) = self.code_cov.as_mut().and_then(|c| c.toggle.as_mut()) else {
                return invalid();
            };
            if values.len() != t.rise.len() || values.len() != t.fall.len() {
                return invalid();
            }
            for (i, (r, f)) in values.into_iter().enumerate() {
                t.rise[i] = t.rise[i].saturating_add(r);
                t.fall[i] = t.fall[i].saturating_add(f);
            }
        }
        for (id, n) in pending {
            let count = &mut self.code_cov_hits[id as usize];
            *count = count.saturating_add(n);
        }
        if ty.is_none() {
            self.queue_loaded_groups(db.groups);
        }
        if requested(SV_COV_ASSERTION)
            && let Some(rows) = db.assertions
        {
            for (scope, sites) in rows {
                let dest = self.coverage_control.attempts.entry(scope).or_default();
                for (id, [pass, fail]) in sites {
                    let counts = dest.entry(id).or_default();
                    counts[0] = counts[0].saturating_add(pass);
                    counts[1] = counts[1].saturating_add(fail);
                    let s = self.assertion_stats.entry(id).or_default();
                    s.pass_count = s.pass_count.saturating_add(pass);
                    s.fail_count = s.fail_count.saturating_add(fail);
                }
            }
        }
        Self::cov_status(SV_COV_OK)
    }
}
