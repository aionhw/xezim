//! Native database payload for §40.3.2 save/merge and §19.9 group loads.
//! Never restore live handles, expressions or scheduler state from a report.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

    fn cov_signature(&self) -> u64 {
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
            for b in &c.branches {
                (b.scope, b.span.start, b.span.end, b.kind).hash(&mut h);
                for arm in &b.arms {
                    (arm.span.start, arm.span.end, &arm.label).hash(&mut h);
                }
            }
            for cond in &c.conditions {
                (cond.scope, cond.span.start, cond.span.end, cond.kind, cond.false_includes_true).hash(&mut h);
            }
            for expr in &c.expressions {
                (expr.scope, expr.span.start, expr.span.end, expr.kind).hash(&mut h);
            }
            for f in &c.fsms {
                (f.scope, &f.var, f.width, f.arc.len()).hash(&mut h);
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

    fn merge_code_counts(
        &mut self,
        ids: Vec<u32>,
        values: Option<Vec<u64>>,
    ) -> Result<(), ()> {
        let Some(values) = values else {
            return Ok(());
        };
        if ids.len() != values.len()
            || ids.iter().any(|&id| id as usize >= self.code_cov_hits.len())
        {
            return Err(());
        }
        for (id, n) in ids.into_iter().zip(values) {
            let count = &mut self.code_cov_hits[id as usize];
            *count = count.saturating_add(n);
        }
        Ok(())
    }

    fn merge_persisted_code_counts(
        &mut self,
        branches: Option<Vec<u64>>,
        conditions: Option<Vec<u64>>,
        expressions: Option<Vec<u64>>,
        transitions: Option<Vec<u64>>,
    ) -> Result<(), ()> {
        let Some(c) = self.code_cov.as_ref() else {
            return Ok(());
        };
        let branch_ids: Vec<u32> = c
            .branches
            .iter()
            .flat_map(|b| b.entry.into_iter().chain(b.arms.iter().filter_map(|a| a.counter)))
            .collect();
        let condition_ids: Vec<u32> = c
            .conditions
            .iter()
            .flat_map(|cond| [cond.true_counter, cond.false_counter])
            .collect();
        let expression_ids: Vec<u32> = c
            .expressions
            .iter()
            .flat_map(|expr| [expr.true_counter, expr.false_counter])
            .collect();
        let transition_ids: Vec<u32> = c
            .fsms
            .iter()
            .flat_map(|f| f.arc.iter().copied().filter(|&arc| arc != u32::MAX))
            .collect();

        self.merge_code_counts(branch_ids, branches)?;
        self.merge_code_counts(condition_ids, conditions)?;
        self.merge_code_counts(expression_ids, expressions)?;
        self.merge_code_counts(transition_ids, transitions)?;
        Ok(())
    }

    pub(in crate::compiler::simulator) fn native_coverage(
        &self,
        ty: Option<i64>,
    ) -> Result<String, serde_json::Error> {
        let mut db = Database {
            design: self.cov_signature(),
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
                let branch_ids: Vec<u32> = c
                    .branches
                    .iter()
                    .flat_map(|b| {
                        b.entry.into_iter().chain(b.arms.iter().filter_map(|a| a.counter))
                    })
                    .collect();
                if !branch_ids.is_empty() {
                    db.branches = Some(branch_ids.iter().map(|&id| hit(id)).collect());
                }
                let condition_ids: Vec<u32> = c
                    .conditions
                    .iter()
                    .flat_map(|cond| [cond.true_counter, cond.false_counter])
                    .collect();
                if !condition_ids.is_empty() {
                    db.conditions = Some(condition_ids.iter().map(|&id| hit(id)).collect());
                }
                let expression_ids: Vec<u32> = c
                    .expressions
                    .iter()
                    .flat_map(|expr| [expr.true_counter, expr.false_counter])
                    .collect();
                if !expression_ids.is_empty() {
                    db.expressions = Some(expression_ids.iter().map(|&id| hit(id)).collect());
                }
                let transition_ids: Vec<u32> = c
                    .fsms
                    .iter()
                    .flat_map(|f| f.arc.iter().copied().filter(|&arc| arc != u32::MAX))
                    .collect();
                if !transition_ids.is_empty() {
                    db.fsm_transitions = Some(transition_ids.iter().map(|&id| hit(id)).collect());
                }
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
        if db.design != self.cov_signature() {
            return Self::cov_status(SV_COV_ERROR);
        }
        let missing = || Self::cov_status(SV_COV_NOCOV);
        let invalid = || Self::cov_status(SV_COV_ERROR);
        match ty {
            None => {
                let persisted_code = (
                    db.branches.clone(),
                    db.conditions.clone(),
                    db.expressions.clone(),
                    db.fsm_transitions.clone(),
                );
                if !db.groups.is_empty()
                    && !self
                        .cg_heap
                        .iter()
                        .flatten()
                        .map(|g| &g.cg_name)
                        .eq(db.groups.iter().map(|g| &g.name))
                {
                    return invalid();
                }
                for (id, row) in self
                    .cg_heap
                    .iter()
                    .enumerate()
                    .filter_map(|(i, g)| g.as_ref().map(|_| i))
                    .zip(db.groups)
                {
                    self.coverage_control
                        .loaded
                        .entry(id)
                        .or_default()
                        .push(row);
                }
                if self
                    .merge_persisted_code_counts(
                        persisted_code.0,
                        persisted_code.1,
                        persisted_code.2,
                        persisted_code.3,
                    )
                    .is_err()
                {
                    return invalid();
                }
            }
            Some(SV_COV_STATEMENT | SV_COV_FSM_STATE) => {
                let Some(c) = self.code_cov.as_ref() else {
                    return missing();
                };
                let (ids, values): (Vec<u32>, _) = if ty == Some(SV_COV_STATEMENT) {
                    (c.stmts.iter().map(|s| s.counter).collect(), db.statements)
                } else {
                    (
                        c.fsms
                            .iter()
                            .flat_map(|f| f.states.iter().map(|s| s.counter))
                            .collect(),
                        db.states,
                    )
                };
                let Some(values) = values else {
                    return missing();
                };
                if ids.len() != values.len()
                    || ids
                        .iter()
                        .any(|&id| id as usize >= self.code_cov_hits.len())
                {
                    return invalid();
                }
                for (id, n) in ids.into_iter().zip(values) {
                    let count = &mut self.code_cov_hits[id as usize];
                    *count = count.saturating_add(n);
                }
            }
            Some(SV_COV_TOGGLE) => {
                let Some(values) = db.toggles else {
                    return missing();
                };
                let Some(t) = self.code_cov.as_mut().and_then(|c| c.toggle.as_mut()) else {
                    return missing();
                };
                if values.len() != t.rise.len() {
                    return invalid();
                }
                for (i, (r, f)) in values.into_iter().enumerate() {
                    t.rise[i] = t.rise[i].saturating_add(r);
                    t.fall[i] = t.fall[i].saturating_add(f);
                }
            }
            Some(SV_COV_ASSERTION) => {
                let Some(rows) = db.assertions else {
                    return missing();
                };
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
            _ => return invalid(),
        }
        Self::cov_status(SV_COV_OK)
    }
}
