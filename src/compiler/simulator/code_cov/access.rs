//! IEEE 1800 §40.3.2. Select instances before changing counters. The
//! interpreter, compiled blocks and checkpoint restores share these masks.
use super::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(in crate::compiler::simulator) struct Control {
    pub(super) counters: BTreeSet<u32>,
    pub(super) toggles: BTreeSet<usize>,
    assertions: BTreeSet<String>,
    pub(super) loaded: BTreeMap<usize, Vec<super::database::Group>>,
    // §19.9: saved rows whose covergroup type has not been constructed yet;
    // each row is moved into `loaded` when a matching instance is created.
    #[serde(default)]
    pub(super) pending: BTreeMap<String, VecDeque<super::database::Group>>,
    site_overrides: BTreeMap<String, BTreeSet<usize>>,
    // The report aggregates source sites. Retain each instance's share so
    // that resetting one cannot erase a sibling's results.
    pub(super) attempts: BTreeMap<String, BTreeMap<usize, [u64; 2]>>,
}
impl Control {
    // A scope supplies the default. A later directive-level command may
    // override either a stopped or a running scope until its next command.
    fn assertion_stopped(&self, scope: &str, key: usize) -> bool {
        self.assertions.contains(scope)
            ^ self
                .site_overrides
                .get(scope)
                .is_some_and(|s| s.contains(&key))
    }

    pub(in crate::compiler::simulator) fn record(
        &mut self,
        scope: &str,
        key: usize,
        pass: bool,
    ) -> bool {
        let scope = scope.trim_matches('.');
        if self.assertion_stopped(scope, key) {
            return false;
        }
        if !self.attempts.contains_key(scope) {
            self.attempts.insert(scope.to_owned(), Default::default());
        }
        let pair = self
            .attempts
            .get_mut(scope)
            .unwrap()
            .entry(key)
            .or_default();
        let count = &mut pair[usize::from(!pass)];
        *count = count.saturating_add(1);
        true
    }
}

#[derive(Default)]
struct Selection {
    counters: BTreeSet<u32>,
    toggles: BTreeSet<usize>,
    assertions: BTreeSet<String>,
    limited: bool,
}
impl Simulator {
    // §27.6: a generate scope belongs to its containing module. Use the
    // module for file lookup and selection, and the full path for counters.
    pub(in crate::compiler::simulator) fn coverage_owner<'a>(&self, mut path: &'a str) -> &'a str {
        while !path.is_empty() && self.instance_by_path(path).is_none() {
            path = path.rsplit_once('.').map_or("", |(base, _)| base);
        }
        path
    }

    fn cov_target(&mut self, name: &Expression) -> (String, bool) {
        if matches!(&name.kind, ExprKind::SystemCall(c) if c.name == "$root") {
            return ("$root".to_owned(), false);
        }
        if let ExprKind::Ident(h) = &name.kind {
            // A scope is resolved as an instance, not as a signal with
            // the same name. Keep the top distinct from the whole design.
            if matches!(h.root, Some(crate::ast::expr::HierRoot::Root))
                || h.path.first().is_some_and(|seg| seg.name.name == "$root")
            {
                return (self.resolve_hier_name_slow(h), false);
            }
            if let Some(path) = self.assert_ctl_target(name) {
                if path.is_empty() {
                    return (self.module.name.clone(), false);
                }
                if self.instance_by_path(&path).is_some() {
                    return (path, false);
                }
            }
        }
        (self.system_string_arg(name), true)
    }

    fn cov_mode(&mut self, expr: &Expression) -> i64 {
        // The legacy ("", "") spelling selects the entire design.
        if matches!(&expr.kind, ExprKind::StringLiteral(s) if s.is_empty()) {
            return 0;
        }
        self.eval_expr(expr).to_i64().unwrap_or(-1)
    }

    fn cov_selection(&mut self, ty: i64, args: &[Expression]) -> Option<Selection> {
        let [mode, name] = args else { return None };
        let mode = self.cov_mode(mode);
        let (target, literal) = self.cov_target(name);
        self.cov_selection_raw(ty, mode, Some(&target), literal)
    }

    fn cov_selection_raw(
        &mut self,
        ty: i64,
        mode: i64,
        target: Option<&str>,
        literal: bool,
    ) -> Option<Selection> {
        let target = target.unwrap_or("");
        let all = (target.is_empty() && (!literal || mode == 0)) || target == "$root";
        let descend = match mode {
            10 => false,
            11 => true,
            0 if all => true,
            _ => return None,
        };
        if !matches!(
            ty,
            SV_COV_STATEMENT | SV_COV_FSM_STATE | SV_COV_TOGGLE | SV_COV_ASSERTION
        ) {
            return None;
        }
        let top = &self.module.name;
        let target = target.strip_prefix("$root.").unwrap_or(&target);
        // VPI handles and SV instance expressions have already been
        // resolved. Requalifying them in the caller can select a second
        // instance with the same name.
        let mut roots = Vec::new();
        if target == top {
            roots.push("");
        }
        if literal {
            for inst in &self.module.instances {
                if inst.def_name == target {
                    roots.push(inst.path.as_str());
                }
            }
        } else if self.instance_by_path(target).is_some() {
            roots.push(target);
        } else if let Some(path) = target.strip_prefix(top).and_then(|s| s.strip_prefix('.')) {
            if self.instance_by_path(path).is_some() {
                roots.push(path);
            }
        }
        if !all && roots.is_empty() {
            return None;
        }
        let matches = |path: &str| {
            all || roots.iter().any(|root| {
                path == *root
                    || (descend
                        && (root.is_empty()
                            || path.strip_prefix(root).is_some_and(|s| s.starts_with('.'))))
            })
        };
        let mut sel = Selection::default();
        if ty == SV_COV_ASSERTION {
            for path in std::iter::once("")
                .chain(self.module.instances.iter().map(|i| i.path.as_str()))
                .chain(self.coverage_control.attempts.keys().map(String::as_str))
            {
                if matches(self.coverage_owner(path)) {
                    sel.assertions.insert(path.to_owned());
                }
            }
        } else if let Some(cov) = self.code_cov.as_ref() {
            if !cov.limit.is_empty() {
                sel.limited = std::iter::once("")
                    .chain(self.module.instances.iter().map(|i| i.path.as_str()))
                    .any(|path| {
                        matches(path)
                            && !cov.limit.iter().any(|prefix| {
                                let prefix = prefix
                                    .strip_prefix(top)
                                    .and_then(|s| s.strip_prefix('.'))
                                    .unwrap_or(prefix);
                                prefix == top
                                    || path == prefix
                                    || path
                                        .strip_prefix(prefix)
                                        .is_some_and(|s| s.starts_with('.'))
                            })
                    });
            }
            let scopes: Vec<_> = cov
                .scopes
                .iter()
                .map(|s| {
                    let path = if &s.name == top {
                        ""
                    } else {
                        s.name
                            .strip_prefix(top)
                            .and_then(|s| s.strip_prefix('.'))
                            .unwrap_or(&s.name)
                    };
                    matches(path) || (literal && s.unit == target)
                })
                .collect();
            match ty {
                SV_COV_STATEMENT => sel.counters.extend(
                    cov.stmts
                        .iter()
                        .filter(|s| scopes[s.scope as usize])
                        .map(|s| s.counter),
                ),
                SV_COV_TOGGLE => {
                    if let Some(t) = &cov.toggle {
                        sel.toggles.extend(
                            t.names
                                .iter()
                                .filter(|(s, _, _)| scopes[*s as usize])
                                .map(|(_, _, k)| *k as usize),
                        );
                    }
                }
                SV_COV_FSM_STATE => {
                    for f in &cov.fsms {
                        if scopes[f.scope as usize] {
                            sel.counters.extend(f.states.iter().map(|s| s.counter));
                        }
                    }
                }
                _ => {}
            }
        }
        Some(sel)
    }
    pub(in crate::compiler::simulator) fn cov_control(&mut self, args: &[Expression]) -> Value {
        let [cmd, ty, rest @ ..] = args else {
            return Self::cov_status(SV_COV_ERROR);
        };
        let cmd = self.eval_expr(cmd).to_i64().unwrap_or(-1);
        let ty = self.eval_expr(ty).to_i64().unwrap_or(-1);
        let [mode, name] = rest else {
            return Self::cov_status(SV_COV_ERROR);
        };
        let mode = self.cov_mode(mode);
        let (target, literal) = self.cov_target(name);
        Self::cov_status(self.cov_control_raw(cmd, ty, mode, Some(&target), literal))
    }

    // §40.5.3: an assertion handle selects just one directive, even
    // when other assertions share its instance.
    pub(in crate::compiler::simulator) fn cov_assertion_control(
        &mut self,
        cmd: i64,
        scope: &str,
        key: usize,
    ) -> i64 {
        let control = &mut self.coverage_control;
        match cmd {
            SV_COV_CHECK => return i64::from(!control.assertion_stopped(scope, key)),
            SV_COV_START | SV_COV_STOP => {
                if (cmd == SV_COV_STOP) != control.assertions.contains(scope) {
                    control
                        .site_overrides
                        .entry(scope.to_owned())
                        .or_default()
                        .insert(key);
                } else if let Some(sites) = control.site_overrides.get_mut(scope) {
                    sites.remove(&key);
                }
            }
            SV_COV_RESET => {
                if let Some(pair) = control
                    .attempts
                    .get_mut(scope)
                    .and_then(|r| r.get_mut(&key))
                {
                    if let Some(stats) = self.assertion_stats.get_mut(&key) {
                        stats.pass_count = stats.pass_count.saturating_sub(pair[0]);
                        stats.fail_count = stats.fail_count.saturating_sub(pair[1]);
                    }
                    *pair = [0; 2];
                }
            }
            _ => return SV_COV_ERROR,
        }
        SV_COV_OK
    }

    pub(in crate::compiler::simulator) fn cov_control_raw(
        &mut self,
        cmd: i64,
        ty: i64,
        mode: i64,
        target: Option<&str>,
        literal: bool,
    ) -> i64 {
        let Some(sel) = self.cov_selection_raw(ty, mode, target, literal) else {
            return SV_COV_ERROR;
        };
        let control = &mut self.coverage_control;
        let mut active = 0;
        let mut sites = 0;
        let mut enable = |stopped: bool| {
            sites += 1;
            if !stopped {
                active += 1;
            }
        };
        for &id in &sel.counters {
            enable(control.counters.contains(&id));
            match cmd {
                SV_COV_STOP => {
                    control.counters.insert(id);
                }
                SV_COV_START => {
                    control.counters.remove(&id);
                }
                SV_COV_RESET => {
                    if let Some(c) = self.code_cov_hits.get_mut(id as usize) {
                        *c = 0;
                    }
                }
                _ => {}
            }
        }
        for scope in sel.assertions {
            if let Some(rows) = control.attempts.get(&scope) {
                for &key in rows.keys() {
                    enable(control.assertion_stopped(&scope, key));
                }
            }
            match cmd {
                SV_COV_STOP => {
                    control.site_overrides.remove(&scope);
                    control.assertions.insert(scope);
                }
                SV_COV_START => {
                    control.assertions.remove(&scope);
                    control.site_overrides.remove(&scope);
                }
                SV_COV_RESET => {
                    if let Some(rows) = control.attempts.get_mut(&scope) {
                        for (key, counts) in rows {
                            if let Some(s) = self.assertion_stats.get_mut(key) {
                                s.pass_count = s.pass_count.saturating_sub(counts[0]);
                                s.fail_count = s.fail_count.saturating_sub(counts[1]);
                            }
                            *counts = [0; 2];
                        }
                    }
                }
                _ => {}
            }
        }
        let mut resync = BTreeSet::new();
        if let Some(t) = self.code_cov.as_mut().and_then(|c| c.toggle.as_mut()) {
            for k in sel.toggles {
                enable(control.toggles.contains(&k));
                match cmd {
                    SV_COV_STOP => {
                        control.toggles.insert(k);
                    }
                    SV_COV_START => {
                        if control.toggles.remove(&k) {
                            resync.insert(k);
                        }
                    }
                    SV_COV_RESET => {
                        let b = t.bit0[k] as usize;
                        let range = b..b + t.width[k] as usize;
                        t.rise[range.clone()].fill(0);
                        t.fall[range.clone()].fill(0);
                        t.t1[range.clone()].fill(0);
                        t.tx[range].fill(0);
                        resync.insert(k);
                    }
                    _ => {}
                }
            }
        }
        if !resync.is_empty() {
            self.cov_toggle_resync(&resync);
        }
        match cmd {
            SV_COV_STOP | SV_COV_RESET => SV_COV_OK,
            // §40.3.2.1: START reports availability after enabling all
            // collected sites. It cannot enable a scope omitted at build time.
            SV_COV_START if sites > 0 && sel.limited => SV_COV_PARTIAL,
            SV_COV_START if sites > 0 => SV_COV_OK,
            SV_COV_START | SV_COV_CHECK if active == 0 => SV_COV_NOCOV,
            SV_COV_CHECK if active < sites || sel.limited => SV_COV_PARTIAL,
            SV_COV_CHECK => SV_COV_OK,
            _ => SV_COV_ERROR,
        }
    }
    pub(in crate::compiler::simulator) fn cov_query(
        &mut self,
        args: &[Expression],
        max: bool,
    ) -> Value {
        let [ty, rest @ ..] = args else {
            return Self::cov_status(SV_COV_ERROR);
        };
        let ty = self.eval_expr(ty).to_i64().unwrap_or(-1);
        let Some(sel) = self.cov_selection(ty, rest) else {
            return Self::cov_status(SV_COV_ERROR);
        };
        Self::cov_status(i32::try_from(self.coverage_item_count(sel, max)).unwrap_or(-2) as i64)
    }

    fn coverage_item_count(&self, sel: Selection, max: bool) -> usize {
        let mut count = sel
            .counters
            .iter()
            .filter(|&&id| max || self.code_cov_hits.get(id as usize).is_some_and(|&n| n > 0))
            .count();
        for scope in sel.assertions {
            if let Some(rows) = self.coverage_control.attempts.get(&scope) {
                count += rows.values().filter(|pair| max || pair[0] > 0).count();
            }
        }
        if let Some(t) = self.code_cov.as_ref().and_then(|c| c.toggle.as_ref()) {
            for k in sel.toggles {
                let b = t.bit0[k] as usize;
                for i in b..b + t.width[k] as usize {
                    count += usize::from(max || t.rise[i] > 0) + usize::from(max || t.fall[i] > 0);
                }
            }
        }
        count
    }

    /// VPI scope-level coverage query for a module/instance handle. `None`
    /// targets the whole design. `max` returns the coverable population;
    /// `occurrences` returns execution/attempt counts instead of covered-item
    /// counts. The four SV coverage kinds are aggregated because `vpi_get`
    /// carries only the status property, not a separate coverage-type opcode.
    pub(in crate::compiler::simulator) fn cov_query_scope_raw(
        &mut self,
        target: Option<&str>,
        max: bool,
        occurrences: bool,
        kind: Option<i64>,
    ) -> Option<i64> {
        let mut total: u64 = 0;
        for ty in [
            SV_COV_ASSERTION,
            SV_COV_FSM_STATE,
            SV_COV_STATEMENT,
            SV_COV_TOGGLE,
        ] {
            if kind.is_some_and(|k| k != ty) {
                continue;
            }
            let mode = if target.is_none() { 0 } else { 11 };
            let Some(sel) = self.cov_selection_raw(ty, mode, target, false) else {
                continue;
            };
            if occurrences {
                for &id in &sel.counters {
                    total = total
                        .saturating_add(self.code_cov_hits.get(id as usize).copied().unwrap_or(0));
                }
                for scope in &sel.assertions {
                    if let Some(rows) = self.coverage_control.attempts.get(scope) {
                        for pair in rows.values() {
                            total = total.saturating_add(pair[0]).saturating_add(pair[1]);
                        }
                    }
                }
                if let Some(t) = self.code_cov.as_ref().and_then(|c| c.toggle.as_ref()) {
                    for k in sel.toggles {
                        let b = t.bit0[k] as usize;
                        for i in b..b + t.width[k] as usize {
                            total += t.rise[i] as u64 + t.fall[i] as u64;
                        }
                    }
                }
            } else {
                total = total.saturating_add(self.coverage_item_count(sel, max) as u64);
            }
        }
        Some(total.min(i64::MAX as u64) as i64)
    }
}

impl Simulator {
    /// §40.3.2.2: queries see unexecuted assertions too. Walk the original
    /// statements before compilation consumes them, without materializing
    /// deferred bodies or allocating counters in designs without queries.
    pub(in crate::compiler::simulator) fn register_assertion_coverage(&mut self) {
        if !vpi_libs_configured()
            && !self
                .module
                .source_texts
                .iter()
                .any(|s| s.contains("$coverage_"))
        {
            return;
        }
        fn visit(s: &Statement, f: &mut dyn FnMut(usize)) {
            if let StatementKind::Assertion(a) = &s.kind {
                f(a.span.start as usize);
            }
            crate::compiler::bytecode::stmt_children(s, &mut |child| visit(child, f));
        }
        let mut attempts = BTreeMap::<String, BTreeMap<usize, [u64; 2]>>::new();
        let mut scan = |stmt: &Statement, scope: &str| {
            let mut file = None;
            visit(stmt, &mut |offset| {
                let src = *file
                    .get_or_insert_with(|| self.scope_src_file(Some(self.coverage_owner(scope))));
                attempts
                    .entry(scope.to_owned())
                    .or_default()
                    .entry(Self::assert_stat_key(offset, src))
                    .or_default();
            });
        };
        let m = &self.module;
        for b in m
            .initial_blocks
            .iter()
            .chain(&m.program_initial_blocks)
            .chain(&m.final_blocks)
        {
            scan(&b.stmt, &b.scope);
        }
        for b in &m.pending_initial {
            scan(&b.source, &b.scope());
        }
        for b in &m.always_blocks {
            scan(&b.stmt, &b.scope);
        }
        for b in &self.deferred_always {
            match b {
                DeferredAlways::Eager(a) => scan(&a.stmt, &a.scope),
                DeferredAlways::Lazy { lazy, .. } => scan(&lazy.src.source, &lazy.src.scope()),
            }
        }
        self.coverage_control.attempts = attempts;
    }
}
