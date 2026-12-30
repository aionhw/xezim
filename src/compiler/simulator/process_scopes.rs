//! Simulator process scopes.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

// Synchronous fork sources belong to callable syntax, which is rebuilt
// independently after a checkpoint. Keep their derived frame cache cold.
pub(super) const SYNCHRONOUS_FORK_FRAME_KIND: u8 = 9;

/// The late rounds before the settle limit whose commits the warning names.
const LATE_CHURN_TAIL: u64 = 3;
/// Past this many times the settle limit of late rounds in a time slot,
/// every late update counts against the settle limit, so a loop through a
/// process stops as well.
const LATE_LOOP_ROUNDS: u64 = 100;
/// The rounds a catch-up lets the loops it runs go on past one for each of
/// their bits (`catch_up_stopped_late_nets`).
const LATE_CATCH_UP_MARGIN: u64 = 1;
/// The catch-ups of one loop in a time slot.
const LATE_CATCH_UPS: u64 = 3;
/// How often in a time slot a loop at the settle limit goes on because a
/// net that reaches it has just changed (`give_up_late_updates`).
const LATE_FEEDER_PASSES: u64 = 2;

impl Simulator {
    /// §9.6.2: identity of a statement frame (its address).
    pub(super) fn frame_key(f: &Arc<[Statement]>) -> usize {
        Arc::as_ptr(f) as *const Statement as usize
    }

    /// A `disable` target (possibly hierarchical, `top.blk`) naming block `n`.
    pub(super) fn block_name_matches(target: &str, n: &str) -> bool {
        target == n || target.rsplit('.').next() == Some(n)
    }

    /// §9.6.2: whether continuation `pc` is inside the named block `x`.
    pub(super) fn cont_has_named_block(&self, pc: &ProcCont, x: &str) -> bool {
        if self.named_block_frames.is_empty() {
            return false;
        }
        let mut cur = Some(pc);
        while let Some(f) = cur {
            if let Some(n) = self.named_block_frames.get(&Self::frame_key(&f.stmts)) {
                if Self::block_name_matches(x, n) {
                    return true;
                }
            }
            cur = f.next.as_deref();
        }
        false
    }

    /// §9.6.2: is process `pid` (running continuation `pc`) unwinding a
    /// pending `disable` through its own frames? Resolves a freshly executed
    /// `disable` first: a target that is not this process's own block or
    /// task is handed to `disable_remote_block` and the flags cleared here.
    pub(super) fn disable_unwinding(&mut self, pid: usize, pc: &ProcCont) -> bool {
        let Some(x) = self.disable_target.clone() else {
            return false;
        };
        let own = |slf: &Self| {
            slf.killed_pids.contains(&pid)
                || slf.cont_has_named_block(pc, &x)
                || slf.is_process_top_label(pid, &x)
                || slf
                    .active_task_pids
                    .get(&x)
                    .is_some_and(|s| s.contains(&pid))
        };
        if self.disable_check_pending {
            self.disable_check_pending = false;
            if own(self) {
                // The block's own fork children die with it.
                if !self.killed_pids.contains(&pid) && self.cont_has_named_block(pc, &x) {
                    let kids = self.children_forked_in(pid, &x);
                    for k in kids {
                        self.proc_kill(k);
                    }
                } else if !self.killed_pids.contains(&pid) && self.is_process_top_label(pid, &x) {
                    // The process's top-level block holds everything it forked.
                    let mut kids: Vec<usize> = self
                        .parent_children
                        .get(&pid)
                        .cloned()
                        .unwrap_or_default();
                    kids.sort_unstable();
                    for k in kids {
                        self.proc_kill(k);
                    }
                } else if !self.killed_pids.contains(&pid) {
                    for k in self.task_fork_children(pid, &x) {
                        self.proc_kill(k);
                    }
                }
            } else {
                self.disable_target = None;
                self.break_flag = false;
                self.disable_remote_block(&x);
                return self.break_flag
                    && self.disable_target.is_some()
                    && self.killed_pids.contains(&pid);
            }
        }
        own(self)
    }

    /// Run a task-frame cleanup passed while unwinding a `disable`; the
    /// unwind ends there when the task is the target.
    pub(super) fn disable_pop_task_frame(&mut self) {
        let Some(c) = self.task_cleanup.pop() else {
            return;
        };
        let target = self.disable_target.clone();
        let consumed = target.as_deref().is_some_and(|name| {
            c.matches_disable(name)
                && !self.task_cleanup.iter().any(|frame| frame.matches_disable(name))
        });
        self.unwind_task_frame(c);
        if consumed && !self.killed_pids.contains(&self.current_pid) {
            self.disable_target = None;
            self.break_flag = false;
            self.continue_flag = false;
        } else {
            self.disable_target = target;
            self.break_flag = true;
        }
    }

    /// Record a run-loop fork child's spawn point (§9.6.2), pruning entries
    /// of children that have ended.
    pub(super) fn note_fork_spawn(&mut self, child: usize, pc: &ProcCont) {
        if self.named_block_frames.is_empty() {
            return;
        }
        self.fork_spawn_cont.insert(child, pc.clone());
        if self.fork_spawn_cont.len() > self.fork_spawn_prune_at {
            let parents = &self.process_parents;
            self.fork_spawn_cont.retain(|k, _| parents.contains_key(k));
            self.fork_spawn_prune_at = (self.fork_spawn_cont.len() * 2).max(1024);
        }
    }

    /// Is `anc` a fork ancestor of `pid`?
    pub(super) fn is_fork_ancestor(&self, anc: usize, pid: usize) -> bool {
        let mut c = pid;
        let mut steps = 0;
        while let Some(&p) = self.process_parents.get(&c) {
            if p == anc {
                return true;
            }
            c = p;
            steps += 1;
            if steps > 100_000 {
                break;
            }
        }
        false
    }

    /// Direct fork children of `pid` that were spawned inside named block `x`.
    pub(super) fn children_forked_in(&self, pid: usize, x: &str) -> Vec<usize> {
        let Some(direct) = self.parent_children.get(&pid) else {
            return Vec::new();
        };
        let mut kids: Vec<usize> = direct
            .iter()
            .copied()
            .filter(|c| {
                self.fork_spawn_cont
                    .get(c)
                    .is_some_and(|sp| self.cont_has_named_block(sp, x))
            })
            .collect();
        kids.sort_unstable();
        kids
    }

    /// Direct children and adopted descendants whose original fork happened
    /// after the task was enabled. IDs are handed out in allocation order.
    pub(super) fn fork_children_since(&self, pid: usize, first: usize) -> Vec<usize> {
        let mut kids: Vec<_> = self
            .parent_children
            .get(&pid)
            .into_iter()
            .flatten()
            .copied()
            .filter(|k| self.adopted_fork_origins.get(k).copied().unwrap_or(*k) >= first)
            .collect();
        kids.sort_unstable();
        kids
    }

    fn task_fork_children(&self, pid: usize, name: &str) -> Vec<usize> {
        let frames = if pid == self.current_pid {
            &self.task_cleanup
        } else if let Some(ctx) = self.process_contexts.get(&pid) {
            &ctx.task_cleanup
        } else {
            return Vec::new();
        };
        frames
            .iter()
            .find(|frame| frame.matches_disable(name))
            .map_or_else(Vec::new, |f| self.fork_children_since(pid, f.first_fork_pid))
    }

    /// The continuation process `pid` is parked on, if it is parked.
    pub(super) fn parked_cont_of(&self, pid: usize) -> Option<&ProcCont> {
        if let Some(w) = self
            .join_waiters
            .iter()
            .find(|w| w.parent_pid == pid && !w.wait_fork)
        {
            return Some(&w.continuation);
        }
        if let Some(c) = self.event_queue.pending_stmts_for(pid) {
            return Some(c);
        }
        if let Some(w) = self.event_waiters.first_of_pid(pid) {
            return Some(&w.continuation);
        }
        if let Some((_, c)) = self.condition_waiters.iter().find(|(p, _)| *p == pid) {
            return Some(c);
        }
        if let Some((_, c)) = self.inactive_queue.iter().find(|(p, _)| *p == pid) {
            return Some(c);
        }
        if let Some((_, c)) = self.deferred_clocking_conts.iter().find(|(p, _)| *p == pid) {
            return Some(c);
        }
        if let Some((w, _)) = self
            .deferred_clocking_guarded
            .iter()
            .find(|(w, _)| w.pid == pid)
        {
            return Some(&w.continuation);
        }
        None
    }

    /// Remove process `pid` from wherever it is parked and return its
    /// continuation.
    pub(super) fn take_parked_cont(&mut self, pid: usize) -> Option<ProcCont> {
        if let Some(idx) = self
            .join_waiters
            .iter()
            .position(|w| w.parent_pid == pid && !w.wait_fork)
        {
            return Some(self.join_waiters.remove(idx).continuation);
        }
        // Remote disable abandons the rest of the named block, including
        // its clocking guard/count. This is not a process::suspend extraction:
        // resuming an explicit suspension must retain those wait conditions.
        if let Some(idx) = self
            .deferred_clocking_conts
            .iter()
            .position(|(p, _)| *p == pid)
        {
            return Some(self.deferred_clocking_conts.remove(idx).1);
        }
        if let Some(idx) = self
            .deferred_clocking_guarded
            .iter()
            .position(|(w, _)| w.pid == pid)
        {
            return Some(self.deferred_clocking_guarded.remove(idx).0.continuation);
        }
        self.proc_suspend(pid);
        let info = self.suspended_proc_info.remove(&pid)?;
        self.suspended_pids.remove(&pid);
        Some(info.continuation)
    }

    /// §9.6.2: a named fork belongs to a lexical declaration. Concurrent
    /// activations of that declaration share a target, sibling instances do not.
    pub(super) fn register_named_fork(&mut self, label: &str, children: &HashSet<usize>) {
        let key = format!("{}.{label}", self.m_path());
        let mut all = self.fork_block_children.remove(&key).unwrap_or_default();
        all.retain(|pid| {
            !self.killed_pids.contains(pid) && (!self.finished_pids.contains(pid)
                || self.has_direct_children(*pid))
        });
        all.extend(children.iter().copied());
        self.fork_block_children.insert(key, all);
    }

    pub(super) fn named_fork_target(
        &self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<String> {
        let mut path = String::new();
        for segment in &target.path {
            if !path.is_empty() { path.push('.'); }
            path.push_str(&segment.name.name);
            for index in &segment.selects {
                use std::fmt::Write;
                write!(path, "[{}]", Self::try_const_u64(index)?).ok()?;
            }
        }
        if let Some(path) = path.strip_prefix("$root.") {
            return self.fork_block_children.contains_key(path).then(|| path.to_owned());
        }
        if self.fork_block_children.contains_key(&path) {
            return Some(path);
        }
        let current = self.m_path();
        let mut scope = if target.root.is_some() { self.module.name.as_str() } else { &current };
        loop {
            let key = format!("{scope}.{path}");
            if self.fork_block_children.contains_key(&key) { return Some(key); }
            scope = scope.rsplit_once('.')?.0;
        }
    }

    /// §9.6.2, §23.6: the elaborated task a hierarchical `disable` target
    /// names (`disable u.t`, `disable b.t`, `disable u1.port.t`). Tasks are
    /// keyed by their instance path, so the target's last name alone (`t`)
    /// does not find the running activation. The path is tried under the
    /// disabling process's scope, from the innermost outward, then as given
    /// (without a leading top-module or `$root` name).
    pub(super) fn disable_task_key(
        &self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<String> {
        if target.path.len() < 2 {
            return None;
        }
        let mut path = String::new();
        for (i, seg) in target.path.iter().enumerate() {
            if i > 0 {
                path.push('.');
            }
            path.push_str(&seg.name.name);
            for sel in &seg.selects {
                use std::fmt::Write as _;
                let index = crate::elaborate::const_eval_i64_with_params(
                    sel,
                    Some(&self.module.parameters),
                )?;
                let _ = write!(path, "[{index}]");
            }
        }
        let top = format!("{}.", self.module.name);
        if let Some(path) = path.strip_prefix("$root.").or_else(|| {
            matches!(target.root, Some(crate::ast::expr::HierRoot::Root)).then_some(path.as_str())
        }) {
            let key = path.strip_prefix(&top).unwrap_or(path);
            return self.module.tasks.contains_key(key).then(|| key.to_owned());
        }
        let hint = if target.root.is_some() {
            ""
        } else {
            self.process_scope_hint
                .get(&self.current_pid)
                .map(String::as_str)
                .unwrap_or("")
        };
        let mut scope = if hint == self.module.name {
            ""
        } else {
            hint.strip_prefix(&top).unwrap_or(hint)
        };
        loop {
            let key = if scope.is_empty() {
                path.clone()
            } else {
                format!("{scope}.{path}")
            };
            if self.module.tasks.contains_key(&key) {
                return Some(key);
            }
            if scope.is_empty() {
                let key = path.strip_prefix(&top)?;
                return self.module.tasks.contains_key(key).then(|| key.to_owned());
            }
            scope = scope.rfind('.').map_or("", |i| &scope[..i]);
        }
    }

    /// IEEE 1800-2023 §9.6.2: `disable x` where `x` is a block (or task)
    /// that ANOTHER process is executing — an ancestor the disabling process
    /// was forked inside, or any process parked inside it. That process
    /// resumes at the end of the block, and every process forked inside the
    /// block, the disabling one included, is terminated.
    /// §9.6.2, §23.8: the process whose top-level block a `disable` target
    /// names. The target's path is looked up as `<scope>.<path>` from the
    /// disabling process's scope outward, so `disable g1.blk` and
    /// `disable r[0].w` find that block and not a namesake in another
    /// generate block. A target found no other way falls back to its label.
    pub(super) fn disable_label_pid(
        &self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<usize> {
        let mut path = String::new();
        for (i, seg) in target.path.iter().enumerate() {
            if i > 0 {
                path.push('.');
            }
            path.push_str(&seg.name.name);
            for sel in &seg.selects {
                use std::fmt::Write as _;
                let _ = write!(path, "[{}]", Self::try_const_u64(sel)?);
            }
        }
        if target.root.is_none() {
            let mut scope = self
                .process_scope_hint
                .get(&self.current_pid)
                .map(String::as_str)
                .unwrap_or("");
            loop {
                if !scope.is_empty()
                    && let Some(&pid) = self.disable_labels.get(&format!("{scope}.{path}"))
                {
                    return Some(pid);
                }
                if scope.is_empty() {
                    break;
                }
                scope = scope.rfind('.').map_or("", |i| &scope[..i]);
            }
        }
        if let Some(&pid) = self.disable_labels.get(&path) {
            return Some(pid);
        }
        // `top.blk`: the top module's own block, registered by its label.
        let rest = target.path.split_first().map_or(&target.path[..], |(head, rest)| {
            if head.name.name == self.module.name { rest } else { &target.path[..] }
        });
        match rest {
            [only] => self.disable_labels.get(&only.name.name).copied(),
            _ => None,
        }
    }

    /// §9.6.2: resolve the OWNING process pid of a multi-segment nested-block
    /// disable path like `p2.outer.inner`, `l[1].lab.sub` or `u.g2.deep.nest`
    /// — i.e. the pid whose process contains the nested block. Probes prefixes
    /// of the path (longest-first) against `disable_labels`, which maps each
    /// process's TOP-LEVEL block label (optionally scope-qualified, e.g.
    /// `l[1].lab`, `g1.blk`, `u.g2`) to its pid. The longest registered prefix
    /// is the owner. This is separate from `disable_label_pid`, which must NOT
    /// return an owner pid for a nested path (doing so would make
    /// `disable p2.outer.inner` kill p2's whole process).
    pub(super) fn disable_label_head_pid(
        &self,
        head: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<usize> {
        let mut segs: Vec<String> = Vec::with_capacity(head.path.len());
        for seg in &head.path {
            let mut s = seg.name.name.clone();
            for sel in &seg.selects {
                use std::fmt::Write as _;
                let idx = Self::try_const_u64(sel)?;
                let _ = write!(s, "[{idx}]");
            }
            segs.push(s);
        }

        let mut root_anchored = head.root.is_some();
        let mut slice: &[String] = &segs;
        if slice.first().is_some_and(|s| s == "$root") {
            root_anchored = true;
            slice = &slice[1..];
        }
        if slice.len() > 1 && slice[0] == self.module.name {
            root_anchored = true;
            slice = &slice[1..];
        }
        if slice.is_empty() {
            return None;
        }

        for k in (1..=slice.len()).rev() {
            let prefix = slice[..k].join(".");
            if !root_anchored {
                let mut scope = self
                    .process_scope_hint
                    .get(&self.current_pid)
                    .map(String::as_str)
                    .unwrap_or("");
                while !scope.is_empty() {
                    if let Some(&pid) = self.disable_labels.get(&format!("{scope}.{prefix}")) {
                        return Some(pid);
                    }
                    scope = scope.rfind('.').map_or("", |i| &scope[..i]);
                }
            }
            if let Some(&pid) = self.disable_labels.get(&prefix) {
                return Some(pid);
            }
        }
        None
    }

    /// §9.6.2: register a process's top-level block label for `disable`,
    /// under `<scope>.<label>` when the process belongs to a scope. The bare
    /// label keeps the first top-module block, then the first scoped one.
    pub(super) fn register_disable_label(&mut self, label: &str, pid: usize) {
        match self.process_scope_hint.get(&pid).filter(|s| !s.is_empty()) {
            Some(scope) => {
                let key = format!("{scope}.{label}");
                self.disable_labels.insert(key, pid);
                self.disable_labels.entry(label.to_string()).or_insert(pid);
            }
            None => {
                self.disable_labels.insert(label.to_string(), pid);
            }
        }
    }

    pub(super) fn disable_remote_block(&mut self, x: &str) {
        self.disable_remote_block_of(x, None);
    }

    /// §9.6.2: does `x` name process `pid`'s top-level block
    /// (`initial begin : blk`)? That block is flattened into the process's
    /// own frame, so it has no named frame; its label is kept for `%m`.
    pub(super) fn is_process_top_label(&self, pid: usize, x: &str) -> bool {
        !self.process_m_label.is_empty()
            && self
                .process_m_label
                .get(&pid)
                .is_some_and(|l| Self::block_name_matches(x, l))
    }

    /// §9.6.2: whether a `disable` of `target` may name a block or task this
    /// process is executing: a named block it is inside, its own top-level
    /// label or an active task. Inside a subroutine the caller's blocks are
    /// not on `m_scope_stack`, so any target may be one.
    pub(super) fn disable_may_be_own(
        &self,
        target: &crate::ast::expr::HierarchicalIdentifier,
    ) -> bool {
        let name = crate::ast::stmt::disable_name(target);
        let pid = self.current_pid;
        self.m_scope_stack
            .iter()
            .any(|n| n.starts_with([M_ROOT_MARK, M_SUBR_MARK]) || Self::block_name_matches(name, n))
            || self
                .process_m_label
                .get(&pid)
                .is_some_and(|l| Self::block_name_matches(name, l))
            || self.active_task_pids.values().any(|s| s.contains(&pid))
    }

    /// `disable_remote_block` for a block of process `only`, when the target's
    /// path names its process (`disable lab.sub`).
    pub(super) fn disable_remote_block_of(&mut self, x: &str, only: Option<usize>) {
        let me = self.current_pid;
        // §9.6.2: `disable worker_blk.blk` must terminate the block in EVERY
        // concurrent activation of `worker_blk`, not just the first one found
        // (§#19). Collect all matching owners, teardown each.
        let mut owners: Vec<(usize, bool)> = Vec::new(); // (pid, is_task_owner)
        let mut seen_owner: HashSet<usize> = HashSet::default();
        let mut c = me;
        let mut steps = 0;
        while let Some(&a) = self.process_parents.get(&c) {
            if only.is_some_and(|o| o != a) {
                c = a;
                steps += 1;
                if steps > 100_000 {
                    break;
                }
                continue;
            }
            if self
                .fork_spawn_cont
                .get(&c)
                .is_some_and(|sp| self.cont_has_named_block(sp, x))
            {
                owners.push((a, false));
                seen_owner.insert(a);
                break;
            }
            if self.active_task_pids.get(x).is_some_and(|s| s.contains(&a)) {
                owners.push((a, true));
                seen_owner.insert(a);
                break;
            }
            c = a;
            steps += 1;
            if steps > 100_000 {
                break;
            }
        }
        if owners.is_empty() && !self.named_block_frames.is_empty() {
            let mut cands: Vec<usize> = self.join_waiters.iter().map(|w| w.parent_pid).collect();
            cands.extend(self.event_waiters.iter().map(|w| w.pid));
            cands.extend(self.condition_waiters.iter().map(|(p, _)| *p));
            cands.extend(self.inactive_queue.iter().map(|(p, _)| *p));
            cands.extend(self.deferred_clocking_conts.iter().map(|(p, _)| *p));
            cands.extend(self.deferred_clocking_guarded.iter().map(|(w, _)| w.pid));
            cands.extend(
                self.event_queue
                    .pending_pid_times()
                    .into_iter()
                    .map(|(p, _)| p),
            );
            cands.sort_unstable();
            cands.dedup();
            for p in cands {
                if p != me
                    && only.is_none_or(|o| o == p)
                    && !self.killed_pids.contains(&p)
                    && !seen_owner.contains(&p)
                    && self
                        .parked_cont_of(p)
                        .is_some_and(|pc| self.cont_has_named_block(pc, x))
                {
                    owners.push((p, false));
                    seen_owner.insert(p);
                }
            }
        }
        if owners.is_empty() {
            return;
        }
        let mut doomed: HashSet<usize> = HashSet::default();
        for &(a, task_owner) in &owners {
            let parked_inside = self
                .parked_cont_of(a)
                .is_some_and(|pc| task_owner || self.cont_has_named_block(pc, x));
            if !parked_inside {
                continue;
            }
            let kids: Vec<usize> = if task_owner {
                self.task_fork_children(a, x)
            } else {
                self.children_forked_in(a, x)
            };
            for &k in &kids {
                doomed.insert(k);
                doomed.extend(self.collect_fork_descendants(k));
            }
            let Some(cont) = self.take_parked_cont(a) else {
                continue;
            };
            for k in kids {
                self.proc_kill(k);
            }
            self.pending_block_disable.insert(a, x.to_string());
            self.wake_now(a, cont);
        }
        if doomed.contains(&me) {
            self.disable_target = Some(x.to_string());
            self.break_flag = true;
        }
    }

    /// §9.6.2: `disable <task>` on an independent CALLER currently executing
    /// the task must unwind the task invocation and resume the caller after
    /// the task-enabling statement, and terminate the fork children the task
    /// spawned. Unpark `pid`, kill the descendants forked within this task
    /// and post a block-disable (`name`) so its
    /// task frame unwinds when it next runs and control resumes after the
    /// call.
    pub(super) fn disable_remote_unpark(&mut self, pid: usize, name: &str) {
        let Some(cont) = self.take_parked_cont(pid) else {
            // Not parkable (already scheduled as the curent runner): fall back
            // to killing it so the disable still takes effect.
            self.proc_kill(pid);
            return;
        };
        for k in self.task_fork_children(pid, name) {
            self.proc_kill(k);
        }
        self.pending_block_disable.insert(pid, name.to_string());
        self.wake_now(pid, cont);
    }

    /// Check if a statement contains @(event) waits.
    pub(super) fn stmt_has_event_wait(&self, stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::TimingControl {
                control: TimingControl::Event(_),
                ..
            } => true,
            StatementKind::TimingControl {
                control: TimingControl::Delay(_),
                ..
            } => true,
            // §9.4.5 intra-assignment delay / event control suspends like a
            // `#d` / `@(e)` statement.
            StatementKind::BlockingAssign { rvalue, .. } => Self::intra_timing_suspends(rvalue),
            StatementKind::SeqBlock { stmts, .. } => {
                stmts.iter().any(|s| self.stmt_has_event_wait(s))
            }
            _ => false,
        }
    }

    /// §9.7: structurally check if `expr` is a zero-arg `<recv>.<method>()`
    /// (or parenless `<recv>.<method>`) call on a handle.
    fn expr_is_proc_method_call(expr: &Expression, method: &str) -> bool {
        let mut cur = expr;
        while let ExprKind::Paren(inner) = &cur.kind {
            cur = inner;
        }
        let callee = match &cur.kind {
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                if !args.is_empty() {
                    return false;
                }
                func.as_ref()
            }
            ExprKind::MemberAccess(_bx_member_access) => cur,
            ExprKind::Ident(_) => cur,
            _ => return false,
        };
        // MemberAccess form: `<recv>.<method>()`
        if let ExprKind::MemberAccess(bx_member_access1) = &callee.kind {let member = &bx_member_access1.member;
            return member.name.as_str() == method;
        }
        // Flattened Ident form: `<a.b...>.<method>()` parses as Ident([..., method])
        if let ExprKind::Ident(hier) = &callee.kind {
            return hier.path.len() >= 2
                && hier
                    .path
                    .last()
                    .is_some_and(|seg| seg.name.name == method && seg.selects.is_empty());
        }
        false
    }

    /// §9.7: structurally check if `expr` is a `handle.await()` call on a
    /// process handle (no `&mut self` needed — a static shape check). Used by
    /// `stmt_is_blocking` so that a `forever { h.await(); ... }` body is
    /// detected as blocking and routed through `run_process_stmts`, where the
    /// await is intercepted and the process parks in `await_waiters`.
    pub(super) fn expr_is_proc_await(expr: &Expression) -> bool {
        Self::expr_is_proc_method_call(expr, "await")
    }

    /// §9.7: structurally check if `expr` is a `.suspend()` call, so blocks/tasks
    /// containing self-suspend decompose through `run_process_stmts`.
    pub(super) fn expr_is_proc_suspend(expr: &Expression) -> bool {
        Self::expr_is_proc_method_call(expr, "suspend")
    }

    /// Every name a block of `stmt` declares (any depth), once per
    /// declarator, and whether it has unpacked dimensions.
    pub(super) fn for_each_decl_name<'a>(stmt: &'a Statement, f: &mut dyn FnMut(&'a str, bool)) {
        let mut walk = |s: &'a Statement| Self::for_each_decl_name(s, f);
        match &stmt.kind {
            StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } => {
                for d in declarators {
                    f(&d.name.name, !d.dimensions.is_empty());
                }
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().for_each(walk)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                walk(then_stmt);
                if let Some(e) = else_stmt {
                    walk(e);
                }
            }
            StatementKind::Case { items, .. } => items.iter().for_each(|it| walk(&it.stmt)),
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => walk(body),
            _ => {}
        }
    }

    /// §6.21, §13.3: the names `wanted` accepts that a task (of the module,
    /// a package, an interface or a class) declares as a local or a formal.
    /// A suspended task keeps its frame, and its declarations keep their
    /// width, signedness and declared type in the tables keyed by the bare
    /// name, which a frameless process local of the same name is typed by
    /// too (#1727).
    pub(super) fn task_frame_names(
        module: &ElaboratedModule,
        wanted: &dyn Fn(&str) -> bool,
    ) -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        let mut visit = |td: &crate::ast::decl::TaskDeclaration| {
            for p in &td.ports {
                if wanted(&p.name.name) {
                    out.insert(p.name.name.clone());
                }
            }
            for s in td.items.iter() {
                Self::for_each_decl_name(s, &mut |n, _| {
                    if wanted(n) {
                        out.insert(n.to_string());
                    }
                });
            }
        };
        for td in module.tasks.values() {
            visit(td);
        }
        let mut seen: HashSet<usize> = HashSet::default();
        for cd in module.classes.values() {
            if !seen.insert(std::sync::Arc::as_ptr(&cd.methods) as usize) {
                continue;
            }
            for m in cd.methods.values() {
                if let crate::ast::decl::ClassMethodKind::Task(td) = &m.kind {
                    visit(td);
                }
            }
        }
        out
    }

    /// Whether `rename_nested_shadowed` may rename anything in `stmt`: some
    /// collection local named like a claimed name or like an earlier local
    /// of the body (a read-only scan, so a body without one is not cloned).
    pub(super) fn shadow_rename_possible(stmts: &[Statement], claims: &dyn Fn(&str) -> bool) -> bool {
        let mut seen: Vec<&str> = Vec::new();
        let mut hit = false;
        // The subroutine's outer declarations and inner blocks are
        // siblings in its item list. Keep their names across statements.
        for stmt in stmts {
            Self::for_each_decl_name(stmt, &mut |n, dims| {
                if dims && !hit && (seen.contains(&n) || claims(n)) {
                    hit = true;
                }
                seen.push(n);
            });
        }
        hit
    }

    /// §6.21/§13.3/§13.4: a variable declared in a STATIC task or function
    /// (one neither declared nor defaulted `automatic`) is allocated once and
    /// keeps its value from one call to the next. Mark each such declaration
    /// whose value can carry over (`static_local_carries`), or that another
    /// activation can reach while this one waits (`stmt_suspends`),
    /// explicitly `static`, which gives it the subroutine's persistent store;
    /// the others behave the same either way and stay as they are, so their
    /// subroutine still compiles and inlines.
    pub(super) fn collect_nba_roots(stmt: &Statement, names: &mut HashSet<String>) {
        fn root(e: &Expression, names: &mut HashSet<String>) {
            match &e.kind {
                ExprKind::Index { expr, .. } => { root(expr, names) },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; root(expr, names) },
            ExprKind::MemberAccess(bx_member_access2) => { let expr = &bx_member_access2.expr; root(expr, names) },
            ExprKind::Paren(expr) => { root(expr, names) },
                ExprKind::Ident(h) if h.root.is_none() && !h.path.is_empty() => {
                    names.insert(h.path[0].name.name.clone());
                }
                ExprKind::Concatenation(parts) => {
                    for e in parts {
                        root(e, names);
                    }
                }
                _ => {}
            }
        }
        match &stmt.kind {
            StatementKind::NonblockingAssign { lvalue, .. } => root(lvalue, names),
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                for s in stmts {
                    Self::collect_nba_roots(s, names);
                }
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::collect_nba_roots(then_stmt, names);
                if let Some(s) = else_stmt {
                    Self::collect_nba_roots(s, names);
                }
            }
            StatementKind::Case { items, .. } => {
                for i in items {
                    Self::collect_nba_roots(&i.stmt, names);
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => {
                Self::collect_nba_roots(body, names);
            }
            _ => {}
        }
    }

    /// The leaf names of the tasks whose bodies can wait, directly or through
    /// another task (§13.3).
    pub(super) fn suspending_task_names(module: &ElaboratedModule) -> HashSet<String> {
        let mut seen: HashSet<usize> = HashSet::default();
        let mut bodies: Vec<(&str, &[Statement])> = Vec::new();
        for (key, td) in &module.tasks {
            if seen.insert(std::sync::Arc::as_ptr(td.items.as_arc()) as usize) {
                bodies.push((key.rsplit(['.', ':']).next().unwrap_or(key), &td.items));
            }
        }
        for cd in module.classes.values() {
            if !seen.insert(std::sync::Arc::as_ptr(&cd.methods) as usize) {
                continue;
            }
            for (name, m) in cd.methods.iter() {
                if let crate::ast::decl::ClassMethodKind::Task(td) = &m.kind {
                    bodies.push((name, &td.items));
                }
            }
        }
        let mut out = HashSet::default();
        loop {
            let before = bodies.len();
            bodies.retain(|(name, items)| {
                let waits = items.iter().any(|s| Self::stmt_suspends(s, &out));
                if waits {
                    out.insert(name.to_string());
                }
                !waits
            });
            if bodies.len() == before {
                return out;
            }
        }
    }

    /// Can other code run before `s` ends, or a thread it forks still run
    /// after it (§9.3.2, §9.4)? `tasks` names the tasks that wait.
    fn stmt_suspends(s: &Statement, tasks: &HashSet<String>) -> bool {
        match &s.kind {
            StatementKind::TimingControl { .. }
            | StatementKind::Wait { .. }
            | StatementKind::WaitFork
            | StatementKind::WaitOrder { .. }
            | StatementKind::ParBlock { .. } => true,
            StatementKind::BlockingAssign { rvalue, .. } => Self::intra_timing_suspends(rvalue),
            StatementKind::Expr(e) => {
                let callee = match &e.kind {
                    ExprKind::Call(call) => &*call.func,
                    _ => e,
                };
                let name = match &callee.kind {
                    ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                    ExprKind::MemberAccess(access) => Some(access.member.name.as_str()),
                    _ => None,
                };
                name.is_some_and(|n| tasks.contains(n))
                    || Self::call_is_blocking_mailbox_task(e)
                    || Self::expr_is_proc_await(e)
            }
            StatementKind::SeqBlock { stmts, .. } => {
                stmts.iter().any(|s| Self::stmt_suspends(s, tasks))
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_suspends(then_stmt, tasks)
                    || else_stmt
                        .as_ref()
                        .is_some_and(|e| Self::stmt_suspends(e, tasks))
            }
            StatementKind::Case { items, .. } => {
                items.iter().any(|it| Self::stmt_suspends(&it.stmt, tasks))
            }
            StatementKind::RandCase { items } => {
                items.iter().any(|(_, s)| Self::stmt_suspends(s, tasks))
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. } => Self::stmt_suspends(body, tasks),
            _ => false,
        }
    }

    /// The names `items` declare more than once, or that a formal has too.
    fn names_declared_again(
        items: &[Statement],
        ports: &[crate::ast::decl::FunctionPort],
    ) -> HashSet<String> {
        let mut seen: HashSet<&str> = ports.iter().map(|p| p.name.name.as_str()).collect();
        let mut again = HashSet::default();
        for s in items {
            Self::for_each_decl_name(s, &mut |nm, _| {
                if !seen.insert(nm) {
                    again.insert(nm.to_string());
                }
            });
        }
        again
    }

    /// §6.21: the persistent store is keyed by subroutine and variable name,
    /// so rename the nested locals of a body that declares a static's name
    /// twice, or a formal's. A body `hoist_subroutine_statics` took has
    /// unique names already.
    pub(super) fn split_same_named_statics(module: &mut ElaboratedModule) {
        let mut memo: HashMap<usize, bool> = HashMap::default();
        let mut clashes = |items: &crate::ast::shared_vec::SharedVec<Statement>,
                           ports: &[crate::ast::decl::FunctionPort]| {
            let ptr = std::sync::Arc::as_ptr(items.as_arc()) as usize;
            *memo.entry(ptr).or_insert_with(|| {
                let mut statics = 0usize;
                for s in items.iter() {
                    Self::count_static_decls(s, &mut statics);
                }
                statics > 0 && !Self::names_declared_again(items, ports).is_empty()
            })
        };
        let tasks: Vec<String> = module
            .tasks
            .iter()
            .filter(|(_, td)| clashes(&td.items, &td.ports))
            .map(|(k, _)| k.clone())
            .collect();
        let functions: Vec<String> = module
            .functions
            .iter()
            .filter(|(_, fd)| clashes(&fd.items, &fd.ports))
            .map(|(k, _)| k.clone())
            .collect();
        let mut n = 0usize;
        let mut split = |items: &mut crate::ast::shared_vec::SharedVec<Statement>,
                         ports: &[crate::ast::decl::FunctionPort],
                         routine: &str,
                         span: crate::ast::Span| {
            let again = Self::names_declared_again(items, ports);
            let stmts = std::mem::take(items);
            let mut body = Statement::new(StatementKind::SeqBlock { name: None, stmts }, span);
            Self::rename_nested_shadowed(
                &mut body,
                &|nm| again.contains(nm),
                &mut Vec::new(),
                &mut n,
                "psd",
                0,
                routine,
                &mut Vec::new(),
            );
            if let StatementKind::SeqBlock { stmts, .. } = body.kind {
                *items = stmts;
            }
        };
        for key in tasks {
            Self::materialize_deferred_task_in_place(module, &key);
            if let Some(td) = module.tasks.get_mut(&key) {
                crate::ast::cache::without_scope_caches(|| {
                    split(&mut td.items, &td.ports, &key, td.span)
                });
            }
        }
        for key in functions {
            Self::materialize_deferred_fn_in_place(module, &key);
            if let Some(mut fd) = module.functions.get(&key).cloned() {
                crate::ast::cache::without_scope_caches(|| {
                    split(&mut fd.items, &fd.ports, &key, fd.span)
                });
                module.functions.insert(key, fd);
            }
        }
    }

    /// Can one cell hold a variable of type `dt`? Not an unpacked struct, which
    /// is stored by member, nor a virtual interface, which is an alias.
    fn static_cell_holds(dt: &DataType) -> bool {
        match dt {
            DataType::Struct(su) => su.packed,
            DataType::Interface { .. } => false,
            _ => true,
        }
    }

    pub(super) fn mark_static_locals(items: &mut [Statement], tasks: &HashSet<String>) {
        let mut nba_names = HashSet::default();
        for stmt in items.iter() {
            Self::collect_nba_roots(stmt, &mut nba_names);
        }
        for i in 0..items.len() {
            let (head, rest) = items.split_at_mut(i + 1);
            let s = &mut head[i];
            match &mut s.kind {
                StatementKind::VarDecl {
                    lifetime,
                    declarators,
                    data_type,
                } => {
                    if lifetime.is_none()
                        // Keep the chosen policy for initialized declarations
                        // without an explicit lifetime, including mixed lists.
                        && declarators.iter().all(|d| d.init.is_none())
                        && declarators.iter().any(|d| {
                            d.init.is_none()
                                && (!d.dimensions.is_empty()
                                    || nba_names.contains(&d.name.name)
                                    || (Self::static_cell_holds(data_type)
                                        && rest.iter().any(|s| Self::stmt_suspends(s, tasks)))
                                    || (matches!(
                                        data_type,
                                        DataType::IntegerAtom { .. }
                                            | DataType::IntegerVector { .. }
                                            | DataType::Real { .. }
                                    )
                                        && super::bytecode::BytecodeCompiler::static_local_carries(
                                            &d.name.name,
                                            Some(&*data_type),
                                            rest,
                                        )))
                        })
                    {
                        *lifetime = Some(crate::ast::types::Lifetime::Static);
                    }
                }
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    Self::mark_static_locals(stmts, tasks)
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    Self::mark_static_locals(std::slice::from_mut(&mut **then_stmt), tasks);
                    if let Some(e) = else_stmt {
                        Self::mark_static_locals(std::slice::from_mut(&mut **e), tasks);
                    }
                }
                StatementKind::Case { items, .. } => {
                    for it in items.iter_mut() {
                        Self::mark_static_locals(std::slice::from_mut(&mut it.stmt), tasks);
                    }
                }
                StatementKind::For { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body }
                | StatementKind::Foreach { body, .. }
                | StatementKind::TimingControl { stmt: body, .. }
                | StatementKind::Wait { stmt: body, .. } => {
                    Self::mark_static_locals(std::slice::from_mut(&mut **body), tasks)
                }
                _ => {}
            }
        }
    }

    /// §23.6: find addressed subroutine storage without expanding lazy bodies
    /// or enumerating array elements. Qualify paths against their source scope.
    pub(super) fn addressed_subroutine_statics(
        module: &ElaboratedModule,
        deferred: &[DeferredAlways],
    ) -> HashSet<String> {
        let routines: HashSet<&str> = module
            .tasks
            .values()
            .filter(|t| t.name.scopes.is_empty())
            .map(|t| t.name.name.name.as_str())
            .chain(
                module
                    .functions
                    .values()
                    .filter(|f| f.name.scopes.is_empty())
                    .map(|f| f.name.name.name.as_str()),
            )
            .collect();
        let routine_leaves: HashSet<&str> = routines
            .iter()
            .map(|name| name.rsplit('.').next().unwrap_or(name))
            .collect();
        let mut addressed = HashSet::default();
        if routines.is_empty() {
            return addressed;
        }
        fn constraint_exprs(item: &ConstraintItem, f: &mut dyn FnMut(&Expression)) {
            use crate::ast::decl::{ConstraintRange, DistWeight};
            match item {
                ConstraintItem::Expr(e) | ConstraintItem::DisableSoft { expr: e, .. } => f(e),
                ConstraintItem::Inside {
                    expr,
                    range,
                    dist_weights,
                    ..
                } => {
                    f(expr);
                    for range in range {
                        match range {
                            ConstraintRange::Value(e) => f(e),
                            ConstraintRange::Range { lo, hi } => {
                                f(lo);
                                f(hi);
                            }
                        }
                    }
                    for weight in dist_weights.iter().flatten() {
                        match weight {
                            DistWeight::Each(e) | DistWeight::Total(e) | DistWeight::Default(e) => f(e),
                        }
                    }
                }
                ConstraintItem::Implication {
                    condition,
                    constraint,
                    ..
                } => {
                    f(condition);
                    constraint_exprs(constraint, f);
                }
                ConstraintItem::IfElse {
                    condition,
                    then_item,
                    else_item,
                    ..
                } => {
                    f(condition);
                    constraint_exprs(then_item, f);
                    if let Some(item) = else_item {
                        constraint_exprs(item, f);
                    }
                }
                ConstraintItem::Foreach { array, item, .. } => {
                    f(array);
                    constraint_exprs(item, f);
                }
                ConstraintItem::Soft(item) => constraint_exprs(item, f),
                ConstraintItem::Block(items) => {
                    for item in items {
                        constraint_exprs(item, f);
                    }
                }
                ConstraintItem::Unique { exprs, .. } => {
                    for expr in exprs {
                        f(expr);
                    }
                }
                ConstraintItem::Solve {
                    before_paths,
                    after_paths,
                    ..
                } => {
                    for expr in before_paths.iter().chain(after_paths) {
                        f(expr);
                    }
                }
            }
        }
        fn pattern_exprs(pattern: &crate::ast::stmt::Pattern, f: &mut dyn FnMut(&Expression)) {
            use crate::ast::stmt::Pattern;
            match pattern {
                Pattern::Expr(e) => f(e),
                Pattern::Tagged { inner: Some(p), .. } => pattern_exprs(p, f),
                Pattern::Struct(items) => {
                    for (_, p) in items {
                        pattern_exprs(p, f);
                    }
                }
                _ => {}
            }
        }
        let top = format!("{}.", module.name);
        fn collect_expr_names(
            expr: &Expression,
            module: &ElaboratedModule,
            routine_leaves: &HashSet<&str>,
            names: &mut HashSet<String>,
        ) {
            super::elaborate::for_each_sub_expr(expr, &mut |e| {
                // Constraint/pattern binders stay out of the shared validator
                // visitor; only their expression payloads enter this census.
                match &e.kind {
                    ExprKind::RandomizeWith(bx_randomize_with) => {let constraints = &bx_randomize_with.constraints;
                        for item in constraints {
                            constraint_exprs(item, &mut |e| {
                                collect_expr_names(e, module, routine_leaves, names)
                            });
                        }
                    }
                    ExprKind::Matches { pattern, .. } => {
                        pattern_exprs(pattern, &mut |e| {
                            collect_expr_names(e, module, routine_leaves, names)
                        });
                    }
                    _ => {}
                }
                let name = match &e.kind {
                    ExprKind::Ident(h) => Simulator::resolve_hier_name_static(h, module),
                    ExprKind::MemberAccess(_bx_member_access3) => {
                        let Some(parts) = Simulator::flatten_member_path(e) else {
                            return;
                        };
                        parts.join(".")
                    }
                    _ => return,
                };
                if let Some((prefix, leaf)) = name.rsplit_once('.') {
                    if !prefix.split('.').any(|part| routine_leaves.contains(part)) {
                        return;
                    }
                    let leaf = leaf.split('[').next().unwrap_or(leaf);
                    names.insert(format!("{prefix}.{leaf}"));
                }
            });
        }
        let expr_names = |e: &Expression, names: &mut HashSet<String>| {
            collect_expr_names(e, module, &routine_leaves, names);
        };
        let mut insert = |names: &[String], scope: &str| {
            for name in names {
                let mut scope = if name.starts_with(top.as_str()) {
                    ""
                } else {
                    scope.trim_end_matches('.')
                };
                'scopes: loop {
                    let candidate = if scope.is_empty() {
                        name.clone()
                    } else {
                        format!("{scope}.{name}")
                    };
                    let candidate = candidate.strip_prefix(top.as_str()).unwrap_or(&candidate);
                    let mut prefix = candidate;
                    while let Some((parent, _)) = prefix.rsplit_once('.') {
                        if routines.contains(parent) {
                            addressed.insert(candidate.to_string());
                            break 'scopes;
                        }
                        prefix = parent;
                    }
                    if scope.is_empty() {
                        break;
                    }
                    scope = scope.rsplit_once('.').map_or("", |(p, _)| p);
                }
            }
        };
        let mut raw_cache: HashMap<usize, Vec<String>> = HashMap::default();
        let mut scan = |stmt: &Statement, scope: &str| {
            let raw = raw_cache
                .entry(stmt as *const Statement as usize)
                .or_insert_with(|| {
                    let mut names = HashSet::default();
                    super::elaborate::for_each_stmt_expr(stmt, &mut |e| expr_names(e, &mut names));
                    names.into_iter().collect()
                });
            insert(raw, scope);
        };
        for block in module
            .initial_blocks
            .iter()
            .chain(&module.final_blocks)
            .chain(&module.static_init_blocks)
            .chain(&module.program_initial_blocks)
        {
            scan(&block.stmt, &block.scope);
        }
        for block in &module.always_blocks {
            scan(&block.stmt, &block.scope);
        }
        for block in &module.pending_initial {
            let scope = format!("{}{}", block.ctx.prefix, block.gen_scope);
            scan(&block.source, &scope);
        }
        for block in deferred {
            match block {
                DeferredAlways::Eager(block) => scan(&block.stmt, &block.scope),
                DeferredAlways::Lazy { lazy, .. } => scan(&lazy.src.source, &lazy.src.scope()),
            }
        }
        for routine in module.tasks.values() {
            for stmt in &routine.items {
                scan(stmt, &routine.name.name.name);
            }
        }
        for routine in module.functions.values() {
            for stmt in &routine.items {
                scan(stmt, &routine.name.name.name);
            }
        }
        for class in module.classes.values() {
            for method in class.methods.values() {
                use crate::ast::decl::ClassMethodKind as M;
                let items = match &method.kind {
                    M::Function(f) | M::Extern(f) | M::PureVirtual(f) => &f.items,
                    M::Task(t) => &t.items,
                };
                for stmt in items {
                    scan(stmt, "");
                }
            }
        }
        drop(scan);
        for class in module.classes.values() {
            for constraint in class.constraints.values() {
                let mut names = HashSet::default();
                for item in &constraint.items {
                    constraint_exprs(item, &mut |e| expr_names(e, &mut names));
                }
                insert(&names.into_iter().collect::<Vec<_>>(), "");
            }
        }
        for assign in &module.continuous_assigns {
            match assign {
                crate::compiler::elaborate::ContinuousAssignment::PlainLink {
                    lhs, rhs, ..
                } => {
                    insert(&[lhs.to_string(), rhs.to_string()], "");
                }
                crate::compiler::elaborate::ContinuousAssignment::Full(f) => {
                    let mut names = HashSet::default();
                    expr_names(&f.lhs, &mut names);
                    expr_names(&f.rhs, &mut names);
                    insert(&names.into_iter().collect::<Vec<_>>(), "");
                }
            }
        }
        for assign in &module.pending_cont_assign {
            let mut names = HashSet::default();
            expr_names(&assign.source_lhs(), &mut names);
            expr_names(&assign.rhs_source, &mut names);
            insert(&names.into_iter().collect::<Vec<_>>(), &assign.ctx.prefix);
        }
        addressed
    }

    /// Mark only declaration-owned static locals; automatic frames must
    /// never become addressable because another routine reuses a name.
    fn has_addressed_statics(
        stmt: &Statement,
        scope: &str,
        automatic: bool,
        addressed: &HashSet<String>,
    ) -> bool {
        use crate::ast::types::Lifetime;
        match &stmt.kind {
            StatementKind::VarDecl {
                lifetime,
                declarators,
                ..
            } => {
                if *lifetime == Some(Lifetime::Automatic) || (lifetime.is_none() && automatic) {
                    return false;
                }
                let found = declarators.iter().any(|d| {
                    let path = if d.name.name.contains('.') {
                        d.name.name.clone()
                    } else {
                        format!("{scope}.{}", d.name.name)
                    };
                    addressed.contains(&path)
                });
                found
            }
            StatementKind::SeqBlock { name, stmts }
            | StatementKind::ParBlock { name, stmts, .. } => {
                let nested = name.as_ref().map(|n| format!("{scope}.{}", n.name));
                let scope = nested.as_deref().unwrap_or(scope);
                let mut found = false;
                for stmt in stmts {
                    found |= Self::has_addressed_statics(stmt, scope, automatic, addressed);
                }
                found
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                let mut found = Self::has_addressed_statics(then_stmt, scope, automatic, addressed);
                if let Some(stmt) = else_stmt {
                    found |= Self::has_addressed_statics(stmt, scope, automatic, addressed);
                }
                found
            }
            StatementKind::Case { items, .. } => {
                let mut found = false;
                for item in items {
                    found |= Self::has_addressed_statics(&item.stmt, scope, automatic, addressed);
                }
                found
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => {
                Self::has_addressed_statics(body, scope, automatic, addressed)
            }
            _ => false,
        }
    }

    fn mark_addressed_statics(
        stmt: &mut Statement,
        scope: &str,
        automatic: bool,
        addressed: &HashSet<String>,
    ) -> bool {
        use crate::ast::types::Lifetime;
        match &mut stmt.kind {
            StatementKind::VarDecl {
                lifetime,
                declarators,
                ..
            } => {
                if *lifetime == Some(Lifetime::Automatic) || (lifetime.is_none() && automatic) {
                    return false;
                }
                let found = declarators.iter().any(|d| {
                    let path = if d.name.name.contains('.') {
                        d.name.name.clone()
                    } else {
                        format!("{scope}.{}", d.name.name)
                    };
                    addressed.contains(&path)
                });
                if found {
                    *lifetime = Some(Lifetime::Static);
                }
                found
            }
            StatementKind::SeqBlock { name, stmts }
            | StatementKind::ParBlock { name, stmts, .. } => {
                let nested = name.as_ref().map(|n| format!("{scope}.{}", n.name));
                let scope = nested.as_deref().unwrap_or(scope);
                let mut found = false;
                for stmt in stmts {
                    found |= Self::mark_addressed_statics(stmt, scope, automatic, addressed);
                }
                found
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                let mut found =
                    Self::mark_addressed_statics(then_stmt, scope, automatic, addressed);
                if let Some(stmt) = else_stmt {
                    found |= Self::mark_addressed_statics(stmt, scope, automatic, addressed);
                }
                found
            }
            StatementKind::Case { items, .. } => {
                let mut found = false;
                for item in items {
                    found |=
                        Self::mark_addressed_statics(&mut item.stmt, scope, automatic, addressed);
                }
                found
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => {
                Self::mark_addressed_statics(body, scope, automatic, addressed)
            }
            _ => false,
        }
    }

    pub(super) fn materialize_fn_fields(
        functions: &mut super::elaborate::FuncTable,
        deferred: &mut HashMap<String, std::rc::Rc<super::elaborate::CallableRewriteCtx>>,
        packages: &HashSet<String>,
        key: &str,
    ) -> bool {
        let Some(ctx) = deferred.remove(key) else {
            return false;
        };
        let Some(mut fd) = functions.get(key).cloned() else {
            return false;
        };
        fd.items = crate::ast::cache::without_scope_caches(|| {
            let mut items = ctx.materialize_body(&fd.ports, &fd.items);
            if !packages.is_empty() {
                let pkgs: std::collections::HashSet<String> = packages.iter().cloned().collect();
                items = items
                    .iter()
                    .map(|s| super::elaborate::flatten_pkg_member_refs(s, &pkgs))
                    .collect();
            }
            items.into()
        });
        functions.insert(key.to_string(), fd);
        true
    }

    pub(super) fn materialize_task_fields(
        tasks: &mut HashMap<String, TaskDeclaration>,
        deferred: &mut HashMap<String, std::rc::Rc<super::elaborate::CallableRewriteCtx>>,
        packages: &HashSet<String>,
        key: &str,
    ) -> bool {
        let Some(ctx) = deferred.remove(key) else {
            return false;
        };
        let Some(td) = tasks.get_mut(key) else {
            return false;
        };
        td.items = crate::ast::cache::without_scope_caches(|| {
            let mut items = ctx.materialize_body(&td.ports, &td.items);
            if !packages.is_empty() {
                let pkgs: std::collections::HashSet<String> = packages.iter().cloned().collect();
                items = items
                    .iter()
                    .map(|s| super::elaborate::flatten_pkg_member_refs(s, &pkgs))
                    .collect();
            }
            items.into()
        });
        true
    }

    pub(super) fn materialize_deferred_fn_in_place(module: &mut ElaboratedModule, key: &str) {
        Self::materialize_fn_fields(
            &mut module.functions,
            &mut module.deferred_function_bodies,
            &module.packages,
            key,
        );
    }

    pub(super) fn materialize_deferred_task_in_place(module: &mut ElaboratedModule, key: &str) {
        Self::materialize_task_fields(
            &mut module.tasks,
            &mut module.deferred_task_bodies,
            &module.packages,
            key,
        );
    }

    /// §6.21 / §13.3 / §13.4: module subroutine statics have one
    /// declaration-owned store, shared by recursion and allocated before
    /// time zero. Allocate all cells first, then evaluate their initializers.
    pub(super) fn hoist_subroutine_statics(
        module: &mut ElaboratedModule,
        addressed: &HashSet<String>,
    ) -> (HashSet<String>, HashSet<String>) {
        fn uses_local_typedef(
            data_type: &DataType,
            local_typedefs: &std::collections::HashSet<String>,
        ) -> bool {
            !local_typedefs.is_empty()
                && matches!(
                    data_type,
                    DataType::TypeReference { name: tn, .. }
                        if tn.scopes.is_empty() && local_typedefs.contains(&tn.name.name)
                )
        }
        fn selected(
            s: &Statement,
            nba_names: &HashSet<String>,
            local_typedefs: &std::collections::HashSet<String>,
        ) -> bool {
            match &s.kind {
                StatementKind::VarDecl {
                    data_type,
                    lifetime: Some(crate::ast::types::Lifetime::Static),
                    declarators,
                    ..
                } => {
                    !uses_local_typedef(data_type, local_typedefs)
                        && declarators.iter().any(|d| {
                            d.init.is_some()
                                || !d.dimensions.is_empty()
                                || nba_names.contains(&d.name.name)
                        })
                }
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    stmts.iter().any(|s| selected(s, nba_names, local_typedefs))
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    selected(then_stmt, nba_names, local_typedefs)
                        || else_stmt
                            .as_deref()
                            .is_some_and(|s| selected(s, nba_names, local_typedefs))
                }
                StatementKind::Case { items, .. } => items
                    .iter()
                    .any(|i| selected(&i.stmt, nba_names, local_typedefs)),
                StatementKind::For { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body }
                | StatementKind::Foreach { body, .. }
                | StatementKind::TimingControl { stmt: body, .. }
                | StatementKind::Wait { stmt: body, .. } => {
                    selected(body, nba_names, local_typedefs)
                }
                _ => false,
            }
        }
        fn needs_prepare(
            items: &[Statement],
            routine: &str,
            automatic: bool,
            addressed: &HashSet<String>,
            selected_memo: &mut HashMap<usize, bool>,
            ptr: usize,
        ) -> bool {
            if !addressed.is_empty()
                && items.iter().any(|stmt| {
                    Simulator::has_addressed_statics(stmt, routine, automatic, addressed)
                })
            {
                return true;
            }
            *selected_memo.entry(ptr).or_insert_with(|| {
                let mut nba_names = HashSet::default();
                let mut local_typedefs = std::collections::HashSet::default();
                for stmt in items.iter() {
                    Simulator::collect_nba_roots(stmt, &mut nba_names);
                    Simulator::collect_local_typedef_names(stmt, &mut local_typedefs);
                }
                items
                    .iter()
                    .any(|s| selected(s, &nba_names, &local_typedefs))
            })
        }
        fn collect(
            s: &Statement,
            module: &ElaboratedModule,
            formals: &HashMap<String, Expression>,
            allocate: &mut Vec<Statement>,
            initialize: &mut Vec<Statement>,
            names: &mut HashSet<String>,
            nba_names: &HashSet<String>,
            addressed: &HashSet<String>,
            local_typedefs: &std::collections::HashSet<String>,
        ) {
            match &s.kind {
                StatementKind::VarDecl {
                    data_type,
                    lifetime: Some(crate::ast::types::Lifetime::Static),
                    declarators,
                } if !uses_local_typedef(data_type, local_typedefs) => {
                    for d in declarators {
                        if d.init.is_none()
                            && d.dimensions.is_empty()
                            && !nba_names.contains(&d.name.name)
                            && !addressed.contains(&d.name.name)
                        {
                            continue;
                        }
                        names.insert(d.name.name.clone());
                        let mut storage = d.clone();
                        storage.init = None;
                        let init_rhs: Option<Expression> = d.init.as_ref().map(|init| {
                            let empty = std::collections::HashSet::new();
                            super::elaborate::rewrite_expr(
                                init,
                                "",
                                formals,
                                &empty,
                                &HashMap::default(),
                            )
                        });
                        allocate.push(Statement::new(
                            StatementKind::VarDecl {
                                data_type: data_type.clone(),
                                lifetime: Some(crate::ast::types::Lifetime::Static),
                                declarators: vec![storage],
                            },
                            s.span,
                        ));
                        if let Some(rhs) = init_rhs {
                            let lhs = Expression::new(
                                ExprKind::Ident(Box::new(HierarchicalIdentifier {
                                    root: None,
                                    module_scoped: false,
                                    path: vec![crate::ast::expr::HierPathSegment {
                                        name: d.name.clone(),
                                        selects: vec![],
                                        scoped: false,
                                    }],
                                    span: d.span,
                                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                                    bound: crate::ast::binding::Bound::UNSET,
                                })),
                                d.span,
                            );
                            initialize.push(Statement::new(
                                StatementKind::BlockingAssign {
                                    lvalue: lhs,
                                    rvalue: rhs,
                                },
                                s.span,
                            ));
                        }
                    }
                }
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    for st in stmts {
                        collect(
                            st,
                            module,
                            formals,
                            allocate,
                            initialize,
                            names,
                            nba_names,
                            addressed,
                            local_typedefs,
                        );
                    }
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    collect(
                        then_stmt,
                        module,
                        formals,
                        allocate,
                        initialize,
                        names,
                        nba_names,
                        addressed,
                        local_typedefs,
                    );
                    if let Some(st) = else_stmt {
                        collect(
                            st,
                            module,
                            formals,
                            allocate,
                            initialize,
                            names,
                            nba_names,
                            addressed,
                            local_typedefs,
                        );
                    }
                }
                StatementKind::Case { items, .. } => {
                    for i in items {
                        collect(
                            &i.stmt,
                            module,
                            formals,
                            allocate,
                            initialize,
                            names,
                            nba_names,
                            addressed,
                            local_typedefs,
                        );
                    }
                }
                StatementKind::For { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body }
                | StatementKind::Foreach { body, .. }
                | StatementKind::TimingControl { stmt: body, .. }
                | StatementKind::Wait { stmt: body, .. } => collect(
                    body,
                    module,
                    formals,
                    allocate,
                    initialize,
                    names,
                    nba_names,
                    addressed,
                    local_typedefs,
                ),
                _ => {}
            }
        }
        fn prepare(
            module: &ElaboratedModule,
            items: &mut crate::ast::shared_vec::SharedVec<Statement>,
            ports: &[crate::ast::decl::FunctionPort],
            routine: &str,
            ordinal: usize,
            allocate: &mut Vec<Statement>,
            initialize: &mut Vec<Statement>,
            names: &mut HashSet<String>,
            addressed: &HashSet<String>,
            automatic: bool,
        ) -> bool {
            let addressable = !addressed.is_empty()
                && items.iter().any(|stmt| {
                    Simulator::has_addressed_statics(stmt, routine, automatic, addressed)
                });
            let mut nba_names = HashSet::default();
            let mut local_typedefs = std::collections::HashSet::default();
            for stmt in items.iter() {
                Simulator::collect_nba_roots(stmt, &mut nba_names);
                Simulator::collect_local_typedef_names(stmt, &mut local_typedefs);
            }
            if !addressable
                && !items
                    .iter()
                    .any(|s| selected(s, &nba_names, &local_typedefs))
            {
                return false;
            }
            if addressable {
                for stmt in items.iter_mut() {
                    Simulator::mark_addressed_statics(stmt, routine, automatic, addressed);
                }
            }
            let span = items
                .first()
                .map(|s| s.span)
                .unwrap_or_else(crate::ast::Span::dummy);
            let mut body = Statement::new(
                StatementKind::SeqBlock {
                    name: Some(crate::ast::Identifier {
                        name: routine.to_string(),
                        span,
                    }),
                    stmts: std::mem::take(items),
                },
                span,
            );
            // Rename inner declarations before their enclosing ones so every
            // static owns a unique cell even when sibling blocks reuse a name.
            Simulator::rename_nested_shadowed(
                &mut body,
                &|_| true,
                &mut Vec::new(),
                &mut 0,
                &format!("psub{ordinal}_"),
                1,
                "",
                &mut Vec::new(),
            );
            let mut formals = HashMap::default();
            for port in ports {
                let w = super::elaborate::resolve_type_width(
                    &port.data_type,
                    Some(&module.parameters),
                    Some(&module.typedefs),
                )
                .max(1);
                let two = super::elaborate::is_type_two_state_resolved(
                    &port.data_type,
                    &module.typedef_types,
                );
                let expression = if matches!(
                    &port.data_type,
                    DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
                ) {
                    Expression::new(ExprKind::StringLiteral(String::new()), port.span)
                } else if super::elaborate::is_type_real_resolved(
                    &port.data_type,
                    &module.typedef_types,
                ) {
                    Expression::new(
                        ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Real(0.0))),
                        port.span,
                    )
                } else {
                    Expression::new(
                        ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                            size: Some(w),
                            signed: super::elaborate::is_type_signed_resolved(
                                &port.data_type,
                                &module.typedef_types,
                            ),
                            base: crate::ast::expr::NumberBase::Binary,
                            value: if two {
                                "0".repeat(w as usize)
                            } else {
                                "x".repeat(w as usize)
                            },
                            cached_val: crate::ast::cache::LiteralCache::new(None),
                        })),
                        port.span,
                    )
                };
                formals.insert(port.name.name.clone(), expression);
            }
            nba_names.clear();
            Simulator::collect_nba_roots(&body, &mut nba_names);
            let mut local_typedefs = std::collections::HashSet::default();
            Simulator::collect_local_typedef_names(&body, &mut local_typedefs);
            collect(
                &body,
                module,
                &formals,
                allocate,
                initialize,
                names,
                &nba_names,
                addressed,
                &local_typedefs,
            );
            if let StatementKind::SeqBlock { stmts, .. } = body.kind {
                *items = stmts.into();
            }
            true
        }
        let mut names = HashSet::default();
        let mut routines = HashSet::default();
        let mut allocate = Vec::new();
        let mut initialize = Vec::new();
        let mut ordinal = 0usize;
        let mut selected_memo: HashMap<usize, bool> = HashMap::default();
        let mut functions: Vec<_> = module.functions.keys().cloned().collect();
        functions.sort();
        let mut rewritten: HashMap<String, crate::ast::shared_vec::SharedVec<Statement>> =
            HashMap::default();
        for key in functions {
            let Some(original) = module.functions.get(&key) else {
                continue;
            };
            if !original.name.scopes.is_empty() {
                continue;
            }
            if let Some(items) = rewritten.get(&original.name.name.name) {
                let mut fd = original.clone();
                fd.items = items.clone();
                module.functions.insert(key, fd);
                continue;
            }
            // `psub<ordinal>_` names the cells of every routine's statics:
            // count each routine, prepared or not, so the names do not depend
            // on which bodies are still deferred.
            ordinal += 1;
            let ptr = std::sync::Arc::as_ptr(original.items.as_arc()) as usize;
            let automatic = original.lifetime == Some(crate::ast::types::Lifetime::Automatic);
            if !needs_prepare(
                &original.items,
                &original.name.name.name,
                automatic,
                addressed,
                &mut selected_memo,
                ptr,
            ) {
                continue;
            }
            Self::materialize_deferred_fn_in_place(module, &key);
            let Some(mut fd) = module.functions.get(&key).cloned() else {
                continue;
            };
            let changed = crate::ast::cache::without_scope_caches(|| {
                prepare(
                    module,
                    &mut fd.items,
                    &fd.ports,
                    &fd.name.name.name,
                    ordinal,
                    &mut allocate,
                    &mut initialize,
                    &mut names,
                    addressed,
                    automatic,
                )
            });
            if !changed {
                continue;
            }
            routines.insert(fd.name.name.name.clone());
            rewritten.insert(fd.name.name.name.clone(), fd.items.clone());
            module.functions.insert(key, fd);
        }
        let mut tasks: Vec<_> = module.tasks.keys().cloned().collect();
        tasks.sort();
        for key in tasks {
            let Some(original) = module.tasks.get(&key) else {
                continue;
            };
            if !original.name.scopes.is_empty() {
                continue;
            }
            ordinal += 1;
            let ptr = std::sync::Arc::as_ptr(original.items.as_arc()) as usize;
            let automatic = original.lifetime == Some(crate::ast::types::Lifetime::Automatic);
            if !needs_prepare(
                &original.items,
                &original.name.name.name,
                automatic,
                addressed,
                &mut selected_memo,
                ptr,
            ) {
                continue;
            }
            Self::materialize_deferred_task_in_place(module, &key);
            let Some(mut td) = module.tasks.remove(&key) else {
                continue;
            };
            let changed = crate::ast::cache::without_scope_caches(|| {
                prepare(
                    module,
                    &mut td.items,
                    &td.ports,
                    &td.name.name.name,
                    ordinal,
                    &mut allocate,
                    &mut initialize,
                    &mut names,
                    addressed,
                    automatic,
                )
            });
            if changed {
                routines.insert(td.name.name.name.clone());
            }
            module.tasks.insert(key, td);
        }
        if !allocate.is_empty() {
            let block = |stmts: Vec<Statement>| super::elaborate::InitialBlock {
                stmt: Statement::new(
                    StatementKind::SeqBlock { name: None, stmts: stmts.into() },
                    crate::ast::Span::dummy(),
                ),
                scope: String::new(),
            };
            module.static_init_blocks.insert(0, block(allocate));
            if !initialize.is_empty() {
                // §10.5: subroutine-static initializers may read module/package
                // non-constant decl inits (`static int fs = m + 100;`), so run
                // them AFTER the module decl inits — not in the leading static
                // block, which executes before them (#1872 §10.5).
                module.late_static_init_blocks.push(block(initialize));
            }
        }
        (names, routines)
    }

    /// Would `mark_static_locals` mark anything in `items` (read-only, so a
    /// subroutine with nothing to mark is not cloned)?
    pub(super) fn static_locals_to_mark(items: &[Statement], tasks: &HashSet<String>) -> bool {
        let mut probe = items.to_vec();
        Self::mark_static_locals(&mut probe, tasks);
        probe.iter().zip(items).any(|(a, b)| {
            let mut na = 0usize;
            let mut nb = 0usize;
            Self::count_static_decls(a, &mut na);
            Self::count_static_decls(b, &mut nb);
            na != nb
        })
    }

    pub(super) fn count_static_decls(s: &Statement, n: &mut usize) {
        if let StatementKind::VarDecl {
            lifetime: Some(crate::ast::types::Lifetime::Static),
            ..
        } = &s.kind
        {
            *n += 1;
        }
        let mut walk = |c: &Statement| Self::count_static_decls(c, n);
        match &s.kind {
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().for_each(&mut walk)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                walk(then_stmt);
                if let Some(e) = else_stmt {
                    walk(e);
                }
            }
            StatementKind::Case { items, .. } => items.iter().for_each(|it| walk(&it.stmt)),
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => walk(body),
            _ => {}
        }
    }

    /// Does `stmt` declare a variable that is not `automatic`?
    pub(super) fn stmt_has_static_decl(stmt: &Statement) -> bool {
        let mut decls = Vec::new();
        Self::collect_static_decls(stmt, &mut decls);
        !decls.is_empty()
    }

    /// Does `e` reference `process::self()` or `std::process::self()`, which
    /// requires a running process handle (§9.7)?
    fn expr_uses_process_self(e: &Expression) -> bool {
        fn ends_with_process(expr: &Expression) -> bool {
            match &expr.kind {
                ExprKind::Ident(h) => h.path.last().is_some_and(|s| s.name.name == "process"),
                ExprKind::MemberAccess(bx_member_access4) => { let member = &bx_member_access4.member; member.name == "process" },
                _ => false,
            }
        }
        match &e.kind {
            ExprKind::Ident(h) => {
                h.path
                    .windows(2)
                    .any(|w| w[0].name.name == "process" && w[1].name.name == "self")
                    || h.path
                        .iter()
                        .any(|seg| seg.selects.iter().any(Self::expr_uses_process_self))
            }
            ExprKind::MemberAccess(bx_member_access5) => {let (expr, member) = (&bx_member_access5.expr, &bx_member_access5.member);
                (member.name == "self" && ends_with_process(expr))
                    || Self::expr_uses_process_self(expr)
            }
            ExprKind::Call(bx_call1) => {let (func, args) = (&bx_call1.func, &bx_call1.args);
                Self::expr_uses_process_self(func)
                    || args.iter().any(Self::expr_uses_process_self)
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                Self::expr_uses_process_self(x)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::expr_uses_process_self(left) || Self::expr_uses_process_self(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::expr_uses_process_self(condition)
                    || Self::expr_uses_process_self(then_expr)
                    || Self::expr_uses_process_self(else_expr)
            }
            ExprKind::Concatenation(xs) => xs.iter().any(Self::expr_uses_process_self),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                Self::expr_uses_process_self(count)
                    || exprs.iter().any(Self::expr_uses_process_self)
            }
            ExprKind::Index { expr, index } => {
                Self::expr_uses_process_self(expr) || Self::expr_uses_process_self(index)
            }
            ExprKind::RangeSelect(bx_range_select1) => {let (expr, left, right) = (&bx_range_select1.expr, &bx_range_select1.left, &bx_range_select1.right);
                Self::expr_uses_process_self(expr)
                    || Self::expr_uses_process_self(left)
                    || Self::expr_uses_process_self(right)
            }
            _ => false,
        }
    }

    /// Is `e` built from literals and variable reads alone (no call)?
    pub(super) fn init_is_plain(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => true,
            ExprKind::Ident(h) => h
                .path
                .iter()
                .all(|seg| seg.selects.iter().all(Self::init_is_plain)),
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => Self::init_is_plain(x),
            ExprKind::Binary { left, right, .. } => {
                Self::init_is_plain(left) && Self::init_is_plain(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::init_is_plain(condition)
                    && Self::init_is_plain(then_expr)
                    && Self::init_is_plain(else_expr)
            }
            ExprKind::Concatenation(xs) => xs.iter().all(Self::init_is_plain),
            _ => false,
        }
    }

    /// Collect the declarations of `stmt`'s static block variables (§6.21:
    /// any block variable of a process not declared `automatic`), in order.
    pub(super) fn collect_static_decls(stmt: &Statement, out: &mut Vec<Statement>) {
        let mut walk = |c: &Statement| Self::collect_static_decls(c, out);
        match &stmt.kind {
            StatementKind::VarDecl {
                lifetime,
                declarators,
                data_type,
            } => {
                // See `exec_stmt_var_decl`: an initializer needs an explicit
                // `static`.
                let explicit = matches!(lifetime, Some(crate::ast::types::Lifetime::Static));
                if !matches!(lifetime, Some(crate::ast::types::Lifetime::Automatic)) {
                    // §6.21 (#1760): hoist explicit static initializers
                    // (including function calls and `new`) to run before any
                    // `initial` or `always` procedure starts; only
                    // `process::self()` requires an active process handle.
                    let ds: Vec<VarDeclarator> = declarators
                        .iter()
                        .filter(|d| match &d.init {
                            None => true,
                            Some(e) => explicit && !Self::expr_uses_process_self(e),
                        })
                        .cloned()
                        .collect();
                    if !ds.is_empty() {
                        out.push(Statement::new(
                            StatementKind::VarDecl {
                                lifetime: lifetime.clone(),
                                declarators: ds,
                                data_type: data_type.clone(),
                            },
                            stmt.span,
                        ));
                    }
                }
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                // §6.19: a packed bound can depend on an enumerator
                // introduced by an earlier typedef in this lexical block.
                // Hoisting before the typedef would pick up an outer value.
                // A typedef in a sibling block must not suppress hoisting.
                let mut enum_names = Vec::new();
                for child in stmts {
                    if let StatementKind::Typedef(td) = &child.kind
                        && let DataType::Enum(e) = &td.data_type
                    {
                        enum_names.extend(e.members.iter().map(|m| m.name.name.as_str()));
                    }
                    if !enum_names.is_empty()
                        && let StatementKind::VarDecl { data_type, .. } = &child.kind
                        && let DataType::IntegerVector { dimensions, .. }
                            | DataType::Implicit { dimensions, .. }
                            | DataType::TypeReference { dimensions, .. } = data_type
                        && dimensions.iter().any(|dim| match dim {
                            crate::ast::types::PackedDimension::Range { left, right, .. } => {
                                enum_names.iter().any(|n| Self::expr_may_name(left, n)
                                    || Self::expr_may_name(right, n))
                            }
                            _ => false,
                        })
                    {
                        continue;
                    }
                    walk(child);
                }
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                walk(then_stmt);
                if let Some(e) = else_stmt {
                    walk(e);
                }
            }
            StatementKind::Case { items, .. } => items.iter().for_each(|it| walk(&it.stmt)),
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => walk(body),
            _ => {}
        }
    }

    /// §6.21: a static block variable is created, and its initializer run,
    /// once before any process starts — not when its block is first entered:
    /// `blk.v` reads its initial value at time 0 even while the block waits
    /// on its first event. Run a process body's static declarations in a
    /// static-initializer process of its scope; the block's own declaration
    /// then finds them done (`static_block_decls`).
    /// A statement-level `typedef` also declares a type used by later
    /// declarations in the same block; the type does not exist until the
    /// block has run that typedef, so per-`stmt_has_local_typedef` a hoist
    /// of the whole block would be unsafe. But a static typed by a STANDARD
    /// type in a block that merely contains some typedef is fine to hoist.
    /// Collect the typedef names declared within `stmt`.
    pub(super) fn collect_local_typedef_names(stmt: &Statement, out: &mut std::collections::HashSet<String>) {
        let mut walk = |c: &Statement| Self::collect_local_typedef_names(c, out);
        match &stmt.kind {
            StatementKind::Typedef(td) => {
                out.insert(td.name.name.clone());
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().for_each(walk)
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                walk(then_stmt);
                if let Some(e) = else_stmt {
                    walk(e);
                }
            }
            StatementKind::Case { items, .. } => items.iter().for_each(|it| walk(&it.stmt)),
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => walk(body),
            _ => {}
        }
    }

    /// Drop static declaration statements whose type is one of the given
    /// local typedef names — those types do not exist until the block has
    /// run its typedef, so they cannot be hoisted. Standard-typed statics in
    /// the same block survive.
    pub(super) fn drop_typedef_static_decls(
        decls: Vec<Statement>,
        local: &std::collections::HashSet<String>,
    ) -> Vec<Statement> {
        if local.is_empty() {
            return decls;
        }
        decls
            .into_iter()
            .filter(|s| match &s.kind {
                StatementKind::VarDecl { data_type, .. } => match data_type {
                    crate::ast::types::DataType::TypeReference {
                        name: tn, ..
                    } if tn.scopes.is_empty() && local.contains(&tn.name.name) => false,
                    _ => true,
                },
                _ => true,
            })
            .collect()
    }

    pub(super) fn hoist_static_decls(&mut self, stmt: &Statement, scope: &str) {
        let mut decls = Vec::new();
        Self::collect_static_decls(stmt, &mut decls);
        if decls.is_empty() {
            return;
        }
        let mut local = std::collections::HashSet::default();
        Self::collect_local_typedef_names(stmt, &mut local);
        decls = Self::drop_typedef_static_decls(decls, &local);
        if decls.is_empty() {
            return;
        }
        let span = stmt.span;
        self.module
            .static_init_blocks
            .push(super::elaborate::InitialBlock {
                stmt: Statement::new(
                    StatementKind::SeqBlock {
                        name: None,
                        stmts: decls.into(),
                    },
                    span,
                ),
                scope: scope.to_string(),
            });
    }

    /// Like [`hoist_static_decls`], but for always-block-local `static`
    /// declaration initializers. These must run AFTER module/package
    /// non-constant declaration initializers (so a block-local
    /// `static int s = b + 1;` sees module-level `int b = a + 5;`), while
    /// class/instance statics stay ahead of the decl inits (#1872 §10.5).
    /// Collected here, then flushed into `static_init_blocks` by the compile
    /// phase once it has extracted the synthesized module decl inits.
    pub(super) fn hoist_static_decls_deferred(&mut self, stmt: &Statement, scope: &str) {
        let mut decls = Vec::new();
        Self::collect_static_decls(stmt, &mut decls);
        if decls.is_empty() {
            return;
        }
        let mut local = std::collections::HashSet::default();
        Self::collect_local_typedef_names(stmt, &mut local);
        decls = Self::drop_typedef_static_decls(decls, &local);
        if decls.is_empty() {
            return;
        }
        let span = stmt.span;
        self.deferred_always_static_hoists
            .push(super::elaborate::InitialBlock {
                stmt: Statement::new(
                    StatementKind::SeqBlock {
                        name: None,
                        stmts: decls.into(),
                    },
                    span,
                ),
                scope: scope.to_string(),
            });
    }

    /// An instance's always block, rewritten for its instance, with its
    /// block locals given storage of their own (`rename_instance_locals`).
    pub(super) fn materialize_pending_always(p: super::elaborate::PendingAlways) -> AlwaysBlock {
        let mut ab = p.materialize();
        Self::rename_instance_locals(&mut ab.stmt, &ab.scope);
        ab
    }

    /// §6.21/§23.6: a process of a module INSTANCE (`scope` its path) keeps
    /// its block locals' bare names while the module's items carry the
    /// instance path, so every instance of the module — and every
    /// generate-loop copy — shared one variable per local. A static local
    /// keeps its value between activations, so the instances then saw each
    /// other's values. Store each local of the block, at any depth, under a
    /// name of its own instance: a named block's under its hierarchical name
    /// (`scope.blk.v`), an unnamed block's salted with the scope. The names
    /// depend only on the block and its scope, so materializing the same
    /// block again gives the same storage.
    pub(super) fn rename_instance_locals(stmt: &mut Statement, scope: &str) {
        if scope.is_empty() {
            return;
        }
        let mut declares = false;
        Self::for_each_decl_name(stmt, &mut |_, _| declares = true);
        if !declares {
            return;
        }
        let mut tag = String::with_capacity(scope.len() + 2);
        tag.push('p');
        tag.extend(
            scope
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }),
        );
        tag.push('_');
        Self::rename_nested_shadowed(
            stmt,
            &|_| true,
            &mut Vec::new(),
            &mut 0,
            &tag,
            1,
            scope,
            &mut Vec::new(),
        );
    }

    /// §6.21/§9.3.4: alpha-rename, innermost first, the collection locals
    /// (declarators with unpacked dimensions) of every block below `depth`
    /// 0 of `stmt` that shadow a name `claims` (a module item) or a local of
    /// an enclosing block (`enclosing`). `n` numbers the renamed blocks,
    /// `tag` prefixes that number in the fresh names. In an instance's
    /// process (tag `p`) locals of every kind are renamed. A named block's
    /// locals are stored under their hierarchical name — `scope` (the
    /// instance path, or the subroutine) and the enclosing block labels
    /// (`labels`) — so `inst.blk.var` still reaches them (§23.6).
    /// True when something was renamed.
    pub(super) fn rename_nested_shadowed(
        stmt: &mut Statement,
        claims: &dyn Fn(&str) -> bool,
        enclosing: &mut Vec<String>,
        n: &mut usize,
        tag: &str,
        depth: usize,
        scope: &str,
        labels: &mut Vec<String>,
    ) -> bool {
        let unlabeled = tag.starts_with('p');
        let mut any = false;
        let mut walk =
            |s: &mut Statement, enc: &mut Vec<String>, labels: &mut Vec<String>, any: &mut bool| {
                *any |=
                    Self::rename_nested_shadowed(s, claims, enc, n, tag, depth + 1, scope, labels);
            };
        match &mut stmt.kind {
            StatementKind::SeqBlock { stmts, name }
            | StatementKind::ParBlock { stmts, name, .. } => {
                let label_mark = labels.len();
                if let Some(l) = name {
                    labels.push(l.name.clone());
                }
                let mark = enclosing.len();
                let mut mine: Vec<String> = Vec::new();
                for c in stmts.iter() {
                    if let StatementKind::VarDecl { declarators, .. }
                    | StatementKind::ParamDecl { declarators, .. } = &c.kind
                    {
                        for d in declarators {
                            if (unlabeled || !d.dimensions.is_empty())
                                && (claims(&d.name.name)
                                    || enclosing[..mark].contains(&d.name.name))
                            {
                                mine.push(d.name.name.clone());
                            }
                            enclosing.push(d.name.name.clone());
                        }
                    }
                }
                for c in stmts.iter_mut() {
                    walk(c, enclosing, labels, &mut any);
                }
                enclosing.truncate(mark);
                let labeled = labels.len() > label_mark;
                if depth > 0 && !mine.is_empty() {
                    *n += 1;
                    let taken: std::collections::HashSet<String> = mine.into_iter().collect();
                    // §23.6: a named block's locals stay reachable by their
                    // hierarchical name: they are stored under it — the
                    // named-block path, after the instance path in an
                    // instance's process (unique per instance) — and an
                    // unnamed block's are salted.
                    // A fork block's own variables (§9.3.2) are renamed the
                    // same way, as those of a `begin` block.
                    let fork = match &mut stmt.kind {
                        StatementKind::ParBlock { stmts, name, .. } => {
                            let block = StatementKind::SeqBlock {
                                name: name.take(),
                                stmts: std::mem::take(stmts),
                            };
                            Some(std::mem::replace(&mut stmt.kind, block))
                        }
                        _ => None,
                    };
                    let label = match &mut stmt.kind {
                        StatementKind::SeqBlock { name: Some(l), .. } if labeled => {
                            let mut path = labels.join(".");
                            if !scope.is_empty() {
                                path = format!("{}.{}", scope, path);
                            }
                            Some(std::mem::replace(&mut l.name, path))
                        }
                        _ => None,
                    };
                    if let Some(new) = super::elaborate::rename_process_shadowed_locals(
                        stmt,
                        &taken,
                        &format!("{}{}", tag, n),
                    ) {
                        *stmt = new;
                        any = true;
                    }
                    if let (Some(l), StatementKind::SeqBlock { name: Some(n), .. }) =
                        (label, &mut stmt.kind)
                    {
                        n.name = l;
                    }
                    if let Some(mut kind) = fork {
                        if let (
                            StatementKind::ParBlock { stmts, name, .. },
                            StatementKind::SeqBlock { stmts: s, name: n },
                        ) = (&mut kind, &mut stmt.kind)
                        {
                            *stmts = std::mem::take(s);
                            *name = n.take();
                        }
                        stmt.kind = kind;
                    }
                }
                labels.truncate(label_mark);
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                walk(then_stmt, enclosing, labels, &mut any);
                if let Some(e) = else_stmt {
                    walk(e, enclosing, labels, &mut any);
                }
            }
            StatementKind::Case { items, .. } => {
                for it in items.iter_mut() {
                    walk(&mut it.stmt, enclosing, labels, &mut any);
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::Foreach { body, .. } => walk(body, enclosing, labels, &mut any),
            StatementKind::TimingControl { stmt: s, .. } | StatementKind::Wait { stmt: s, .. } => {
                walk(s, enclosing, labels, &mut any)
            }
            _ => {}
        }
        any
    }

    /// Does a block declare variables directly (§6.21: it then opens a scope)?
    pub(super) fn stmts_declare_vars(stmts: &[Statement]) -> bool {
        stmts.iter().any(|s| {
            matches!(
                s.kind,
                StatementKind::VarDecl { .. } | StatementKind::ParamDecl { .. }
            )
        })
    }

    /// Does a block directly declare any `automatic` variables?
    pub(super) fn stmts_declare_automatic_vars(stmts: &[Statement]) -> bool {
        stmts.iter().any(|s| {
            matches!(
                s.kind,
                StatementKind::VarDecl {
                    lifetime: Some(crate::ast::types::Lifetime::Automatic),
                    ..
                }
            )
        })
    }

    /// The statements a blocking loop or branch body splices into the process
    /// stream: an unnamed `begin…end` body's own statements, unless it
    /// declares variables. Named bodies retain their scope and disable
    /// target (§9.3, §9.6.2); declarations retain their lifetime (§6.21).
    pub(super) fn spliced_body(body: &Statement) -> Vec<Statement> {
        match &body.kind {
            StatementKind::SeqBlock { stmts, name: None } if !Self::stmts_declare_vars(stmts) => {
                stmts.to_vec()
            }
            _ => vec![body.clone()],
        }
    }

    /// Cached `Arc<[Statement]>` form of `spliced_body(body)`, keyed by the
    /// static AST node address of `body` so repeated loop iterations and
    /// case/foreach entries share one allocation.
    pub(super) fn spliced_body_frame(
        &mut self,
        owner: &Arc<[Statement]>,
        body: &Statement,
    ) -> Arc<[Statement]> {
        match &body.kind {
            StatementKind::SeqBlock { stmts, name: None } if !Self::stmts_declare_vars(stmts) => {
                self.blocking_cont_frame(owner, body, 8, stmts)
            }
            _ => self.blocking_cont_frame(owner, body, 8, std::slice::from_ref(body)),
        }
    }

    /// Cached `Arc<[Statement]>` form of `pc.pushed_body(body, resume_at)`
    /// (`#delay body` / `@(ev) body` / `wait(cond) body`): shares a single
    /// 1-element continuation frame in `blocking_cont_cache` instead of
    /// deep-cloning `body` on every suspension (#1719).
    pub(super) fn pushed_body_cached(
        &mut self,
        pc: &ProcCont,
        body: &Statement,
        resume_at: usize,
    ) -> ProcCont {
        if matches!(body.kind, StatementKind::Null) {
            return pc.pushed_body(body, resume_at);
        }
        let frame = self.blocking_cont_frame(&pc.stmts, body, 11, std::slice::from_ref(body));
        pc.pushed_frame(frame, resume_at)
    }

    /// §6.21: open the scope of a block whose statements are `stmts`. Its
    /// declarations land in the enclosing call frame under their bare names
    /// (and collections in `local_dyn`), so record what they will shadow.
    /// `None` without a call frame or without declarations: nothing to undo.
    /// Allocation-free unless a declaration shadows something.
    pub(super) fn block_scope_enter(&mut self, stmts: &[Statement]) -> Option<BlockScopeSave> {
        if self.local_stack.is_empty() || !Self::stmts_declare_vars(stmts) {
            return None;
        }
        let mut sv = BlockScopeSave {
            scope_gen: self.next_frame_gen(),
            frame_gen: self.local_gen_stack.last().copied().unwrap_or(0),
            pid_mark: self.next_pid,
            ..Default::default()
        };
        // §6.21: a block variable that is not `static` hides the
        // subroutine's same-named static until the block ends, so its reads
        // and writes must not reach the static's shared cell.
        let depth = self.static_local_syncs.len();
        if !self.static_local_names.is_empty()
            && let Some((_, syncs)) = self.static_local_syncs.last_mut()
        {
            for s in stmts {
                let hide_decls = match &s.kind {
                    StatementKind::VarDecl {
                        lifetime,
                        declarators,
                        ..
                    } if !matches!(lifetime, Some(crate::ast::types::Lifetime::Static)) => {
                        Some(declarators)
                    }
                    StatementKind::ParamDecl { declarators, .. } => Some(declarators),
                    _ => None,
                };
                if let Some(declarators) = hide_decls {
                    for d in declarators {
                        let nm = &d.name.name;
                        if !self.static_local_names.contains(nm) {
                            continue;
                        }
                        if let Some(i) = syncs.iter().position(|(n, _)| n == nm) {
                            let hidden = syncs.remove(i);
                            sv.static_hidden
                                .get_or_insert_with(|| (depth, Vec::new()))
                                .1
                                // Kept with its position, where `unhide_statics` puts it back.
                                .push((i, hidden));
                        }
                    }
                }
            }
        }
        for s in stmts {
            let (data_type, is_static, declarators) = match &s.kind {
                StatementKind::VarDecl {
                    data_type,
                    lifetime,
                    declarators,
                } => (
                    data_type,
                    matches!(lifetime, Some(crate::ast::types::Lifetime::Static)),
                    declarators,
                ),
                StatementKind::ParamDecl {
                    data_type,
                    declarators,
                    ..
                } => (data_type, false, declarators),
                _ => continue,
            };
            if sv.static_mark.is_none() && is_static {
                sv.static_mark = self
                    .static_local_syncs
                    .last()
                    .map(|(_, v)| (self.static_local_syncs.len(), v.len()));
            }
            let plain = Self::type_is_plain_scalar(data_type);
            for d in declarators {
                let nm = d.name.name.as_str();
                sv.declared_names.push(nm.to_string());
                // §6.21: the local owns its name, including when an enclosing
                // subroutine has a ref formal bound directly to caller storage.
                let binding = self.ref_binding_stack.last_mut().and_then(|m| m.remove(nm));
                let alias = self.ref_alias_stack.last_mut().and_then(|m| m.remove(nm));
                let identity = self.ref_identity_stack.last_mut().is_some_and(|names| {
                    let before = names.len();
                    names.retain(|name| name != nm);
                    names.len() != before
                });
                if binding.is_some() || alias.is_some() || identity {
                    sv.ref_shadowed.push(super::call_frames::RefBindingShadow {
                        name: nm.to_string(),
                        binding,
                        alias,
                        identity,
                    });
                }
                // §13.5 / §25.9: a variable of any type hides a key left under
                // its name by an enclosing or a caller's binding too.
                let alias_hit = self
                    .local_iface_aliases
                    .last_mut()
                    .and_then(Option::as_deref_mut)
                    .and_then(|f| f.bindings.remove(nm));
                if alias_hit.is_some()
                    || (d.dimensions.is_empty() && self.is_virtual_iface_type(data_type))
                {
                    // §6.21 / §25.9: hiding a variable also hides its binding.
                    // Values alone cannot restore the enclosing vif after a
                    // nested block has rebound or cleared the same bare name.
                    sv.vif_aliases.push((nm.to_string(), alias_hit));
                }
                let type_changes = match self.module.var_decl_types.get(nm) {
                    Some(old) => !Self::dt_trivially_equal(old, data_type),
                    None => self.width_contains_key(nm),
                };
                if type_changes {
                    sv.declarations.push(DeclShadow {
                        width: self.width_get(nm),
                        signed: self.signed_signals.contains(nm),
                        real: self.real_signals.contains(nm),
                        string: self.string_signals.contains(nm),
                        meta: self.snapshot_formal_metadata(nm),
                    });
                }
                let frame = self.local_stack.last()?;
                if let Some(v) = frame.get(nm) {
                    if !sv.shadowed.iter().any(|(n, _)| n == nm) {
                        sv.shadowed.push((nm.to_string(), v.clone()));
                        sv.string_kinds
                            .push((nm.to_string(), self.task_frame_string_flag(nm)));
                    }
                }
                // §23.9 (#856): a scalar block local also hides a
                // same-named enclosing collection. Its rename is restored
                // with the rest of the block's declarations on exit.
                if let Some(ld) = self.local_dyn.last_mut() {
                    if let Some(pos) = ld.iter().rposition(|(k, _)| k == nm) {
                        sv.dyn_shadowed.push(ld.remove(pos));
                    }
                }
                if plain && d.dimensions.is_empty() {
                    continue;
                }
                // An unpacked-struct local: its `<name>.` marker and leaves.
                let marker = format!("{}.", nm);
                if frame.contains_key(&marker) {
                    for (k, v) in frame.iter() {
                        if k.starts_with(&marker) && !sv.shadowed.iter().any(|(n, _)| n == k) {
                            sv.shadowed.push((k.clone(), v.clone()));
                        }
                    }
                }
            }
        }
        if !sv.ref_shadowed.is_empty() {
            self.refresh_ref_redirect_hot();
        }
        Some(sv)
    }

    /// §6.21: close a block scope opened by `block_scope_enter`: the block's
    /// variables go out of scope and the enclosing ones they shadowed are
    /// visible again. A `static` block variable keeps its persistent value;
    /// only the frame's view of it ends here.
    pub(super) fn block_scope_exit(&mut self, stmts: &[Statement], mut sv: BlockScopeSave) {
        if self.local_gen_stack.last().copied().unwrap_or(0) != sv.frame_gen
            || self.local_stack.is_empty()
        {
            return;
        }
        self.sync_parent_frames_to_fork_children();
        if let Some((depth, len)) = sv.static_mark {
            if self.static_local_syncs.len() == depth {
                let added = self
                    .static_local_syncs
                    .last_mut()
                    .map(|(_, v)| v.split_off(len.min(v.len())))
                    .unwrap_or_default();
                // What `sync_static_locals` would write back on return, for
                // the statics that are not live-sourced.
                for (nm, key) in added {
                    if !self.static_local_names.contains(&nm) {
                        if let Some(v) = self.local_stack.last().and_then(|f| f.get(&nm)) {
                            let v = v.clone();
                            self.static_local_vars.insert(key, v);
                        }
                    }
                }
            }
        }
        // The statics the block's variables hid are visible again.
        // Each goes back at its position, which `static_mark` relies on.
        self.unhide_statics(sv.static_hidden.take());
        for s in stmts {
            let (data_type, declarators) = match &s.kind {
                StatementKind::VarDecl {
                    data_type,
                    declarators,
                    ..
                }
                | StatementKind::ParamDecl {
                    data_type,
                    declarators,
                    ..
                } => (data_type, declarators),
                _ => continue,
            };
            let plain = Self::type_is_plain_scalar(data_type);
            for d in declarators {
                let nm = d.name.name.as_str();
                if let Some(frame) = self.local_stack.last_mut() {
                    let frame = frame.make_mut();
                    frame.remove(nm);
                    if !(plain && d.dimensions.is_empty()) {
                        let marker = format!("{}.", nm);
                        if frame.contains_key(&marker) {
                            frame.retain(|k, _| !k.starts_with(&marker));
                        }
                    }
                }
                if plain && d.dimensions.is_empty() {
                    continue;
                }
                let gone = self.local_dyn.last_mut().and_then(|ld| {
                    ld.iter()
                        .rposition(|(k, _)| k == nm)
                        .map(|pos| ld.remove(pos))
                });
                if let Some((_, key)) = gone {
                    self.cleanup_dyn_storage(&key);
                }
            }
        }
        if let Some(frame) = self.local_stack.last_mut() {
            let frame = frame.make_mut();
            for (k, v) in sv.shadowed.drain(..) {
                frame.insert(k, v);
            }
        }
        if !sv.dyn_shadowed.is_empty() {
            if let Some(ld) = self.local_dyn.last_mut() {
                ld.extend(sv.dyn_shadowed);
            }
        }
        for (name, previous) in sv.vif_aliases {
            match previous {
                Some(bound) => {
                    if let Some(aliases) = self.local_vif_frame_mut() {
                        aliases.bindings.insert(name, bound);
                    }
                }
                None => {
                    if let Some(aliases) = self
                        .local_iface_aliases
                        .last_mut()
                        .and_then(Option::as_deref_mut)
                    {
                        aliases.bindings.remove(&name);
                    }
                }
            }
        }
        if !sv.ref_shadowed.is_empty() {
            for shadow in sv.ref_shadowed {
                if let Some(binding) = shadow.binding
                    && let Some(frame) = self.ref_binding_stack.last_mut()
                {
                    frame.insert(shadow.name.clone(), binding);
                }
                if let Some(alias) = shadow.alias
                    && let Some(frame) = self.ref_alias_stack.last_mut()
                {
                    frame.insert(shadow.name.clone(), alias);
                }
                if shadow.identity
                    && let Some(frame) = self.ref_identity_stack.last_mut()
                {
                    frame.push(shadow.name);
                }
            }
            self.refresh_ref_redirect_hot();
        }
        self.restore_decl_shadows(sv.declarations);
        for (name, kind) in sv.string_kinds {
            if let Some(kind) = kind {
                self.record_frame_string_kind(&name, kind);
            } else if let Some(&g) = self.local_gen_stack.last() {
                if let Some(e) = self.task_string_formals.iter_mut().find(|e| e.fgen == g) {
                    e.strings.retain(|n| n != &name);
                    e.others.retain(|n| n != &name);
                }
            }
        }
        if sv.owns_loop_frame {
            self.pop_loop_frame();
        }
        self.restore_loop_vars(&sv.loop_vars);
    }
    /// §6.21, §12.7.1: a variable a for-init declares is automatic and local
    /// to the loop, so it hides the subroutine's same-named `static` local:
    /// its reads and writes must not reach the static's shared cell. Takes
    /// the static's `static_local_syncs` entry out until the loop ends, as a
    /// block declaration does (`BlockScopeSave::static_hidden`). Called as
    /// each variable is declared, so a later initializer
    /// (`for (integer j = 0, k = j; ...)`) reads the loop's variable.
    pub(super) fn hide_loop_static(
        &mut self,
        nm: &str,
        hidden: &mut Option<(usize, Vec<(usize, (String, String))>)>,
    ) {
        if !self.static_local_names.contains(nm) {
            return;
        }
        let depth = self.static_local_syncs.len();
        if let Some((_, syncs)) = self.static_local_syncs.last_mut()
            && let Some(i) = syncs.iter().position(|(n, _)| n == nm)
        {
            let entry = syncs.remove(i);
            hidden
                .get_or_insert_with(|| (depth, Vec::new()))
                .1
                .push((i, entry));
        }
    }

    /// The statics a block or a loop hid are visible again, each back at the
    /// position it was taken from: `BlockScopeSave::static_mark` tells an
    /// enclosing block's own statics by position.
    pub(super) fn unhide_statics(
        &mut self,
        hidden: Option<(usize, Vec<(usize, (String, String))>)>,
    ) {
        if let Some((depth, hidden)) = hidden
            && self.static_local_syncs.len() == depth
            && let Some((_, syncs)) = self.static_local_syncs.last_mut()
        {
            for (i, entry) in hidden.into_iter().rev() {
                syncs.insert(i.min(syncs.len()), entry);
            }
        }
    }

    /// §6.21 for a synchronous loop: open the body block's scope once for
    /// the whole loop rather than once per iteration (each iteration's
    /// declarations replace the previous one's), and close it after the
    /// loop. Only when nothing the loop evaluates between iterations
    /// (`between`, the loop variables `names`) can name a declared variable.
    pub(super) fn loop_scope_open(
        &mut self,
        body: &Statement,
        between: &[&Expression],
        names: &[String],
    ) -> Option<(BlockScopeSave, (usize, u64))> {
        let StatementKind::SeqBlock { stmts, .. } = &body.kind else {
            return None;
        };
        if self.local_stack.is_empty()
            || !Self::stmts_declare_vars(stmts)
            || self.statement_needs_task_frame(body)
        {
            return None;
        }
        for s in stmts {
            if let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &s.kind
            {
                for d in declarators {
                    let nm = d.name.name.as_str();
                    if names.iter().any(|n| n == nm)
                        || between.iter().any(|e| Self::expr_may_name(e, nm))
                    {
                        return None;
                    }
                }
            }
        }
        let sv = self.block_scope_enter(stmts)?;
        let prev = std::mem::replace(
            &mut self.hoisted_scope,
            (body as *const Statement as usize, sv.frame_gen),
        );
        Some((sv, prev))
    }

    /// Close a scope `loop_scope_open` opened.
    pub(super) fn loop_scope_close(
        &mut self,
        body: &Statement,
        open: Option<(BlockScopeSave, (usize, u64))>,
    ) {
        let Some((sv, prev)) = open else {
            return;
        };
        self.hoisted_scope = prev;
        if let StatementKind::SeqBlock { stmts, .. } = &body.kind {
            self.block_scope_exit(stmts, sv);
        }
    }

    /// Could evaluating `e` read the bare name `nm`? Conservative: any
    /// expression form not listed here answers yes.
    pub(super) fn expr_may_name(e: &Expression, nm: &str) -> bool {
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => false,
            ExprKind::Ident(h) => {
                h.path.first().is_some_and(|s| {
                    s.name.name == nm || s.selects.iter().any(|x| Self::expr_may_name(x, nm))
                }) || h
                    .path
                    .iter()
                    .skip(1)
                    .any(|s| s.selects.iter().any(|x| Self::expr_may_name(x, nm)))
            }
            ExprKind::Paren(i) | ExprKind::Unary { operand: i, .. } => Self::expr_may_name(i, nm),
            ExprKind::Binary { left, right, .. } => {
                Self::expr_may_name(left, nm) || Self::expr_may_name(right, nm)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::expr_may_name(condition, nm)
                    || Self::expr_may_name(then_expr, nm)
                    || Self::expr_may_name(else_expr, nm)
            }
            ExprKind::Index { expr, index } => {
                Self::expr_may_name(expr, nm) || Self::expr_may_name(index, nm)
            }
            ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right);
                Self::expr_may_name(expr, nm)
                    || Self::expr_may_name(left, nm)
                    || Self::expr_may_name(right, nm)
            }
            ExprKind::MemberAccess(bx_member_access6) => { let expr = &bx_member_access6.expr; Self::expr_may_name(expr, nm) },
            ExprKind::Concatenation(parts) => parts.iter().any(|p| Self::expr_may_name(p, nm)),
            ExprKind::Call(bx_call2) => {let (func, args) = (&bx_call2.func, &bx_call2.args);
                Self::expr_may_name(func, nm) || args.iter().any(|a| Self::expr_may_name(a, nm))
            }
            ExprKind::SystemCall(bx_system_call) => { let args = &bx_system_call.args; args.iter().any(|a| Self::expr_may_name(a, nm)) },
            _ => true,
        }
    }

    /// The trailing `Null` of a flattened scoped block's frame: close the
    /// innermost open block scope when it belongs to this frame.
    #[inline(never)]
    pub(super) fn block_scope_sentinel(&mut self, pc: &ProcCont) {
        let key = Self::frame_key(&pc.stmts);
        if self.block_scope_saves.last().map(|sv| sv.frame_key) != Some(key) {
            return;
        }
        let sv = self.block_scope_saves.pop().expect("checked above");
        let n = pc.stmts.len().saturating_sub(1);
        self.block_scope_exit(&pc.stmts[..n], sv);
    }

    /// The frame of a flattened unnamed block that opened a scope: its
    /// statements and a trailing `Null` that closes the scope (see
    /// `block_scope_sentinel`).
    pub(super) fn scoped_block_frame(
        &mut self,
        owner: &Arc<[Statement]>,
        stmt: &Statement,
        inner: &[Statement],
    ) -> Arc<[Statement]> {
        let key = (stmt as *const Statement as usize, 3u8);
        if let Some((_, f)) = self.blocking_cont_cache.get(&key) {
            return f.clone();
        }
        let mut v: Vec<Statement> = Vec::with_capacity(inner.len() + 1);
        v.extend_from_slice(inner);
        v.push(Statement::new(StatementKind::Null, stmt.span));
        let f: Arc<[Statement]> = Arc::from(v);
        self.blocking_cont_cache
            .insert(key, (Arc::clone(owner), f.clone()));
        f
    }

    /// class-perf loop-heat probe: does this statement tree contain a looping
    /// statement (`for`/`while`/`do`/`foreach`/`repeat`/`forever`)? The
    /// adaptive tier counter measures heat by *number of calls*; this is the
    /// *iterations-of-one-call* heat signal that once-called loop-heavy bodies
    /// (a UVM `run_phase` holding a 5M loop) expose. Structural only — cheap,
    /// pure traversal, no per-iteration cost, generality independent of any
    /// library.
    pub(super) fn body_has_loop(&self, stmts: &[Statement]) -> bool {
        stmts.iter().any(|s| self.stmt_has_loop(s))
    }
    /// class-perf loop-heat boost (MEMOIZATION / pass B): whether a method is
    /// a wait-free loop candidate = its body structurally contains a loop and
    /// does not block. This is the probe the maintainer flagged as a per-call
    /// cost; it is a pure function of the declaration (instance-independent),
    /// so it is memoized once per method id and never re-walked.
    pub(super) fn is_loop_candidate(
        &mut self,
        key: (u32, u32, u32),
        cname: &str,
        kind: &CompiledBodyKind,
        body: &[Statement],
    ) -> bool {
        if let Some(v) = self.compiled_method_boost_qual.get(&key) {
            return *v;
        }
        let has_loop = self.body_has_loop(body);
        let wait_free = match kind {
            CompiledBodyKind::Task(t) => !self.method_body_can_suspend(cname, &t.ports, &t.items),
            _ => !self.stmts_have_blocking(body),
        };
        let v = has_loop && wait_free;
        self.compiled_method_boost_qual.insert(key, v);
        v
    }
    /// class-perf loop-heat boost (MEASURED HEAT / pass C): record `iters`
    /// loop back-edges (iterations) executed by the innermost not-yet-compiled
    /// loop-candidate method currently on the AST interpreter. Called once per
    /// loop EXIT (never per iteration), and a no-op when the heat stack is
    /// empty (boost off), so the default path pays only the `last()` branch.
    pub(super) fn record_ast_loop_heat(&mut self, iters: u64) {
        if let Some(&key) = self.compiled_method_heat_stack.last() {
            let e = self.compiled_method_loop_heat.entry(key).or_insert(0);
            *e = e.saturating_add(iters);
        }
    }

    pub(super) fn stmt_has_loop(&self, stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::For { body: _, .. }
            | StatementKind::While { body: _, .. }
            | StatementKind::DoWhile { body: _, .. }
            | StatementKind::Foreach { body: _, .. }
            | StatementKind::Repeat { body: _, .. }
            | StatementKind::Forever { body: _ } => true,
            StatementKind::SeqBlock { stmts, .. } => stmts.iter().any(|s| self.stmt_has_loop(s)),
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                self.stmt_has_loop(then_stmt)
                    || else_stmt.as_ref().is_some_and(|e| self.stmt_has_loop(e))
            }
            StatementKind::Case { items, .. } => {
                items.iter().any(|it| self.stmt_has_loop(&it.stmt))
            }
            StatementKind::RandCase { items } => items.iter().any(|(_, s)| self.stmt_has_loop(s)),
            StatementKind::ParBlock { stmts, .. } => stmts.iter().any(|s| self.stmt_has_loop(s)),
            _ => false,
        }
    }

    /// Check if any statements contain blocking constructs (timing, events, wait).
    pub(super) fn stmts_have_blocking(&self, stmts: &[Statement]) -> bool {
        stmts.iter().any(|s| self.stmt_is_blocking(s))
    }
    pub(super) fn stmt_is_blocking(&self, stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::TimingControl { .. } => true,
            StatementKind::Wait { .. } => true,
            StatementKind::WaitOrder { .. } => true,
            // §9.6.1: `wait fork` suspends until all descendants finish —
            // inside a begin-block it must route through the suspend-aware
            // runner (the plain exec arm is a no-op).
            StatementKind::WaitFork => true,
            StatementKind::RandCase { items } => {
                items.iter().any(|(_, s)| self.stmt_is_blocking(s))
            }
            // §9.4.5 intra-assignment delay / event control suspends the
            // process. Missing the event form ran `always v = @(e) x;` as a
            // plain statement: no wait, and the marker call evaluated to 0.
            StatementKind::BlockingAssign { rvalue, .. } => Self::intra_timing_suspends(rvalue),
            StatementKind::SeqBlock { stmts, .. } => stmts.iter().any(|s| self.stmt_is_blocking(s)),
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                self.stmt_is_blocking(then_stmt)
                    || else_stmt.as_ref().is_some_and(|e| self.stmt_is_blocking(e))
            }
            StatementKind::Forever { body } => self.stmt_is_blocking(body),
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Foreach { body, .. } => self.stmt_is_blocking(body),
            StatementKind::Case { items, .. } => {
                items.iter().any(|it| self.stmt_is_blocking(&it.stmt))
            }
            // `fork...join` / `join_any` suspends the calling process until its
            // children finish, so a task containing one must be inlined (run via
            // the suspend-aware run_process_stmts) — otherwise the synchronous
            // path mishandles the join and drops the post-join continuation
            // (this is what stalls tasks that fork sequence bodies).
            // `join_none` returns immediately, so it doesn't make the enclosing
            // task blocking on its own.
            StatementKind::ParBlock { join_type, .. } => !matches!(join_type, JoinType::JoinNone),
            // A call to a blocking task. Forwarding task chains forward through
            // thin wrappers whose body is a single call; such a wrapper is
            // blocking-via-call even though it has no structural wait, so it
            // must inline for the eventual suspend point to reach the
            // suspend-aware path. Follow the declared body of a user task.
            StatementKind::Expr(e) => {
                // §9.7: `process_handle.await()` blocks the calling process
                // until the target terminates. A `forever { h.await(); ... }`
                // body (the sequencer's re-arbitration fork) must be detected
                // as blocking so exec_forever_sched routes it through
                // run_process_stmts, where the await is intercepted and the
                // process parks in await_waiters instead of busy-spinning.
                if Self::expr_is_proc_await(e) || Self::expr_is_proc_suspend(e) {
                    return true;
                }
                if self.expr_calls_dpi_task(e) {
                    return true;
                }
                // Follow user task calls into their bodies so blocking tasks
                // reached through loop/conditional bodies still use the
                // suspend-aware runner. Built-in mailbox operations have no body.
                Self::call_is_blocking_mailbox_task(e) || self.callee_transitively_blocks(e)
            }
            StatementKind::Repeat { body, .. } => self.stmt_is_blocking(body),
            _ => false,
        }
    }

    /// Does this statement need a real *process* context (the ability to
    /// suspend and resume) — as opposed to merely containing a `#delay`?
    ///
    /// `stmt_is_blocking` answers the broader question "must this run through
    /// the suspend-aware runner", and says YES for a plain `#delay` too. But
    /// the synchronous `exec_statement` path DOES implement `TimingControl::
    /// Delay`: it flushes NBA, settles, advances time and runs the intervening
    /// event regions. Only genuinely suspending constructs — event controls,
    /// `wait`, `fork…join`, `forever` — cannot run there.
    ///
    /// `exec_expr_stmt` uses this instead of `stmt_is_blocking` so that a
    /// parenless enable of a delay-only task still RUNS. It previously used the
    /// broad predicate and silently DROPPED the whole call: a vendor
    /// register-file cell enabled its write task from an `always @(wclk)`
    /// block, that task reached a `#0` two levels down, and so every write was
    /// discarded — the memory read back all-X. Tasks that truly need
    /// suspension keep the old (skip) behaviour, which this does not change.
    pub(super) fn stmt_needs_process_context(&self, stmt: &Statement, depth: u32) -> bool {
        // Guard against deep/cyclic call chains; treat an over-deep chain as
        // needing a process (conservative = preserves the old skip).
        if depth > 8 {
            return true;
        }
        match &stmt.kind {
            StatementKind::TimingControl {
                control,
                stmt: inner,
            } => match control {
                // A pure delay is executable synchronously.
                TimingControl::Delay(_) => self.stmt_needs_process_context(inner, depth),
                // Event control / repeat-event genuinely suspend.
                _ => true,
            },
            StatementKind::Wait { .. }
            | StatementKind::WaitOrder { .. }
            | StatementKind::WaitFork => true,
            // `forever` in a synchronous context would spin without ever
            // yielding to the scheduler.
            StatementKind::Forever { .. } => true,
            StatementKind::ParBlock { join_type, .. } => !matches!(join_type, JoinType::JoinNone),
            // Intra-assignment delay: keep the conservative old behaviour.
            StatementKind::BlockingAssign { rvalue, .. } => {
                Self::intra_delay_marker(rvalue).is_some()
            }
            StatementKind::RandCase { items } => items
                .iter()
                .any(|(_, s)| self.stmt_needs_process_context(s, depth)),
            StatementKind::SeqBlock { stmts, .. } => stmts
                .iter()
                .any(|s| self.stmt_needs_process_context(s, depth)),
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                self.stmt_needs_process_context(then_stmt, depth)
                    || else_stmt
                        .as_ref()
                        .is_some_and(|e| self.stmt_needs_process_context(e, depth))
            }
            StatementKind::For { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::Repeat { body, .. } => self.stmt_needs_process_context(body, depth),
            StatementKind::Case { items, .. } => items
                .iter()
                .any(|it| self.stmt_needs_process_context(&it.stmt, depth)),
            StatementKind::Expr(e) => {
                if Self::expr_is_proc_await(e) || Self::expr_is_proc_suspend(e) {
                    return true;
                }
                if Self::call_is_blocking_mailbox_task(e) {
                    return true;
                }
                // Follow user task/function calls into their bodies.
                let callee = match &e.kind {
                    ExprKind::Call(bx_call3) => { let func = &bx_call3.func; &**func },
                    ExprKind::Ident(_) => e,
            ExprKind::MemberAccess(_bx_member_access7) => e,
                    _ => return false,
                };
                let name = match &callee.kind {
                    ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                    ExprKind::MemberAccess(bx_member_access8) => { let member = &bx_member_access8.member; Some(member.name.as_str()) },
                    _ => None,
                };
                let Some(n) = name else { return false };
                // Include package-qualified and instance-scoped declarations
                // and check the materialized body when it was deferred.
                let task = self.module.tasks.get_key_value(n).or_else(|| {
                    self.module.tasks.iter().find(|(key, _)| {
                        key.rsplit(['.', ':']).next() == Some(n)
                    })
                });
                if let Some((key, task)) = task {
                    self.module
                        .resolved_task_items(key, task)
                        .iter()
                        .any(|s| self.stmt_needs_process_context(s, depth + 1))
                } else {
                    self.subroutine_name_blocks(n)
                }
            }
            _ => false,
        }
    }

    /// Transitive blocking detection: true if the call `expr` targets a user
    /// subroutine whose body eventually reaches a blocking construct.
    pub(super) fn callee_transitively_blocks(&self, expr: &Expression) -> bool {
        // A subroutine call in statement position can parse as Call{func},
        // a bare Ident (`task_name;` with no args), or a MemberAccess
        // (`obj.method;`). Extract the leaf callee name from any of these.
        let callee = match &expr.kind {
            ExprKind::Call(bx_call4) => { let func = &bx_call4.func; &**func },
            other_kind @ (ExprKind::Ident(_) | ExprKind::MemberAccess(_)) => {
                let _ = other_kind;
                expr
            }
            _ => return false,
        };
        let name = match &callee.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            ExprKind::MemberAccess(bx_member_access9) => { let member = &bx_member_access9.member; Some(member.name.as_str()) },
            _ => None,
        };
        match name {
            Some(n) => self.subroutine_name_blocks(n),
            None => false,
        }
    }

    /// Memoized: does the subroutine named `name` (free task/function, or any
    /// same-named class method — over-approximated by name) transitively reach a
    /// blocking construct? A tentative `false` is cached before recursing so
    /// cyclic/recursive calls terminate (a pure cycle with no real blocker is
    /// correctly non-blocking).
    pub(super) fn subroutine_name_blocks(&self, name: &str) -> bool {
        // A call cycle (`a -> b -> a`) must not leave a member cached as
        // non-blocking on the strength of the cycle's own assumption (see
        // `CycleMemo`).
        self.tb_cache
            .get(name, || self.subroutine_name_blocks_uncached(name))
    }

    pub(super) fn subroutine_name_blocks_uncached(&self, name: &str) -> bool {
        let mut blocks = false;
        if let Some(t) = self.module.tasks.get(name) {
            blocks = self.stmts_have_blocking(&self.module.resolved_task_items(name, t));
        }
        if !blocks {
            if let Some(f) = self.module.functions.get(name) {
                blocks = self.stmts_have_blocking(&f.items);
            }
        }
        if !blocks {
            // Hierarchical / interface tasks are keyed by their FULL inlined
            // path ("u_if.sample_one"), so the leaf-name lookup above misses
            // them — a monitor BFM task with `@(negedge clk)` was classified
            // non-blocking, executed synchronously, and its event control
            // aborted the body instead of suspending (the caller's forever
            // loop then spun at t=0). Over-approximate by leaf suffix: if ANY
            // task keyed `*.name` blocks, treat the call as blocking (the
            // suspend-aware path is correct for non-blocking bodies too,
            // merely slower).
            for (key, task) in self.module.tasks.iter() {
                if key.rsplit(['.', ':']).next() == Some(name)
                    && self.stmts_have_blocking(&self.module.resolved_task_items(key, task))
                {
                    blocks = true;
                    break;
                }
            }
        }
        if !blocks {
            // Method-by-name across all classes (the receiver's dynamic type
            // isn't known here, so over-approximate: blocking if ANY class's
            // same-named method body blocks).
            'outer: for cls in self.module.classes.values() {
                if let Some(m) = cls.methods.get(name) {
                    let items = match &m.kind {
                        crate::ast::decl::ClassMethodKind::Function(f)
                        | crate::ast::decl::ClassMethodKind::Extern(f)
                        | crate::ast::decl::ClassMethodKind::PureVirtual(f) => &f.items,
                        crate::ast::decl::ClassMethodKind::Task(t) => &t.items,
                    };
                    if self.stmts_have_blocking(items) {
                        blocks = true;
                        break 'outer;
                    }
                }
            }
        }
        blocks
    }

    /// Mailboxes implement these blocking methods intrinsically (§15.4.1).
    fn call_is_blocking_mailbox_task(expr: &Expression) -> bool {
        let func = match &expr.kind {
            ExprKind::Call(bx_call5) => { let func = &bx_call5.func; func },
            _ => return false,
        };
        let name = match &func.kind {
            ExprKind::Ident(h) if h.path.len() > 1 => {
                h.path.last().map(|s| s.name.name.as_str())
            }
            ExprKind::MemberAccess(bx_member_access10) => { let member = &bx_member_access10.member; Some(member.name.as_str()) },
            _ => None,
        };
        matches!(name, Some("put" | "get" | "peek"))
    }

    /// For a statement-position method call (`obj.task(...)`, or `obj.a.task(...)`)
    /// whose receiver handle resolves to null (0), the call cannot suspend: a
    /// null handler runs no body, so weaving the loop through the suspend-aware
    /// runner imprints one recursion per iteration and livelocks (`forever {
    /// null_handle.wait_trigger(); }` spins at 100% CPU instead of being bounded).
    /// The reference simulator treats dereferencing `this` of a null handle as a
    /// runtime fatal and aborts; we mirror that with an explicit error plus
    /// terminate (not a stall), so the run stops instead of burning the CPU. A
    /// null receiver on a mailbox `get`/`put`/`peek` is NOT handled here —
    /// that has its own dedicated null-mailbox diagnostic.
    pub(super) fn blocking_call_on_null_receiver(&mut self, s: &Statement) -> bool {
        let StatementKind::Expr(expr) = &s.kind else {
            return false;
        };
        let ExprKind::Call(bx_call6) = &expr.kind else {
            return false;
        };let func = &bx_call6.func;
        // §25.5.4/§25.9: a task of an interface or module INSTANCE, reached by
        // hierarchical path or through a virtual interface, has no class
        // receiver. The receiver name holds no object handle (a vif property
        // reads 0), so the check below took `vif.t()` in a `forever` for a
        // null dereference and silently retired the loop.
        if self.resolve_hier_task_target(func).is_some() {
            return false;
        }
        let rh = match &func.kind {
            // `w.m(...)` / `w.a.m(...)` — flattened multi-segment Ident.
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let head = hier_prefix(h);
                let recv = Expression::new(ExprKind::Ident(Box::new(head)), expr.span);
                self.eval_handle_expr(&recv)
            }
            // `w.m(...)` — MemberAccess form.
            ExprKind::MemberAccess(bx_member_access11) => { let recv = &bx_member_access11.expr; self.eval_handle_expr(recv) },
            _ => None,
        };
        if rh != Some(0) {
            return false;
        }
        let what = match &func.kind {
            ExprKind::Ident(h) => h
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect::<Vec<_>>()
                .join("."),
            ExprKind::MemberAccess(bx_member_access12) => { let (expr, member) = (&bx_member_access12.expr, &bx_member_access12.member); format!(
                "{}.{}",
                self.span_source_snippet_in(expr.span, None)
                    .unwrap_or_else(|| "<null>".to_string()),
                member.name
            ) },
            _ => "<call>".to_string(),
        };
        // Mirror the property-deref path (§8.4): a null `this` deref at the TOP
        // level (module/TB process body) is the user's bug — fatal, like the
        // reference simulator aborting. But inside a class method (deep UVM
        // library code, an emulation gap can leave a handle null) report a
        // corrected diagnostic and stop just this forever process instead of
        // killing the whole UVM run.
        let in_method = self.this_stack.last().copied().flatten().is_some()
            || self.class_context_stack.last().cloned().flatten().is_some()
            || !self.local_stack.is_empty();
        if !in_method {
            let m = format!(
                "[xezim][error] null receiver at time {} — task/function call \
                 `{}` on a null class handle. The reference simulator dereferences \
                 'this' of null and aborts; a blocking call here cannot suspend, so a \
                 `forever` around it would spin forever.",
                self.time, what
            );
            self.record_output(m.clone());
            self.stdout_writeln(&m);
            self.abort_run();
            return true;
        }
        true
    }

    /// Is `s` a (potentially blocking) mailbox `get`/`peek` call — `mb.get(v)`
    /// or `mb.peek(v)` (either MemberAccess or flattened hier-Ident form)? Such
    /// a call blocks when the mailbox is empty; inside a `forever` it must route
    /// through the suspend-aware runner (which parks on an empty box) instead of
    /// running synchronously and delta-spinning the loop.
    pub(super) fn stmt_is_mailbox_get(s: &Statement) -> bool {
        if let StatementKind::Expr(e) = &s.kind {
            if let ExprKind::Call(bx_call7) = &e.kind {let (func, args) = (&bx_call7.func, &bx_call7.args);
                if args.is_empty() {
                    return false;
                }
                let m = match &func.kind {
                    ExprKind::MemberAccess(bx_member_access13) => { let member = &bx_member_access13.member; member.name.as_str() },
                    ExprKind::Ident(h) if h.path.len() >= 2 => {
                        h.path.last().unwrap().name.name.as_str()
                    }
                    _ => "",
                };
                return m == "get" || m == "peek";
            }
        }
        false
    }

    /// `after` used to be a flat slice of the CURRENT frame's remainder, so
    /// everything behind that frame in the continuation chain was dropped:
    /// a `forever` nested inside a `begin...end` lost every statement after
    /// the enclosing block (its `$finish` included) the moment it broke out,
    /// which presented as a hang. Take the chain and splice with
    /// `ProcCont::pushed`, exactly like the other suspend-aware arms.
    /// The continuation a forever loop parks with at statement `i` of its
    /// body: `[first, rest of the body, ForeverTail { body }]`, built once
    /// per (body, i, site) and shared afterwards. `pc.stmts` — the frame
    /// that owns `body` — is kept alive by the entry so the address key
    /// cannot be recycled by another allocation. The ForeverTail inside the
    /// shared frame is what the next iteration keys on, so from the second
    /// wake-up on every iteration of every loop is a lookup.
    /// Shared continuation frame for an immutable statement list entered
    /// from the process path (a blocking `begin/end` or a blocking chosen
    /// `if` branch). Keyed per process like `forever_cont_cache`: sibling
    /// instances share spans but never a pid.
    /// §9.6.2: the frame of a flattened NAMED block — its statements and a
    /// trailing `Null`, so the frame is never dropped from a continuation
    /// chain as exhausted while the block is still running (`ProcCont::pushed`
    /// elides spent frames) — registered so a `disable` can find where the
    /// block ends.
    pub(super) fn named_block_frame(
        &mut self,
        owner: &Arc<[Statement]>,
        stmt: &Statement,
        inner: &[Statement],
        name: &str,
    ) -> Arc<[Statement]> {
        let key = (stmt as *const Statement as usize, 2u8);
        if let Some((_, f)) = self.blocking_cont_cache.get(&key) {
            return f.clone();
        }
        let mut v: Vec<Statement> = Vec::with_capacity(inner.len() + 1);
        v.extend_from_slice(inner);
        v.push(Statement::new(StatementKind::Null, stmt.span));
        let f: Arc<[Statement]> = Arc::from(v);
        self.named_block_frames
            .insert(Self::frame_key(&f), name.to_string());
        self.blocking_cont_cache
            .insert(key, (Arc::clone(owner), f.clone()));
        f
    }

    pub(super) fn blocking_cont_frame(
        &mut self,
        owner: &Arc<[Statement]>,
        node: &Statement,
        kind: u8,
        stmts: &[Statement],
    ) -> Arc<[Statement]> {
        let key = (node as *const Statement as usize, kind);
        if let Some((_, f)) = self.blocking_cont_cache.get(&key) {
            return f.clone();
        }
        let f: Arc<[Statement]> = Arc::from(stmts.to_vec());
        self.blocking_cont_cache
            .insert(key, (Arc::clone(owner), f.clone()));
        f
    }

    pub(super) fn fork_child_frame(
        &mut self,
        s: &Statement,
        source: &crate::ast::shared_vec::SharedVec<Statement>,
    ) -> Arc<[Statement]> {
        debug_assert!(source.iter().any(|node| std::ptr::eq(node, s)));
        let key = (s as *const Statement as usize, SYNCHRONOUS_FORK_FRAME_KIND);
        if let Some((_, f)) = self.blocking_cont_cache.get(&key)
            && f.first().is_some_and(|st| st.span == s.span)
        {
            return f.clone();
        }
        let f: Arc<[Statement]> = Arc::from(std::slice::from_ref(s));
        // §9.3.2: the key addresses the original child, not its frame copy.
        // Retain its exact backing allocation, including in explicit clone
        // modes; this owner is a lifetime anchor and is never executed.
        let owner = Arc::from(vec![Statement::new(
            StatementKind::SeqBlock {
                name: None,
                stmts: Arc::clone(source.as_arc()).into(),
            },
            s.span,
        )]);
        self.blocking_cont_cache.insert(key, (owner, f.clone()));
        f
    }

    /// §9.3/§13.3: cache an owner for forks and nested blocks that suspend.
    /// A flat delay needs no continuation-cache owner and keeps its original
    /// lifetime. Inspect syntax without entering other task declarations.
    fn statement_needs_task_frame(&self, stmt: &Statement) -> bool {
        use StatementKind::*;
        let contains = |stmt: &Statement| self.statement_needs_task_frame(stmt);
        match &stmt.kind {
            ParBlock { .. } => true,
            SeqBlock { stmts, .. } => self.stmts_have_blocking(stmts) || stmts.iter().any(contains),
            If {
                then_stmt,
                else_stmt,
                ..
            } => contains(then_stmt) || else_stmt.as_deref().is_some_and(contains),
            Case { items, .. } => items.iter().any(|item| contains(&item.stmt)),
            RandCase { items } => items.iter().any(|(_, stmt)| contains(stmt)),
            ForeachTail(ft) => contains(&ft.body),
            For { body, .. }
            | Foreach { body, .. }
            | While { body, .. }
            | DoWhile { body, .. }
            | Repeat { body, .. }
            | Forever { body }
            | ForeverTail { body }
            | RsAction { body }
            | TimingControl { stmt: body, .. }
            | Wait { stmt: body, .. } => contains(body),
            Assertion(assertion) => {
                assertion.action.as_deref().is_some_and(contains)
                    || assertion.else_action.as_deref().is_some_and(contains)
            }
            WaitOrder { pass, fail, .. } => {
                pass.as_deref().is_some_and(contains) || fail.as_deref().is_some_and(contains)
            }
            Import(_) | Null
            | ScopePop
            | LoopStep
            | DisableFork
            | Expr(_)
            | BlockingAssign { .. }
            | NonblockingAssign { .. }
            | EventTrigger { .. }
            | WaitFork
            | Disable(_)
            | Return(_)
            | Break
            | Continue
            | ProceduralContinuous(_)
            | VarDecl { .. }
            | ParamDecl { .. }
            | Typedef(_)
            | Coverpoint { .. }
            | Cross { .. }
            | RsReturn => false,
        }
    }

    /// §13.3.1–§13.3.2: share immutable task statements, not invocation
    /// storage, for forks or nested suspending blocks after a site is reused.
    /// Flat task bodies keep the original path without a site marker. The first
    /// eligible call keeps the original body lifetime; retain only its declaration
    /// and site marker.
    /// Keep ScopePop in the body to preserve assertion flush boundaries (§16.4.2).
    pub(super) fn task_body_frame(
        &mut self,
        td: &std::rc::Rc<crate::ast::decl::TaskDeclaration>,
        call_span: crate::ast::Span,
    ) -> Option<Arc<[Statement]>> {
        let declaration = std::rc::Rc::as_ptr(td) as usize;
        let needs_frame = match self.task_frame_eligibility.get(&declaration) {
            Some((_, eligible)) => *eligible,
            None => {
                let eligible = td
                    .items
                    .iter()
                    .any(|stmt| self.statement_needs_task_frame(stmt));
                self.task_frame_eligibility
                    .insert(declaration, (td.clone(), eligible));
                eligible
            }
        };
        if !needs_frame {
            // Flat blocking task: share one immutable `Arc<[Statement]>` per
            // declaration (`task_frame_eligibility` retains `td`, so the
            // declaration address stays valid; `ScopePop`'s span is unused).
            if let Some(frame) = self.flat_task_frame_cache.get(&declaration) {
                return Some(Arc::clone(frame));
            }
            let mut cont: Vec<Statement> = Vec::with_capacity(td.items.len() + 1);
            crate::ast::cache::with_fresh_scope_caches(|| cont.extend_from_slice(&td.items));
            cont.push(Statement::new(StatementKind::ScopePop, call_span));
            let frame: Arc<[Statement]> = Arc::from(cont);
            self.flat_task_frame_cache
                .insert(declaration, Arc::clone(&frame));
            return Some(frame);
        }
        let key = (declaration, call_span.start as usize, call_span.end as usize);
        if let Some((_, frame)) = self.task_frame_cache.get(&key) {
            if let Some(frame) = frame {
                return Some(frame.clone());
            }
        } else {
            self.task_frame_cache.insert(key, (td.clone(), None));
            return None;
        }
        let mut cont: Vec<Statement> = Vec::with_capacity(td.items.len() + 1);
        // §13.3/§23.6: continuation caches key nested statement addresses.
        // Own this site's tree and contextual caches before executing it.
        crate::ast::cache::with_fresh_scope_caches(|| cont.extend_from_slice(&td.items));
        cont.push(Statement::new(StatementKind::ScopePop, call_span));
        let frame: Arc<[Statement]> = Arc::from(cont);
        self.task_frame_cache
            .insert(key, (td.clone(), Some(frame.clone())));
        Some(frame)
    }

    /// A class task's body followed by its `ScopePop` sentinel (spanned at
    /// the call), shared per (task, call site) instead of cloned per call.
    /// The entry keeps the method alive, so its address cannot be recycled.
    pub(super) fn class_task_body_frame(
        &mut self,
        tm: &Arc<crate::ast::decl::ClassMethod>,
        call_span: crate::ast::Span,
    ) -> Arc<[Statement]> {
        let key = (
            Arc::as_ptr(tm) as usize,
            call_span.start as usize,
            call_span.end as usize,
        );
        if let Some((_, f)) = self.class_task_frame_cache.get(&key) {
            return f.clone();
        }
        let crate::ast::decl::ClassMethodKind::Task(td) = &tm.kind else {
            unreachable!("class_task_body_frame takes tasks only")
        };
        let mut cont: Vec<Statement> = Vec::with_capacity(td.items.len() + 1);
        // Each method call site owns its nested continuation/cache identity.
        crate::ast::cache::with_fresh_scope_caches(|| cont.extend_from_slice(&td.items));
        cont.push(Statement::new(StatementKind::ScopePop, call_span));
        let f: Arc<[Statement]> = Arc::from(cont);
        self.class_task_frame_cache
            .insert(key, (tm.clone(), f.clone()));
        f
    }

    pub(super) fn forever_cont(
        &mut self,
        pid: usize,
        body: &Statement,
        body_stmts: &[Statement],
        i: usize,
        kind: u8,
        first: &Statement,
    ) -> Arc<[Statement]> {
        let key = (pid, body.span.start as usize, body.span.end as usize, i, kind);
        if let Some(cont) = self.forever_cont_cache.get(&key) {
            return cont.clone();
        }
        let mut cont: Vec<Statement> = Vec::with_capacity(body_stmts.len() - i + 1);
        cont.push(first.clone());
        cont.extend_from_slice(&body_stmts[i + 1..]);
        cont.push(Statement::new(
            StatementKind::ForeverTail {
                body: Box::new(body.clone()),
            },
            body.span,
        ));
        let cont: Arc<[Statement]> = Arc::from(cont);
        self.exec_cache_pids.insert(key.0);
        self.forever_cont_cache.insert(key, cont.clone());
        cont
    }

    pub(super) fn exec_forever_sched(
        &mut self,
        pid: usize,
        body: &Statement,
        pc: &ProcCont,
        idx: usize,
    ) {
        let resume_at = pc.start + idx + 1;
        // §9.6.2, §21.2.1.7, §6.21: a NAMED body (`always begin : ab`, `forever
        // begin : it`) or an unnamed body that declares variables (`forever
        // begin uvm_phase phase; ... end`) opens a fresh block scope on every
        // iteration. Run blocking bodies as the `SeqBlock` statement so
        // `block_scope_enter`/`block_scope_exit` give each iteration a distinct
        // `scope_gen` (without which `sync_parent_frames_to_fork_children` cannot
        // distinguish the parent's next-iteration declaration from a parked fork
        // child's captured iteration variable).
        if let StatementKind::SeqBlock { name, stmts } = &body.kind
            && (name.is_some() || Self::stmts_declare_vars(stmts))
            && self.stmts_have_blocking(stmts)
        {
            let cont = self.forever_cont(pid, body, std::slice::from_ref(body), 0, 4, body);
            let contp = pc.pushed_frame(cont, resume_at);
            if self.forever_depth >= Self::FOREVER_RECURSION_LIMIT {
                self.event_queue.schedule(self.time, pid, contp);
                return;
            }
            self.forever_depth += 1;
            self.run_process_stmts(pid, &contp);
            self.forever_depth -= 1;
            return;
        }
        let body_stmts: &[Statement] = match &body.kind {
            StatementKind::SeqBlock { stmts, name: None } if !Self::stmts_declare_vars(stmts) => {
                stmts.as_slice()
            }
            _ => std::slice::from_ref(body),
        };
        for (i, s) in body_stmts.iter().enumerate() {
            if self.finished {
                return;
            }
            if let StatementKind::TimingControl {
                control,
                stmt: tbody,
            } = &s.kind
            {
                match control {
                    TimingControl::Delay(d) => {
                        let delay = self.eval_delay_ticks(d);
                        // `forever #(expr) sig=~sig;` variable-period clock:
                        // when `expr` evaluates to 0 at the very start of time 0
                        // its period signal (a real cont-assign like `assign
                        // xbOH = dTx*d0j;`) has not settled from the initial
                        // blocks yet — this clock process (a low pid) ran first.
                        // Toggling now drops a spurious t=0 edge and INVERTS the
                        // clock phase for the whole run. Restart the loop so
                        // `#(expr)` RE-EVALUATES after the time-0 active+NBA+
                        // settle; one-shot per pid so a genuine zero-period loop
                        // still spins. Only for the pure `#(expr) …` head (i==0)
                        // and a non-literal delay (literal `#0` untouched).
                        if i == 0
                            && delay == 0
                            && self.time == 0
                            && !matches!(d.kind, ExprKind::Number(_))
                            && self.t0_delay_deferred.insert(pid)
                        {
                            let restart = vec![Statement::new(
                                StatementKind::Forever {
                                    body: Box::new(body.clone()),
                                },
                                body.span,
                            )];
                            self.inactive_queue
                                .push((pid, pc.pushed(restart, resume_at)));
                            return;
                        }
                        let cont = self.forever_cont(pid, body, body_stmts, i, 0, tbody);
                        self.delay_pids.insert(pid, delay > 0);
                        if delay == 0 {
                            // `forever begin ... #0 ... end` — same §4.4.2.3
                            // Inactive-region parking as the run_process_stmts
                            // Delay handler above: resume only after this
                            // tick's NBA region (commercial consensus).
                            self.inactive_queue
                                .push((pid, pc.pushed_frame(cont, resume_at)));
                        } else {
                            self.event_queue.schedule(
                                self.time + delay,
                                pid,
                                pc.pushed_frame(cont, resume_at),
                            );
                        }
                        return;
                    }
                    TimingControl::Event(event) => {
                        let key = (pid, s.span.start as u32);
                        let is_star = matches!(event, EventControl::Star | EventControl::ParenStar);
                        let cached = (self.forever_sens_cache.get(&key).cloned())
                            .or_else(|| self.cached_vif_sens(key));
                        let (resolved, is_clk_ev) = match cached {
                            Some(c) => c,
                            None if self.event_needs_indexed_class_waiter(event)
                                || self.event_control_event_key(event).is_some() =>
                            {
                                (Vec::new(), false)
                            }
                            None => {
                                let sens = if is_star {
                                    self.star_sens_from_body(tbody)
                                } else {
                                    self.event_to_sens(event)
                                };
                                let is_clk_ev = self.is_clocking_event(event);
                                let resolved = self.resolve_sens_ids(&sens);
                                if !sens.is_empty() && resolved.len() == sens.len() {
                                    if !self.event_follows_handles(event) {
                                        self.exec_cache_pids.insert(pid);
                                        self.forever_sens_cache
                                            .insert(key, (resolved.clone(), is_clk_ev));
                                    } else {
                                        self.cache_vif_sens(key, event, &resolved, is_clk_ev);
                                    }
                                }
                                // A term naming no signal (`@(posedge clk or
                                // posedge h.rst)`, a class property) needs the
                                // general path, which arms it by value: a
                                // waiter on the resolved terms alone never
                                // saw it change (§9.4.2).
                                if sens.is_empty() || (!is_star && resolved.len() != sens.len()) {
                                    (Vec::new(), is_clk_ev)
                                } else {
                                    (resolved, is_clk_ev)
                                }
                            }
                        };
                        // §9.4.2.2: an inferred control with no inputs can
                        // never wake. Do not fall through to synchronous exec.
                        if is_star && resolved.is_empty() {
                            return;
                        }
                        if !resolved.is_empty() {
                            let cont = self.forever_cont(pid, body, body_stmts, i, 1, tbody);
                            {
                                let w = self.make_event_waiter_resolved(
                                    pid,
                                    resolved,
                                    pc.pushed_frame(cont, resume_at),
                                    is_clk_ev,
                                );
                                self.park_event_waiter(w);
                            }
                            return;
                        }
                        // §15.5: an event with no signal-table slot — a class
                        // event (`@ev` on `this`, `@(h.ev)`, a static class
                        // event) — parks through `run_process_stmts`, which
                        // knows those identities. Executed synchronously below
                        // it never waited, and the loop never saw the trigger.
                        let cont = self.forever_cont(pid, body, body_stmts, i, 2, s);
                        let contp = pc.pushed_frame(cont, resume_at);
                        if self.forever_depth >= Self::FOREVER_RECURSION_LIMIT {
                            self.event_queue.schedule(self.time, pid, contp);
                            return;
                        }
                        self.forever_depth += 1;
                        self.run_process_stmts(pid, &contp);
                        self.forever_depth -= 1;
                        return;
                    }
                }
            }
            // A non-TimingControl body statement that blocks (a `wait(...)`,
            // `repeat(N) @event`, `if/while` with an inner wait, or a blocking
            // method call) the top-level scan above can't suspend on. Route the
            // remainder of this iteration + a Forever continuation through
            // run_process_stmts so its waits suspend instead of spinning
            // synchronously. (Top-level `#delay`/`@event` — e.g. `always #5 clk`
            // clock generators — are handled above and never reach here.)
            if !matches!(&s.kind, StatementKind::TimingControl { .. })
                && (self.stmt_is_blocking(s) || Self::stmt_is_mailbox_get(s))
            {
                // A blocking task/function call on a NULL class-handle receiver
                // cannot suspend and is a runtime error in the reference
                // simulator (it dereferences `this` of null and aborts). The
                // helper has already emitted its diagnostic and terminated (the
                // whole run at top level, or just this forever process inside
                // deep library method code). Don't weave the loop through
                // recursion (which spins on each iteration) or let it fall to
                // the plain stall report.
                if !Self::stmt_is_mailbox_get(s) && self.blocking_call_on_null_receiver(s) {
                    return;
                }
                let cont = self.forever_cont(pid, body, body_stmts, i, 2, s);

                // The statement is only POTENTIALLY blocking: `wait (cond)` with
                // cond already true runs straight through, reaches the Forever
                // continuation, and lands back here — one recursion per loop
                // iteration. Unbounded, that overflows the Rust stack (an abort,
                // with no hint of which loop did it) instead of presenting as
                // what it is: a zero-delay livelock. Past a small depth, hand the
                // continuation to the scheduler as a delta at the current time.
                // The loop then spins through the event loop, where it is bounded,
                // and the stall detector can see it and name it.
                let contp = pc.pushed_frame(cont, resume_at);
                if self.forever_depth >= Self::FOREVER_RECURSION_LIMIT {
                    self.event_queue.schedule(self.time, pid, contp);
                    return;
                }
                self.forever_depth += 1;
                self.run_process_stmts(pid, &contp);
                self.forever_depth -= 1;
                return;
            }
            self.exec_statement(s);
            // §12.8, §9.6.2: a `break`, `continue`, `return` or `disable`
            // raised here ends the iteration before the suspension point
            // still ahead in the body. Run the rest of the iteration through
            // `run_process_stmts`, whose flag gates skip it and whose
            // `ForeverTail` consumes the flag. Going on to schedule that
            // suspension ran the statements after the jump, and a pending
            // `disable` was dropped at the next activation.
            if !self.finished
                && (self.break_flag || self.continue_flag || self.return_flag)
                && body_stmts[i + 1..].iter().any(|t| {
                    matches!(t.kind, StatementKind::TimingControl { .. })
                        || self.stmt_is_blocking(t)
                        || Self::stmt_is_mailbox_get(t)
                })
            {
                let null = Statement::new(StatementKind::Null, s.span);
                let cont = self.forever_cont(pid, body, body_stmts, i, 3, &null);
                let contp = pc.pushed_frame(cont, resume_at);
                if self.forever_depth >= Self::FOREVER_RECURSION_LIMIT {
                    if let Some(t) = self.disable_target.clone() {
                        self.pending_block_disable.insert(pid, t);
                    }
                    self.event_queue.schedule(self.time, pid, contp);
                    return;
                }
                self.forever_depth += 1;
                self.run_process_stmts(pid, &contp);
                self.forever_depth -= 1;
                return;
            }
        }
        // No delay/event in the forever body: the loop can never yield, so
        // running it is a zero-delay livelock (`always fb = ~fb;`). The old
        // code silently STOPPED after 10k iterations and let the sim continue
        // with whatever state the truncated loop left — silent wrongness.
        // Run up to the stall limit, then report with full attribution.
        let cap = if self.stall_limit > 0 {
            self.stall_limit
        } else {
            10_000
        };
        let mut safety: u64 = 0;
        let mut window_state = 0;
        let mut broke = false;
        while !self.finished {
            safety += 1;
            if safety >= cap && !self.fixpoint_window_progressed_u64(&mut safety, &mut window_state)
            {
                break;
            }
            if safety & LOOP_INTERRUPT_POLL_MASK == 0 && loop_stop_requested() {
                self.take_interrupt();
                break;
            }
            for s in body_stmts {
                self.exec_statement(s);
                // §12.7.2: `break` (and a `return` out of the enclosing
                // task/function, which sets the same flag) LEAVES the loop —
                // a timing-free `forever` with a break in it terminates and is
                // not a livelock. Ignoring the flag here ran the body to the
                // stall cap and then reported a false stall, killing the run
                // before the process could reach its own `$finish`.
                if self.break_flag {
                    broke = true;
                    break;
                }
                // §12.7.2 `continue` ends only THIS iteration.
                if self.continue_flag {
                    self.continue_flag = false;
                    break;
                }
            }
            if broke {
                break;
            }
        }
        if broke {
            // The loop is done; the statements AFTER it still have to run.
            self.break_flag = false;
            let rest = pc.resume_at(resume_at);
            if !rest.is_exhausted() {
                self.run_process_stmts(pid, &rest);
            }
            return;
        }
        if !self.finished && safety >= cap {
            eprintln!(
                "[xezim][error] simulation STALLED at time {} — a `forever`/`always` body with no timing control ran {} times.",
                self.time, safety
            );
            let id = self.stall_pid_identity(pid);
            eprintln!("{} — no `#delay`/`@event`/`wait` anywhere in its body", id);
            if let Some(src) = self.stall_pid_source(pid) {
                eprintln!("                 its source: {}", src);
            }
            eprintln!(
                "               Simulated time can never advance past this loop. Add a timing control,"
            );
            eprintln!("               or raise/disable the check with XEZIM_STALL_LIMIT=<n>.");
            self.abort_run();
        }
    }

    /// Resolve NBA target at schedule time to capture array indices/part-selects
    /// §10.4.2: the index/range expressions of a non-blocking assignment's
    /// TARGET are evaluated when the assignment is SCHEDULED, not when it is
    /// applied. An lvalue that `resolve_nba_target` cannot reduce to a signal id
    /// — any bit- or part-select — is stored as an expression and re-evaluated
    /// in the NBA region, by which time a `for` loop's variable is long gone:
    /// `for (int j…) q[j] <= …;` re-read `j` as 0/x and the write landed on the
    /// wrong bit or nowhere at all. Substituting the evaluated indices as
    /// literals freezes them at the correct moment, and also fixes the same
    /// staleness for a signal-valued index (`mem[addr] <= d;` where `addr`
    /// changes before the region runs).
    /// `$`'s value for an index whose base is `base`: the last valid index of
    /// that collection (§11.4.12). None when the base is not an indexable
    /// collection, in which case there is no bound to install.
    pub(super) fn dollar_bound_for_base(&mut self, base: &Expression) -> Option<i64> {
        // §7.10.1: an object's queue is stored under its handle, not the
        // source spelling (`list.contents`). Resolve that store before
        // looking up the last index, including for a class-handle formal.
        if let Some(n) = self.expr_assoc_name(base) {
            if self.has_dynamic_array(&n) {
                return Some(self.get_queue_size(&n) as i64 - 1);
            }
        }
        let n = match &base.kind {
            ExprKind::Ident(h) => Some(self.resolve_hier_name(h)),
            _ => self.flat_member_name(base).map(std::borrow::Cow::Owned),
        }?;
        if self.has_dynamic_array(&*n) {
            Some(self.get_queue_size(&n) as i64 - 1)
        } else {
            self.array_bounds_opt(&*n).map(|(_, hi, _)| hi)
        }
    }

    /// Does any INDEX or RANGE bound of this select chain mention `$`? Scans
    /// the whole chain, unlike `expr_contains_dollar`, which only looks at
    /// one index expression.
    pub(crate) fn select_mentions_dollar(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                Self::expr_contains_dollar(index) || Self::select_mentions_dollar(expr)
            }
            ExprKind::RangeSelect(bx_range_select3) => {let (expr, left, right) = (&bx_range_select3.expr, &bx_range_select3.left, &bx_range_select3.right);
                Self::expr_contains_dollar(left)
                    || Self::expr_contains_dollar(right)
                    || Self::select_mentions_dollar(expr)
            }
            ExprKind::Paren(i) => Self::select_mentions_dollar(i),
            ExprKind::MemberAccess(bx_member_access14) => { let expr = &bx_member_access14.expr; Self::select_mentions_dollar(expr) },
            // `$root.top.q[$].f`: a select inside the path.
            ExprKind::Ident(h) => h
                .path
                .iter()
                .flat_map(|seg| &seg.selects)
                .any(Self::expr_contains_dollar),
            _ => false,
        }
    }

    /// Rewrite every `$`-bearing index/range bound in an lvalue into a literal,
    /// each evaluated against ITS OWN base's bound. Returns a clone; only
    /// called when `select_mentions_dollar` says there is work to do.
    pub(super) fn resolve_dollar_in_lvalue(&mut self, e: &Expression) -> Expression {
        let lit = |v: i64, span| {
            Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(64),
                    signed: true,
                    base: NumberBase::Decimal,
                    value: v.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((v as u64, 0u64, 64u32))),
                })),
                span,
            )
        };
        match &e.kind {
            ExprKind::Index { expr, index } => {
                let base = self.resolve_dollar_in_lvalue(expr);
                if !Self::expr_contains_dollar(index) {
                    return Expression::new(
                        ExprKind::Index {
                            expr: Box::new(base),
                            index: index.clone(),
                        },
                        e.span,
                    );
                }
                // The bound belongs to the base being indexed here, which is
                // why this recurses rather than pushing one bound for the
                // whole tree: `mem[q[$]]` takes q's bound, not mem's.
                let idx = match self.dollar_bound_for_base(&base) {
                    Some(b) => {
                        self.dollar_bound.push(b);
                        let v = self.eval_expr(index).to_i64().unwrap_or(0);
                        self.dollar_bound.pop();
                        lit(v, index.span)
                    }
                    None => (**index).clone(),
                };
                Expression::new(
                    ExprKind::Index {
                        expr: Box::new(base),
                        index: Box::new(idx),
                    },
                    e.span,
                )
            }
            ExprKind::RangeSelect(bx_range_select4) => {let (expr, kind, left, right) = (&bx_range_select4.expr, &bx_range_select4.kind, &bx_range_select4.left, &bx_range_select4.right);
                let base = self.resolve_dollar_in_lvalue(expr);
                // A range's `$` refers to the base being sliced.
                let b = self.dollar_bound_for_base(&base);
                let mut ev = |x: &Expression| -> Box<Expression> {
                    if !Self::expr_contains_dollar(x) {
                        return Box::new(x.clone());
                    }
                    match b {
                        Some(bb) => {
                            self.dollar_bound.push(bb);
                            let v = self.eval_expr(x).to_i64().unwrap_or(0);
                            self.dollar_bound.pop();
                            Box::new(lit(v, x.span))
                        }
                        None => Box::new(x.clone()),
                    }
                };
                let l = ev(left);
                let r = ev(right);
                Expression::new(
                    ExprKind::RangeSelect(Box::new(RangeSelectData {
                        expr: Box::new(base),
                        kind: *kind,
                        left: l,
                        right: r,
                    })),
                    e.span,
                )
            }
            // §7.10.1/§11.4.12: the queue select may be the receiver of
            // a property write (`list.contents[$].flags = v`). The scan
            // above detects it; descend here too so the bound is installed
            // before the assignment paths evaluate the object handle.
            ExprKind::MemberAccess(bx_member_access15) => { let (expr, member) = (&bx_member_access15.expr, &bx_member_access15.member); Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    scoped: bx_member_access15.scoped,
                    expr: Box::new(self.resolve_dollar_in_lvalue(expr)),
                    member: member.clone(),
                })),
                e.span,
            ) },
            ExprKind::Paren(expr) => Expression::new(
                ExprKind::Paren(Box::new(self.resolve_dollar_in_lvalue(expr))),
                e.span,
            ),
            _ => e.clone(),
        }
    }

    /// Does this index expression mention `$` (§7.10), the last index of the
    /// collection it indexes? The index of a nested select binds its own `$`,
    /// so the walk takes only that select's base. Every kind is listed, so a
    /// new one has to decide.
    pub(super) fn expr_contains_dollar(e: &Expression) -> bool {
        let one = |x: &Expression| Self::expr_contains_dollar(x);
        let opt = |x: &Option<Box<Expression>>| x.as_deref().is_some_and(one);
        let any = |xs: &[Expression]| xs.iter().any(one);
        match &e.kind {
            ExprKind::Dollar => true,
            ExprKind::Index { expr, .. } => { one(expr) },
            ExprKind::RangeSelect(bx_range_select5) => { let expr = &bx_range_select5.expr; one(expr) },
            ExprKind::Paren(x) => { one(x) },
            ExprKind::Unary { operand: x, .. } => { one(x) },
            ExprKind::MemberAccess(bx_member_access16) => { let x = &bx_member_access16.expr; one(x) },
            ExprKind::Specialization(bx_specialization) => { let x = &bx_specialization.base; one(x) },
            ExprKind::Matches { expr: x, .. } => { one(x) },
            ExprKind::ShallowCopy { source: x } => { one(x) },
            ExprKind::TypedPattern { pattern: x, .. } => { one(x) },
            ExprKind::RandomizeWith(bx_randomize_with1) => { let x = &bx_randomize_with1.call; one(x) },
            ExprKind::SvaClocked(bx_sva_clocked) => { let x = &bx_sva_clocked.body; one(x) },
            ExprKind::Binary {
                left: a, right: b, ..
            }
            | ExprKind::Range(a, b)
            | ExprKind::WithClause { expr: a, filter: b }
            | ExprKind::AssignExpr {
                lvalue: a,
                rvalue: b,
            } => one(a) || one(b),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => one(condition) || one(then_expr) || one(else_expr),
            // Casts (`int'($)`, `$signed($)`) parse as calls.
            ExprKind::Call(bx_call8) => { let (func, args) = (&bx_call8.func, &bx_call8.args); one(func) || any(args) },
            ExprKind::SystemCall(bx_system_call1) => { let args = &bx_system_call1.args; any(args) },
            ExprKind::Concatenation(args) => { any(args) },
            ExprKind::Replication(bx_replication1) => { let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs); one(count) || any(exprs) },
            ExprKind::Inside(bx_inside) => { let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges); one(expr) || any(ranges) },
            ExprKind::StreamOp(bx_stream_op) => { let (slice_size, exprs) = (&bx_stream_op.slice_size, &bx_stream_op.exprs); opt(slice_size) || any(exprs) },
            ExprKind::NamedArg(bx_named_arg) => { let expr = &bx_named_arg.expr; opt(expr) },
            ExprKind::Tagged(bx_tagged) => { let inner = &bx_tagged.inner; opt(inner) },
            ExprKind::AssignmentPattern(items) => items.iter().any(|item| match item {
                AssignmentPatternItem::Ordered(x)
                | AssignmentPatternItem::Named(_, x)
                | AssignmentPatternItem::Typed(_, x)
                | AssignmentPatternItem::Default(x) => one(x),
                AssignmentPatternItem::Keyed(k, x) => one(k) || one(x),
            }),
            // A select in a hierarchical path segment binds its own `$`.
            ExprKind::Ident(_)
            | ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::TypeLiteral(_)
            | ExprKind::Null
            | ExprKind::This
            | ExprKind::Empty => false,
        }
    }

    /// §10.4.2 (#569): the root name of a member/element NBA target when it
    /// holds a live object handle, with the handle value, so the apply site
    /// writes THAT object. The root may be a frame local or formal, a
    /// property of `this`, or a module or block variable (#613): any
    /// class-typed name, read as the statement executes.
    pub(super) fn nba_root_frame(
        &self,
        lvalue: &Expression,
    ) -> Option<(String, Value, Option<String>)> {
        if !matches!(
            lvalue.kind,
            ExprKind::MemberAccess(_) | ExprKind::Index { .. } | ExprKind::RangeSelect(_)
        ) && !matches!(&lvalue.kind, ExprKind::Ident(h) if h.path.len() > 1)
        {
            return None;
        }
        let mut e = lvalue;
        loop {
            match &e.kind {
                ExprKind::Index { expr, .. } => { e = expr },
            ExprKind::RangeSelect(bx_range_select6) => { let expr = &bx_range_select6.expr; e = expr },
            ExprKind::MemberAccess(bx_member_access17) => { let expr = &bx_member_access17.expr; e = expr },
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let root = &h.path[0].name.name;
        // `this` is carried by `this_handle`.
        if root == "this" {
            return None;
        }
        // Only a class-typed root holds a handle: an integer local whose value
        // happens to index a live object is not one.
        let class = self.class_of_var(root)?;
        let handle = match self.local_stack.last().and_then(|f| f.get(root)) {
            Some(v) => v.to_u64()? as usize,
            None => self.eval_ident_handle(root)?,
        };
        if handle == 0 || !self.heap.get(handle).is_some_and(|o| o.is_some()) {
            return None;
        }
        Some((
            root.clone(),
            Value::from_u64(handle as u64, 64),
            Some(class),
        ))
    }

    /// §7.8.6 / §10.4: the rename the lvalue's ROOT bare name carried in the
    /// SCHEDULING frame, when it is a collection local or formal (`bagel` →
    /// `@bagel#7`). Indices are already frozen to literals by
    /// `freeze_lvalue_indices`, so the root is the only name the commit has to
    /// re-resolve.
    pub(super) fn nba_local_rename_for_lvalue(
        &self,
        lvalue: &Expression,
    ) -> Option<(String, String)> {
        let mut e = lvalue;
        loop {
            match &e.kind {
                ExprKind::Index { expr, .. } => { e = expr },
            ExprKind::RangeSelect(bx_range_select7) => { let expr = &bx_range_select7.expr; e = expr },
            ExprKind::MemberAccess(bx_member_access18) => { let expr = &bx_member_access18.expr; e = expr },
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.path.len() != 1 {
            return None;
        }
        let bare = h.path[0].name.name.as_str();
        let mapped = self.dyn_name_lookup_innermost(bare)?;
        if mapped == bare {
            return None;
        }
        Some((bare.to_string(), mapped.to_string()))
    }

    pub(super) fn freeze_lvalue_indices(&mut self, e: &Expression) -> Expression {
        let lit = |v: i64, span| {
            Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(64),
                    signed: true,
                    base: NumberBase::Decimal,
                    value: v.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((v as u64, 0u64, 64u32))),
                })),
                span,
            )
        };
        let xz_lit = |span| {
            Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(1),
                    signed: false,
                    base: NumberBase::Binary,
                    value: "x".to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((0u64, 1u64, 1u32))),
                })),
                span,
            )
        };
        // A STRING key (`aa["name"] <= v`, or a string variable) must not be
        // folded into a decimal literal — the associative key would change.
        // Same for wide (>64-bit) keys, which are string-keyed in disguise
        // (`pool#(string,…)`). Those indices keep their expression; §10.4.2
        // staleness only bites loop/temp variables, which are integral.
        let freezable = |sim: &mut Self, idx: &Expression| -> Option<Expression> {
            match &idx.kind {
                ExprKind::StringLiteral(_) | ExprKind::Dollar => return None,
                ExprKind::Ident(h) => {
                    let n = sim.resolve_hier_name(h);
                    if sim.string_signals.contains(&*n) {
                        return None;
                    }
                }
                _ => {}
            }
            let v = sim.eval_expr(idx);
            if v.is_real || v.width > 64 {
                return None;
            }
            // §10.4.2 + §11.5.1: an x/z bound evaluated in the NBA schedule
            // phase must freeze as x rather than keeping the mutable variable,
            // so overwriting the index variable afterward cannot retarget the
            // write during NBA apply.
            if v.has_xz() {
                return Some(xz_lit(idx.span));
            }
            v.to_i64().map(|n| lit(n, idx.span))
        };
        match &e.kind {
            ExprKind::Index { expr, index } => {
                let base = self.freeze_lvalue_indices(expr);
                if let Some(dt) = self.assoc_struct_key_type_for_expr(expr) {
                    let frozen_idx = self
                        .freeze_struct_key_expr(index, &dt)
                        .unwrap_or_else(|| Expression::new(ExprKind::AssignmentPattern(Vec::new()), index.span));
                    return Expression::new(
                        ExprKind::Index {
                            expr: Box::new(base),
                            index: Box::new(frozen_idx),
                        },
                        e.span,
                    );
                }
                // Same `$` bound the apply-time path installs, so a frozen
                // `q[$]` literal is the queue's last index and not u64::MAX.
                let qbound = if Self::expr_contains_dollar(index) {
                    self.dollar_bound_for_base(expr)
                } else {
                    None
                };
                if let Some(b) = qbound {
                    self.dollar_bound.push(b);
                }
                let frozen_idx = if Self::expr_contains_dollar(index) && qbound.is_none() {
                    None
                } else {
                    freezable(self, index)
                };
                if qbound.is_some() {
                    self.dollar_bound.pop();
                }
                Expression::new(
                    ExprKind::Index {
                        expr: Box::new(base),
                        index: Box::new(frozen_idx.unwrap_or_else(|| index.as_ref().clone())),
                    },
                    e.span,
                )
            }
            ExprKind::RangeSelect(bx_range_select8) => {let (expr, kind, left, right) = (&bx_range_select8.expr, &bx_range_select8.kind, &bx_range_select8.left, &bx_range_select8.right);
                let base = self.freeze_lvalue_indices(expr);
                let frozen_left = if Self::expr_contains_dollar(left) {
                    None
                } else {
                    freezable(self, left)
                };
                let frozen_right = if Self::expr_contains_dollar(right) {
                    None
                } else {
                    freezable(self, right)
                };
                Expression::new(
                    ExprKind::RangeSelect(Box::new(RangeSelectData {
                        expr: Box::new(base),
                        kind: *kind,
                        left: Box::new(frozen_left.unwrap_or_else(|| left.as_ref().clone())),
                        right: Box::new(frozen_right.unwrap_or_else(|| right.as_ref().clone())),
                    })),
                    e.span,
                )
            }
            // §10.4.2 [#1872 P1 item 8]: a CONCATENATION lvalue (`{a[i], b[j]}`)
            // must freeze every element's indices now, not at NBA-apply time —
            // the catch-all previously cloned the whole concat unfrozen, so a
            // loop variable incremented after scheduling retargeted the split
            // writes during the NBA region (`i=0;j=1; {a[i],b[j]} <= 8'hAB;`
            // then `i=2;j=3;` wrote a[2]/b[3] and left a[0]/b[1] = x).
            ExprKind::Concatenation(items) => Expression::new(
                ExprKind::Concatenation(
                    items.iter().map(|it| self.freeze_lvalue_indices(it)).collect(),
                ),
                e.span,
            ),
            // §10.4.2 [#1872 P1 item 8]: a parenthesized lvalue recurses into
            // the inner expression so its indices freeze too.
            ExprKind::Paren(inner) => Expression::new(
                ExprKind::Paren(Box::new(self.freeze_lvalue_indices(inner))),
                e.span,
            ),
            ExprKind::AssignmentPattern(items) => Expression::new(
                ExprKind::AssignmentPattern(
                    items.iter().map(|item| match item {
                        AssignmentPatternItem::Ordered(target) => {
                            AssignmentPatternItem::Ordered(self.freeze_lvalue_indices(target))
                        }
                        other => other.clone(),
                    }).collect(),
                ),
                e.span,
            ),
            // §10.4.2 [#1872 P1 item 8]: a path segment's `selects` are a rare
            // in-lvalue form (`.name[i]`), but the catch-all previously cloned
            // them unfrozen. Freeze each embedded index here too.
            ExprKind::Ident(h) => {
                if h.path.iter().all(|seg| seg.selects.is_empty()) {
                    e.clone()
                } else {
                    let mut nh = h.clone();
                    for seg in &mut nh.path {
                        seg.selects = seg
                            .selects
                            .iter()
                            .map(|s| freezable(self, s).unwrap_or_else(|| s.clone()))
                            .collect();
                    }
                    Expression::new(ExprKind::Ident(Box::new(*nh)), e.span)
                }
            }
            // its element index captured NOW too — the catch-all cloned the
            // lvalue unfrozen, so a loop-variable index was stale (or gone) by
            // the NBA region and every such write was silently dropped.
            ExprKind::MemberAccess(bx_member_access19) => { let (expr, member) = (&bx_member_access19.expr, &bx_member_access19.member); Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    scoped: bx_member_access19.scoped,
                    expr: Box::new(self.freeze_lvalue_indices(expr)),
                    member: member.clone(),
                })),
                e.span,
            ) },
            _ => e.clone(),
        }
    }

    /// True when an NBA's target is an ASSOCIATIVE-array element (module-level
    /// `aa[k]`, a class member `m[k]` / `obj.m[k]`, or a static collection).
    ///
    /// Those lvalues have no signal id, so the NBA rode the expression queue —
    /// where the value was first cut to `infer_lhs_width`, which knows nothing
    /// about an assoc element and answered 1. Every `aa[key] <= v` therefore
    /// committed the LOW BIT of v (sign-extended: 11 arrived as -1), while the
    /// blocking form stored v at its own width. The queue now skips the resize
    /// for these targets, restoring blocking/NBA parity.
    pub(super) fn nba_target_is_assoc_elem(&mut self, lvalue: &Expression) -> bool {
        let ExprKind::Index { expr: base, .. } = &lvalue.kind else {
            return false;
        };
        if self.expr_assoc_name(base).is_some() {
            return true;
        }
        if let ExprKind::Ident(h) = &base.kind {
            let n = self.resolve_hier_name(h);
            if self.is_associative_array(&n) {
                return true;
            }
        }
        false
    }

    /// LRM §25.8 — resolve `vif.member` (or `this.vif.member`) to the FLAT
    /// name of the bound interface signal, `"<iface_instance>.<member>"`.
    ///
    /// `resolve_nba_target` asks the same question but only ever returns a
    /// registered signal id, which is no use to a caller that needs the NAME
    /// — to look up the member's packed dimensions, say. The binding lives
    /// either in `local_iface_aliases` (a vif passed as a task formal) or in
    /// `virtual_iface_bindings` keyed by the current `this`; both lookups are
    /// the ones that arm already does.
    pub(super) fn vif_member_flat_name(&self, expr: &Expression) -> Option<String> {
        let ExprKind::MemberAccess(bx_member_access20) = &expr.kind else {
            return None;
        };let (base, member) = (&bx_member_access20.expr, &bx_member_access20.member);
        let prop = match &base.kind {
            ExprKind::Ident(hier) if hier.path.len() == 1 => hier.path[0].name.name.as_str(),
            ExprKind::MemberAccess(bx_member_access21) if matches!(&bx_member_access21.expr.kind, ExprKind::This) => { let (_inner, vprop) = (&bx_member_access21.expr, &bx_member_access21.member); vprop.name.as_str() },
            _ => return None,
        };
        if let Some(bound) = self
            .local_vif_frame()
            .and_then(|frame| frame.bindings.get(prop))
        {
            if bound.is_empty() {
                return None;
            }
            return Some(format!("{}.{}", bound, member.name));
        }
        if self.local_stack.last().is_some_and(|l| l.contains_key(prop)) {
            return None;
        }
        let this_h = self.this_stack.last().copied().flatten()?;
        let cls_name = self
            .heap
            .get(this_h)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.as_str())?;
        if self.class_vif_decl(cls_name, prop).is_none() {
            return None;
        }
        let (bound_name, _modport) = self
            .virtual_iface_bindings
            .get(&(this_h, prop.to_string()))?;
        Some(format!("{}.{}", bound_name, member.name))
    }

    /// §23.9: a local or instance property wins over a same-named module
    /// signal for selected writes, just as it does for whole-variable writes.
    pub(super) fn bare_selected_storage_shadows_signal(&self, h: &HierarchicalIdentifier) -> bool {
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return false;
        }
        let name = &h.path[0].name.name;
        self.local_stack
            .last()
            .is_some_and(|f| f.contains_key(name))
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|h| self.heap.get(h))
                .and_then(|o| o.as_ref())
                .is_some_and(|o| o.contains_prop(name))
    }

    /// §8.4: in a method, a target rooted at a property of `this` (`s.f <=
    /// v`, `v[1] <= x`) is the property, not a same-named module variable,
    /// so it has no signal id; the queued path commits it with `this`
    /// restored. A virtual-interface property keeps its own redirect.
    fn nba_root_is_this_prop(&self, h: &HierarchicalIdentifier) -> bool {
        let name = h.path[0].name.name.as_str();
        h.root.is_none()
            && self.this_prop_hides(name)
            && !self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|th| self.heap.get(th)?.as_ref().map(|i| i.class_name.to_string()))
                .is_some_and(|cn| self.class_vif_decl(&cn, name).is_some())
    }

    pub(super) fn resolve_nba_target(&mut self, lhs: &Expression) -> Option<usize> {
        match &lhs.kind {
            ExprKind::Ident(hier) => {
                if self.bare_selected_storage_shadows_signal(hier) {
                    return None;
                }
                if self.nba_root_is_this_prop(hier) {
                    return None;
                }
                let is_ambiguous_leaf =
                    hier.path.len() == 1 && !hier.path[0].name.name.contains('.');
                // Use cached signal ID if available
                if let Some(id) = hier.cached_signal_id.get() {
                    if !is_ambiguous_leaf {
                        return Some(id);
                    }
                }
                let name = self.resolve_hier_name(hier);
                // §10.4.2/§6.12.2: a MULTI-SEGMENT path rooted at a class
                // object (`h.prop`, `C::prop`) targets a heap property or
                // a static cell. When the resolver cannot bind the full
                // dotted name, its last-resort fallback returns the LEAF,
                // and a module-scope signal of that leaf name then
                // captured the NBA — the property never saw the write
                // (`hdl2.vec <= v` landed in a module `vec`). Divert only
                // that leaf-capture shape: a resolution that kept the full
                // name (a real flattened signal, a virtual-interface
                // rewrite) still takes the fast path below.
                if self.leaf_captures_property(hier) {
                    return None;
                }
                if let Some(&id) = self.signal_name_to_id.get(name.as_ref()) {
                    hier.cached_signal_id.set(Some(id));
                    return Some(id);
                }
                None
            }
            ExprKind::Index { expr, index } => {
                // §7.6 / §10.4.2: a fixed multidimensional leaf is a
                // stable signal too, including for intra-assignment delays.
                if matches!(expr.kind, ExprKind::Index { .. })
                    && Self::cond_expr_is_effect_free(lhs, false)
                {
                    let mut root = expr.as_ref();
                    while let ExprKind::Index { expr, .. } = &root.kind {
                        root = expr;
                    }
                    if let ExprKind::Ident(h) = &root.kind {
                        let name = self.resolve_hier_name(h);
                        if self.module.arrays_2d.contains_key(name.as_ref())
                            || self.module.arrays_nd.contains_key(name.as_ref())
                        {
                            let leaf = self.flat_member_name(lhs)?;
                            return self.signal_name_to_id.get(leaf.as_str()).copied();
                        }
                    }
                }
                let mut root = expr.as_ref();
                while let ExprKind::Index { expr, .. } = &root.kind {
                    root = expr;
                }
                if let ExprKind::Ident(h) = &root.kind
                    && (self.nba_root_is_this_prop(h) || self.leaf_captures_property(h))
                {
                    return None;
                }
                if let ExprKind::Ident(hier) = &expr.kind {
                    let name = self.resolve_hier_name(hier);
                    // A DYNAMIC array / QUEUE element carries a signal TWIN in
                    // `signal_name_to_id`, so the lookup below used to resolve
                    // it and the NBA took the fast path: `apply_nba_entry`
                    // wrote that id and marked IT dirty, but a comb reader of
                    // the COLLECTION does not depend on that id, so it was
                    // never re-evaluated. The value landed (a direct read
                    // returned it) while every reader silently served stale
                    // data --- and a later BLOCKING write did notify, which is
                    // what made it look intermittent.
                    //
                    // Returning None routes them through the queued-lvalue
                    // path, which commits via `assign_value` --- the same
                    // function blocking assignment uses, and the one
                    // ASSOCIATIVE arrays already take (they are not in
                    // `module.arrays`, which is why assoc was always correct).
                    // Static arrays keep the fast path: their element ids ARE
                    // what comb readers depend on.
                    if self.has_dynamic_array(&*name)
                        || self.has_queue_var(&*name)
                    {
                        return None;
                    }
                    if self.has_array_entry(&*name) {
                        // `$` here is the collection's last index (§11.4.12);
                        // without the bound it evaluates to u64::MAX and the
                        // element lookup misses, silently dropping the write.
                        let db = if Self::expr_contains_dollar(index) {
                            self.dollar_bound_for_base(expr)
                        } else {
                            None
                        };
                        if let Some(b) = db {
                            self.dollar_bound.push(b);
                        }
                        let idx = self.eval_expr(index).to_i64();
                        if db.is_some() {
                            self.dollar_bound.pop();
                        }
                        let idx = idx?;
                        // Reuse the name buffer across indexed writes and keep
                        // the same lookup for aliases and virtual element names.
                        let mut elem = self.hint_key_scratch.borrow_mut();
                        elem.clear();
                        elem.push_str(&name);
                        elem.push('[');
                        Self::push_i64(&mut elem, idx);
                        elem.push(']');
                        return self.signal_name_to_id.get(elem.as_str()).copied();
                    }
                }
                None
            }
            // LRM §25.8 — NBA write through a virtual-interface property:
            // `vif.member <= val` where `vif` is a class property declared
            // `virtual <iface_t>`. The NBA slow path (`nba_queue`) commits
            // via `assign_value` AFTER the process context is restored to the
            // event-loop caller, so `this_stack` is empty at apply time and
            // the binding lookup in `assign_value` always misses.
            //
            // Fix: resolve the binding NOW, while `this_stack` is still valid
            // (we are inside the process that owns the vif property). Convert
            // to a fast-path signal ID so the NBA commits to the right signal
            // without needing `this_stack` at apply time.
            ExprKind::MemberAccess(bx_member_access22) => {let (expr, member) = (&bx_member_access22.expr, &bx_member_access22.member);
                // `vif.member` and `this.vif.member` name the same property;
                // the latter parses as MemberAccess(This, vif) and must resolve
                // identically. Without the `this.` form a NONBLOCKING write
                // (`this.vif.addr <= …`, the usual shape in a constructor)
                // missed the redirect and landed on a phantom signal, so the
                // real interface member stayed x.
                let vif_prop_name: Option<&str> = match &expr.kind {
                    ExprKind::Ident(hier) if hier.path.len() == 1 => {
                        Some(hier.path[0].name.name.as_str())
                    }
                    ExprKind::MemberAccess(bx_member_access23) if matches!(&bx_member_access23.expr.kind, ExprKind::This) => { let (_inner, vprop) = (&bx_member_access23.expr, &bx_member_access23.member); Some(vprop.name.as_str()) },
                    _ => None,
                };
                if let Some(prop) = vif_prop_name {
                    {
                        // Check `local_vif_frame` first (formal/local vif shadows `this`).
                        if let Some(bound) = self
                            .local_vif_frame()
                            .and_then(|frame| frame.bindings.get(prop))
                            .cloned()
                        {
                            if bound.is_empty() {
                                return None;
                            }
                            let target = format!("{}.{}", bound, member.name);
                            return self.signal_name_to_id.get(target.as_str()).copied();
                        }
                        if self.local_stack.last().is_some_and(|l| l.contains_key(prop)) {
                            return None;
                        }
                        // Check `virtual_iface_bindings` via `this_stack`.
                        if let Some(Some(this_h)) = self.this_stack.last().copied() {
                            let cls_name = self
                                .heap
                                .get(this_h)
                                .and_then(|o| o.as_ref())
                                .map(|i| i.class_name.to_string());
                            let is_vif = cls_name
                                .as_ref()
                                .is_some_and(|cn| self.class_vif_decl(cn, prop).is_some());
                            if is_vif {
                                let bound = self
                                    .virtual_iface_bindings
                                    .get(&(this_h, prop.to_string()))
                                    .map(|(n, _)| n.clone());
                                if let Some(bound_name) = bound {
                                    let target = format!("{}.{}", bound_name, member.name);
                                    if let Some(&id) = self.signal_name_to_id.get(target.as_str()) {
                                        return Some(id);
                                    }
                                }
                            }
                        }
                    }
                }
                // A leaf of an unpacked struct (`storage[0].value`,
                // `field.r1[0].f.value`) is its own signal. Inside an
                // instance the table key carries the instance prefix
                // (`u.storage[0].value`); the bare flat name misses, and
                // the queued-lvalue path commits later with the scope hint
                // already popped, so the write never landed. Resolve it
                // now, while this block's hint is still installed.
                //
                // Not for an element of a dynamic array, queue or associative
                // array, whose readers watch the collection (see the Index arm
                // above), nor in a class method, where a property can hide a
                // module name.
                let mut root = expr.as_ref();
                loop {
                    match &root.kind {
                        ExprKind::Index { expr: e, .. } => root = e,
                        ExprKind::MemberAccess(__z) => root = &__z.expr,
                        _ => break,
                    }
                }
                let dynamic_root = match &root.kind {
                    ExprKind::Ident(h) => {
                        let name = self.resolve_hier_name(h).into_owned();
                        let scoped = self.hint_scoped(&name);
                        [Some(name), scoped].into_iter().flatten().any(|n| {
                            self.has_dynamic_array(&n)
                                || self.has_queue_var(&n)
                                || self.has_assoc_entry(&n)
                        })
                    }
                    _ => true,
                };
                let in_method = matches!(self.this_stack.last(), Some(Some(_)));
                if !dynamic_root
                    && !in_method
                    && let Some(flat) = self.flat_member_name(lhs)
                {
                    if let Some(&id) = self.signal_name_to_id.get(flat.as_str()) {
                        return Some(id);
                    }
                    if let Some(scoped) = self.hint_scoped(&flat) {
                        if let Some(&id) = self.signal_name_to_id.get(scoped.as_str()) {
                            return Some(id);
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// Queue an indexed write into a packed signal without retaining an AST
    /// lvalue for the commit phase. The selected index is sampled now, while
    /// the process locals are live, and subsequent writes to the same signal
    /// merge into the existing pending value in source order.
    pub(super) fn enqueue_context_nba(&mut self, entry: NbaEntry, delay: u64) {
        if delay == 0 {
            self.queue_slow_nba(entry);
        } else {
            let seq = self.nba_seq_counter;
            self.nba_seq_counter += 1;
            self.delayed_nba_map.insert(
                (self.time.saturating_add(delay), seq),
                DelayedNba::Partial(entry),
            );
        }
    }

    /// §4.6 b), §10.4.2: queue an update that commits through its lvalue. The
    /// updates scheduled after it go behind it, so they no longer merge into
    /// the ones already in `nba_fast`: in `v[i +: 4] <= a; v[i] <= 1;` the bit
    /// store can be compiled code and the slice store interpreted.
    pub(super) fn queue_slow_nba(&mut self, entry: NbaEntry) {
        // Native code may still hold updates scheduled before this one.
        self.drain_jit_nba_side_queue();
        let len = self.nba_fast.len();
        self.nba_fast_index.split_at(len);
        self.nba_queue_after.push(len as u32);
        self.nba_queue.push(entry);
    }

    /// The mask of an `nba_fast` entry that writes bit `bit` of signal `id`:
    /// `None`, which commits the whole value, for a one-bit signal.
    pub(super) fn nba_one_bit_mask(&self, id: usize, bit: usize) -> Option<Value> {
        let width = self.signal_widths[id];
        (width > 1)
            .then(|| super::bytecode_runtime::nba_range_mask(width, bit as i64, bit as i64))
    }

    pub(super) fn try_schedule_static_packed_nba(
        &mut self,
        lhs: &Expression,
        val: &Value,
        delay: u64,
    ) -> bool {
        let Some(name) = Self::lvalue_bare_root(lhs) else {
            return false;
        };
        if self
            .ref_alias_stack
            .last()
            .is_some_and(|m| m.contains_key(name))
            || self
                .ref_binding_stack
                .last()
                .is_some_and(|m| m.contains_key(name))
        {
            return false;
        }
        let key = self.packed_local_static_key(name);
        if key.is_none() && !self.hoisted_sub_static_names.contains(name) {
            return false;
        }
        let Some((root, _, steps, hops, two)) = self.frame_packed_target(lhs) else {
            return false;
        };
        let (width, slice) = self.packed_hops_eval(&hops, &steps);
        let Some((dst, src, len)) = slice else {
            return true;
        };
        let mut value = if val.is_real {
            Self::real_to_int(val.to_f64(), width)
        } else {
            val.resize_for_assign(width)
        };
        if two {
            value = value.to_two_state();
        }
        self.enqueue_context_nba(
            NbaEntry {
                value,
                resolved_id: None,
                slow: Some(Box::new(NbaSlow {
                    specialization: self.current_spec.clone(),
                    elements: None,
                    struct_pattern: None,
                    root_frame: None,
                    lhs: key.is_none().then(|| root.into_owned()),
                    static_key: key,
                    static_slice: Some((dst as u32, src as u32, len as u32)),
                    this_handle: None,
                    class_context: None,
                    local_rename: None,
                    virtual_iface: None,
                })),
            },
            delay,
        );
        true
    }

    pub(super) fn try_schedule_packed_index_nba(&mut self, lhs: &Expression, val: &Value) -> bool {
        let ExprKind::Index { expr: base, index } = &lhs.kind else {
            return false;
        };
        let ExprKind::Ident(hier) = &base.kind else {
            return false;
        };
        if hier.path.len() != 1 || !hier.path[0].selects.is_empty() {
            return false;
        }
        let leaf = hier.path[0].name.name.as_str();
        if self
            .local_stack
            .last()
            .is_some_and(|frame| frame.contains_key(leaf))
        {
            return false;
        }
        let name = self.resolve_hier_name(hier);
        if self.has_array_entry(&*name)
            || self.has_queue_var(&*name)
            || self.has_dynamic_array(&*name)
            || self.has_assoc_entry(&*name)
        {
            return false;
        }
        let Some(&id) = self.signal_name_to_id.get(name.as_ref()) else {
            return false;
        };
        // §4.6 b): behind a partial update already queued for the signal.
        // Decided before the index is evaluated, which the queued path does.
        if self.nba_behind_queued_partial(id) {
            return false;
        }
        let selected = self.eval_expr(index);
        if selected.has_xz() && !selected.is_real {
            return true;
        }
        let Some(label) = selected.to_i64() else {
            return true;
        };
        let elem_width = self
            .module
            .packed_signal_elem_widths
            .get(&*name)
            .copied()
            .unwrap_or(1);
        let Some(low) = self.packed_elem_lsb(&name, label, elem_width) else {
            return true;
        };
        if low.saturating_add(elem_width as usize) > self.signal_widths[id] as usize {
            return true;
        }
        let mut piece = val.resize_for_assign(elem_width);
        if self.signal_two_state.get(id).copied().unwrap_or(false) && piece.has_xz() {
            piece = piece.to_two_state();
        }
        if let Some(entry_index) = self.nba_slot(id) {
            self.nba_fast[entry_index]
                .value
                .copy_bits_from(low, &piece, 0, elem_width as usize);
            super::bytecode_runtime::nba_mask_union_range(
                &mut self.nba_fast[entry_index],
                self.signal_widths[id],
                low as i64,
                (low + elem_width as usize - 1) as i64,
            );
            return true;
        }
        let mut pending = self.signal_table[id].clone();
        pending.copy_bits_from(low, &piece, 0, elem_width as usize);
        // §10.4.2: NBA is the last assignment in the time step — always queue
        // (commit-time elision drops a no-op), carrying the bit-mask.
        let nba_mask = super::bytecode_runtime::nba_range_mask(
            self.signal_widths[id],
            low as i64,
            (low + elem_width as usize - 1) as i64,
        );
        self.nba_fast_index.insert(id, self.nba_fast.len());
        self.nba_fast.push(NbaFast {
            block_index: 0,
            signal_id: id,
            value: pending,
            mask: Some(nba_mask),
        });
        true
    }

    /// §4.6 b), §10.4.2: nonblocking updates to one variable commit in the
    /// order they were scheduled. `apply_nba` keeps that order between
    /// `nba_fast` and `nba_queue`; the interpreter's own updates of a signal
    /// also stay in one queue, where `supersede_clocking_drives` reads them in
    /// order. Returns whether a whole or element update of signal
    /// `id` must queue behind one already waiting in `nba_queue`; the queued
    /// update is applied to the value the variable holds when the window
    /// commits, so a blocking write to its other bits in the meantime
    /// survives.
    ///
    /// The signals the queued updates write are found here, when a signal
    /// update is about to take `nba_fast`, for the entries queued since the
    /// last look (`nba_queue_noted`): a window that queues only class
    /// properties or other storage never pays for the walk.
    pub(super) fn nba_behind_queued_partial(&mut self, id: usize) -> bool {
        if self.nba_queue.len() > self.nba_queue_noted {
            let queue = std::mem::take(&mut self.nba_queue);
            let mut ids = Vec::new();
            for entry in &queue[self.nba_queue_noted..] {
                // The signal walk evaluates the lvalue's indices, which the
                // queued entry froze to constants. Fast whole-signal entries
                // carry no lvalue.
                let (Some(slow), Some(lhs)) = (
                    entry.slow.as_ref(),
                    entry.slow.as_ref().and_then(|s| s.lhs.as_ref()),
                ) else {
                    continue;
                };
                if slow.static_key.is_some()
                    || !Self::cond_expr_is_effect_free(lhs, false)
                {
                    continue;
                }
                // The scheduling `this`, for a property naming a virtual
                // interface (see NbaEntry::this_handle).
                if let Some(h) = slow.this_handle {
                    self.this_stack.push(Some(h));
                }
                let previous_spec = std::mem::replace(&mut self.current_spec, slow.specialization.clone());
                if let Some(ref cls) = slow.class_context {
                    self.class_context_stack.push(Some(cls.clone()));
                }
                self.partial_nba_signal_ids(lhs, &mut ids);
                self.current_spec = previous_spec;
                if slow.class_context.is_some() {
                    self.class_context_stack.pop();
                }
                if slow.this_handle.is_some() {
                    self.this_stack.pop();
                }
            }
            self.nba_queue_noted = queue.len();
            self.nba_queue = queue;
            self.nba_queued_partial_ids.extend(ids);
        }
        !self.nba_queued_partial_ids.is_empty() && self.nba_queued_partial_ids.contains(&id)
    }

    /// The signal a clocking select drive writes (`net[0]`, `net[3:2]`).
    /// The target is read outside any method: a select issued from a class
    /// task names the bound net by its own name, which the method-scope
    /// lookup would read as a possible class property.
    pub(super) fn clocking_select_signal(&mut self, target: &Expression) -> Option<usize> {
        let mut ids = Vec::new();
        self.this_stack.push(None);
        self.partial_nba_signal_ids(target, &mut ids);
        self.this_stack.pop();
        ids.first().copied()
    }

    /// The signals a partial nonblocking lvalue writes: a concatenation
    /// contributes each element's, a select the signal of its base, anything
    /// else the signal [`Self::packed_nba_base_slice`] finds.
    fn partial_nba_signal_ids(&mut self, lhs: &Expression, out: &mut Vec<usize>) {
        match &lhs.kind {
            // A collapsed multi-segment identifier carrying selects
            // (`cia[0].bus_a.vld` in always/initial code) re-spells as an
            // Index/MemberAccess chain the arms below already walk.
            ExprKind::Ident(h) if h.path.iter().any(|s| !s.selects.is_empty()) => {
                let chain = Self::hier_select_chain(h, lhs.span);
                self.partial_nba_signal_ids(&chain, out);
            }
            ExprKind::Paren(inner) => self.partial_nba_signal_ids(inner, out),
            ExprKind::Concatenation(elements) => {
                for e in elements {
                    self.partial_nba_signal_ids(e, out);
                }
            }
            // The base is the signal itself (`v[3:0]`, `arr[1][3]`), or a
            // member or element of one (`q.addr[7:0]`, `m[2][1:0]`).
            ExprKind::Index { expr: base, .. } => {
                if let Some((id, ..)) = self.packed_nba_base_slice(base) {
                    out.push(id);
                } else {
                    self.partial_nba_signal_ids(base, out);
                }
             },
            ExprKind::RangeSelect(bx_range_select9) => {let base = &bx_range_select9.expr;
                if let Some((id, ..)) = self.packed_nba_base_slice(base) {
                    out.push(id);
                } else {
                    self.partial_nba_signal_ids(base, out);
                }
             }
            _ => {
                if let Some((id, ..)) = self.packed_nba_base_slice(lhs) {
                    out.push(id);
                }
            }
        }
    }

    /// The backing signal slice a partial-NBA lvalue selects within:
    /// `(signal_id, lsb, width)`.
    ///
    /// Mirrors the blocking member path (`packed_struct_member_slice` +
    /// `get_local_or_signal`): the flat member name's longest registered
    /// packed-struct base names the storage signal and the layout supplies
    /// the member's offset/width. A head bound to a virtual interface
    /// rewrites to the bound instance first (§25.9) so interface variables
    /// resolve as well. A base that is a signal itself (a vector, an
    /// unpacked-array element, an interface variable) resolves directly.
    /// Everything else — locals, class properties, statics, collections —
    /// declines.
    fn packed_nba_base_slice(&mut self, base: &Expression) -> Option<(usize, u32, u32)> {
        // Root guards: walk to the chain's root identifier.
        let mut root = base;
        loop {
            root = match &root.kind {
                ExprKind::Paren(i) => i,
                ExprKind::Index { expr, .. } => { expr },
            ExprKind::RangeSelect(bx_range_select10) => { let expr = &bx_range_select10.expr; expr },
            ExprKind::MemberAccess(bx_member_access24) => { let expr = &bx_member_access24.expr; expr },
                _ => break,
            };
        }
        let ExprKind::Ident(h) = &root.kind else {
            return None;
        };
        if h.path.len() == 1 && h.path[0].selects.is_empty() {
            let name = h.path[0].name.name.as_str();
            if self
                .local_stack
                .last()
                .is_some_and(|f| f.contains_key(name))
                || self
                    .ref_alias_stack
                    .last()
                    .is_some_and(|m| m.contains_key(name))
                || self
                    .ref_binding_stack
                    .last()
                    .is_some_and(|m| m.contains_key(name))
                || self.bare_selected_storage_shadows_signal(h)
            {
                return None;
            }
        }
        // In a method a RELATIVE receiver can name a class property; only an
        // absolute name ($root-anchored — e.g. a virtual-interface target
        // rebased upstream) or one rewritten through a vif binding (which
        // then names the bound instance's own variable) may take the signal
        // path.
        let in_method = matches!(self.this_stack.last(), Some(Some(_)));
        let mut flat = self.flat_member_name(base)?;
        // §25.5: a modport-qualified member path names the instance's own
        // variable — strip the modport segment so the layout walk below
        // lands on the real base.
        if !self.modport_names.is_empty()
            && let Some(stripped) = self.strip_modport_segments(&flat)
        {
            flat = stripped;
        }
        let mut slice = self.packed_nba_flat_slice(&flat);
        let mut rewritten = false;
        if slice.is_none() {
            if let Some((head, rest)) = flat.split_once('.') {
                if let Some(bound) = self.nba_vif_bound_instance(head) {
                    let cand = format!("{}.{}", bound, rest);
                    if let Some(s) = self.packed_nba_flat_slice(&cand) {
                        flat = cand;
                        slice = Some(s);
                        rewritten = true;
                    }
                }
            }
        }
        // An unpacked-array element (`arr[0].vld`, `arr30[i].vld`) keeps its
        // own per-element signal while the struct layout stays keyed by the
        // ARRAY's base name — resolve through the storage/steps walk.
        let mut arr_slice = None;
        if slice.is_none() && h.root.is_none() {
            if let Some((root, steps)) = self.packed_path_steps(base) {
                arr_slice = self.packed_path_slice(&root, &steps);
            }
        }
        if in_method && h.root.is_none() && !rewritten {
            return None;
        }
        let (base_name, member_ow) = if let Some((b, o, w)) = slice {
            (b, Some((o, w)))
        } else if let Some((storage, o, w)) = arr_slice {
            (storage, Some((o, w)))
        } else {
            // The base is a signal itself: a vector, an element of an
            // unpacked array (`arr[1]`), an interface variable (`ci.bus_a`).
            (flat, None)
        };
        let id = match self.signal_name_to_id.get(base_name.as_str()) {
            Some(&id) => id,
            None => self
                .hint_scoped(&base_name)
                .and_then(|s| self.signal_name_to_id.get(s.as_str()).copied())?,
        };
        if is_packed_id(id) {
            // Packed-arena cells keep the queued path (`queue_packed_nba`).
            return None;
        }
        let sig_w = self.signal_widths[id];
        let (off, w) = member_ow.unwrap_or((0, sig_w));
        if off.checked_add(w)? > sig_w {
            return None;
        }
        Some((id, off, w))
    }

    /// The longest registered packed-struct base of a flat member name, as
    /// `(base_name, bit_offset, width)` of the selected member within it —
    /// the same longest-base-first walk `packed_struct_member_slice` uses
    /// (a nested member is a flattened key of its own, so the split points
    /// are tried from the longest base down).
    fn packed_nba_flat_slice(&self, flat: &str) -> Option<(String, u32, u32)> {
        for (i, _) in flat.rmatch_indices('.') {
            let (b, prefix) = (&flat[..i], &flat[i + 1..]);
            let Some(layout) = self.module.packed_struct_fields.get(b) else {
                continue;
            };
            if let Some(&(_, o, w)) = layout.iter().find(|(k, _, _)| k.as_str() == prefix) {
                return Some((b.to_string(), o, w));
            }
        }
        None
    }

    /// §25.9: the interface instance a virtual-interface head is bound to —
    /// a task formal (`local_iface_aliases`) or a class property of the
    /// running method's `this` (`virtual_iface_bindings`).
    fn nba_vif_bound_instance(&self, head: &str) -> Option<String> {
        if let Some(bound) = self
            .local_vif_frame()
            .and_then(|frame| frame.bindings.get(head))
        {
            return (!bound.is_empty()).then(|| bound.clone());
        }
        if self.local_stack.last().is_some_and(|l| l.contains_key(head)) {
            return None;
        }
        if let Some(Some(this_h)) = self.this_stack.last().copied() {
            let cls_name = self
                .heap
                .get(this_h)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string());
            if cls_name
                .as_ref()
                .is_some_and(|cn| self.class_vif_decl(cn, head).is_some())
            {
                if let Some((bound, _)) =
                    self.virtual_iface_bindings.get(&(this_h, head.to_string()))
                {
                    return Some(bound.clone());
                }
            }
        }
        None
    }

    /// JIT Stage 4 Tier C Path C1: drain the side queue populated by
    /// JIT-generated NBA writes directly into `nba_fast`.  Called at
    /// the start of `apply_nba` BEFORE the per-window index clear —
    /// so we skip the `nba_fast_index.insert` work the regular bridge
    /// does (the index is about to be wiped anyway).
    ///
    /// No-op when `jit_nba_side_len == 0` (default path / no JIT).
    #[inline]
    pub(super) fn drain_jit_nba_side_queue(&mut self) {
        // Idle: the body below would return at once.
        if self.jit_nba_side_len == 0 {
            return;
        }
        self.drain_jit_nba_side_queue_slow()
    }

    #[inline(never)]
    fn drain_jit_nba_side_queue_slow(&mut self) {
        let n = self.jit_nba_side_len as usize;
        if n == 0 {
            return;
        }
        for i in 0..n {
            let entry = self.jit_nba_side_queue[i];
            let id = entry.signal_id as usize;
            let sig_w = self.signal_widths[id];
            let mut val = Value::from_u64(entry.val_bits, sig_w);
            val.is_signed = self.signal_signed[id];
            self.nba_fast.push(NbaFast {
                block_index: 0,
                signal_id: id,
                value: val,
             mask: None,
});
        }
        self.jit_nba_side_len = 0;
    }

    pub(super) fn apply_nba(&mut self) {
        if self.finished {
            return;
        }
        // Value-trace attribution: NBA commits run outside the scheduling
        // process, so current_pid is stale here -- stamp the phase so the
        // drain prints "nba" instead of a misleading process origin.
        let __vt_prev_phase = self.edge_dispatch_phase;
        self.edge_dispatch_phase = "nba";
        self.apply_nba_inner();
        self.edge_dispatch_phase = __vt_prev_phase;
    }

    pub(super) fn apply_nba_inner(&mut self) {
        // Packed-arena NBAs (issue #147): commit queued cell writes in the
        // NBA region. Mirrors the old immediate write's observable effects
        // (set_raw + table_modified) — packed cells have no signal slot, so
        // no dirty/edge bookkeeping applies.
        if !self.packed_nba.is_empty() {
            let entries = std::mem::take(&mut self.packed_nba);
            self.packed_nba_index.clear();
            for (eid, v, x) in &entries {
                self.packed_store(*eid, *v, *x);
            }
            let mut reuse = entries;
            reuse.clear();
            self.packed_nba = reuse;
        }
        if !self.packed_wide_nba.is_empty() {
            let entries = std::mem::take(&mut self.packed_wide_nba);
            self.packed_wide_nba_index.clear();
            for (eid, val) in &entries {
                self.packed_store_value(*eid, val);
            }
            let mut reuse = entries;
            reuse.clear();
            self.packed_wide_nba = reuse;
        }

        // §4.9.4: commit matured future-time NBAs first — they were scheduled
        // in an earlier slot, so they precede this slot's freshly queued NBAs.
        // §4.6/§10.4.2: nonblocking updates to one variable commit in the
        // order they were scheduled (#1872 P1 item 6). The single unified map
        // `delayed_nba_map`, keyed by `(due_time, seq)`, holds whole writes
        // and partial/context writes TOGETHER — so entries due at/before the
        // current time form a SORTED PREFIX, and draining them in map order
        // is exactly the merged schedule order. Splitting the still-future
        // suffix off in one O(log M) step replaces the old per-queue linear
        // scan + by-stamp merge of two disjoint `Vec`s (#1872 P2 item 2).
        // (Without this, a partial scheduled FIRST and a whole scheduled
        // AFTER it matured from disjoint vectors and had to be re-merged —
        // `a[0] <= #8 1; a <= #4 0;` would commit `a=1` instead of `a=0`.)
        if !self.delayed_nba_map.is_empty() {
            let now = self.time;
            // Take every entry due at or before `now` off the front, in key
            // order, before committing any: the queue holds only the
            // strictly-later ones while they commit. Popping allocates
            // nothing when one update matures (the usual case).
            let first = self.delayed_nba_map.pop_due(now);
            let mut rest = Vec::new();
            if first.is_some() {
                while let Some(payload) = self.delayed_nba_map.pop_due(now) {
                    rest.push(payload);
                }
            }
            for payload in first.into_iter().chain(rest) {
                match payload {
                    DelayedNba::Whole { id, mut val } => {
                        val.is_signed = self.signal_signed[id];
                        // §23.3.3: before the compare (see `note_port_store`).
                        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id)
                        {
                            self.note_port_store(id, 0, &val, None);
                        }
                        if self.signal_table[id] != val {
                            // A narrow integral value with nothing forced,
                            // x-watched or traced: the same write without
                            // the general macro's checks.
                            match val.inline_planes() {
                                Some((nv, nx))
                                    if !val.is_real
                                        && self.forced_signals.is_empty()
                                        && !self.warn_x
                                        && self.value_trace_ids.is_none() =>
                                {
                                    self.write_sig_changed_inline(id, val, nv, nx)
                                }
                                _ => write_sig!(self, id, val),
                            }
                            self.mark_dirty_id(id);
                            self.table_modified = true;
                            // Clocks-only fast-path bookkeeping
                            // (#1872 P1 item 7): a matured delayed NBA
                            // writing a non-clock edge signal must set the
                            // same flag the per-slot commit sets.
                            if self
                                .is_edge_signal_non_clock
                                .get(id)
                                .copied()
                                .unwrap_or(false)
                            {
                                self.nba_touched_edge_non_clock = true;
                            }
                        }
                    }
                    DelayedNba::Partial(entry) => self.drain_nba_entry(entry),
                }
            }
        }
        // JIT Stage 4 Path C1: drain any JIT-emitted inline NBA writes
        // into nba_fast BEFORE clearing the per-window index, so
        // partial-bit follow-ups (NbaAssignRange) see them.
        self.drain_jit_nba_side_queue();
        // Reset the per-window partial-NBA index.
        self.nba_fast_index.clear();
        if !self.nba_queued_partial_ids.is_empty() {
            self.nba_queued_partial_ids.clear();
        }
        self.nba_queue_noted = 0;
        let mut nba = std::mem::take(&mut self.nba_fast);

        if self.nba_own_ranges.is_empty() {
            let mut fast = nba.drain(..);
            if !self.nba_queue.is_empty() {
                self.apply_slow_nbas(&mut fast);
            }
            for entry in fast {
                self.apply_nba_entry(entry);
            }
        } else {
            self.apply_owned_nba(&mut nba);
        }
        self.nba_fast = nba;
        // §15.5.2 deferred `->>` triggers fire with the NBA flush.
        if !self.pending_nba_triggers.is_empty() {
            let evs = std::mem::take(&mut self.pending_nba_triggers);
            for ev in evs {
                if let Some(canon) = ev.strip_prefix('\x05') {
                    self.fire_canon_event(canon);
                } else {
                    self.fire_named_event(&ev);
                }
            }
        }
        if !self.pending_nba_instance_triggers.is_empty() {
            let ievs = std::mem::take(&mut self.pending_nba_instance_triggers);
            for key in ievs {
                self.fire_instance_event(key);
            }
        }
    }

    /// Commit `nba` with each entry a gateable block queued attributed to
    /// that block (`arm_own_block`), so its own NBAs leave it asleep
    /// (§4.9.4, `arm_edge_writers!`), and the entries of `nba_queue` among
    /// them in schedule order, as `apply_slow_nbas` does (§4.6 b), §10.4.2).
    #[inline(never)]
    fn apply_owned_nba(&mut self, nba: &mut Vec<NbaFast>) {
        let mut ranges = std::mem::take(&mut self.nba_own_ranges);
        let mut taint = std::mem::take(&mut self.nba_own_taint);
        ranges.sort_unstable();
        taint.sort_unstable();
        let queue = std::mem::take(&mut self.nba_queue);
        let after = std::mem::take(&mut self.nba_queue_after);
        debug_assert_eq!(queue.len(), after.len());
        let mut slow = queue.into_iter().zip(after).peekable();
        let (mut r, mut t) = (0usize, 0usize);
        for (i, entry) in nba.drain(..).enumerate() {
            let i = i as u32;
            // The entries of `nba_queue` scheduled before this one.
            while let Some(&(_, after)) = slow.peek()
                && after <= i
            {
                let (queued, _) = slow.next().expect("peeked");
                self.arm_own_block = u32::MAX;
                self.drain_nba_entry(queued);
            }
            while r < ranges.len() && ranges[r].1 <= i {
                r += 1;
            }
            while t < taint.len() && taint[t] < i {
                t += 1;
            }
            let tainted = t < taint.len() && taint[t] == i;
            self.arm_own_block = if !tainted && r < ranges.len() && ranges[r].0 <= i {
                ranges[r].2
            } else {
                u32::MAX
            };
            self.apply_nba_entry(entry);
        }
        self.arm_own_block = u32::MAX;
        for (queued, _) in slow {
            self.drain_nba_entry(queued);
        }
        ranges.clear();
        taint.clear();
        self.nba_own_ranges = ranges;
        self.nba_own_taint = taint;
    }

    /// §4.6 b), §10.4.2: commit `nba_queue`, each entry after the entries of
    /// `nba_fast` that were scheduled before it. What `fast` still holds then
    /// was scheduled after the last one.
    #[inline(never)]
    fn apply_slow_nbas(&mut self, fast: &mut std::vec::Drain<'_, NbaFast>) {
        // By value, so each entry's lvalue and value move into the commit.
        let queue = std::mem::take(&mut self.nba_queue);
        let after = std::mem::take(&mut self.nba_queue_after);
        debug_assert_eq!(queue.len(), after.len());
        let mut done = 0;
        for (entry, after) in queue.into_iter().zip(after) {
            for f in fast.by_ref().take((after - done) as usize) {
                self.apply_nba_entry(f);
            }
            done = after;
            self.drain_nba_entry(entry);
        }
    }

    /// Apply a single queued NBA commit. Extracted from the `nba_queue` drain
    /// so the matured-future-time path (§4.9.4) can interleave closed whole
    /// writes and context-captured partials in schedule order (#1872 P1
    /// item 6) instead of committing whole-drains first.
    fn drain_nba_entry(&mut self, entry: NbaEntry) {
        // Whole-signal fast NBA: commit directly, no AST/context work.
        if entry.slow.is_none() {
            if let Some(id) = entry.resolved_id {
                self.apply_queued_whole_nba(id, entry.value);
            }
            return;
        }
        let slow = entry.slow.unwrap();
        // A `static` subroutine local commits to the key captured when the
        // NBA was SCHEDULED; re-resolving here would consult whichever call
        // frame is current in the NBA region (see NbaEntry::static_key).
        if let Some(key) = slow.static_key {
            if let Some((dst, src, len)) = slow.static_slice {
                if let Some(stored) = self.static_local_vars.get_mut(&key) {
                    stored.copy_bits_from(
                        dst as usize,
                        &entry.value,
                        src as usize,
                        len as usize,
                    );
                }
            } else {
                self.static_local_vars.insert(key, entry.value);
            }
            return;
        }
        if let Some(lhs) = slow.lhs {
            // Re-establish the scheduling context so a class-property
            // target resolves (see NbaEntry::this_handle), and the
            // object the target's root NAMED when it was scheduled
            // (see NbaEntry::root_frame).
            if let Some(h) = slow.this_handle {
                self.this_stack.push(Some(h));
            }
            let previous_spec = std::mem::replace(&mut self.current_spec, slow.specialization);
            if let Some(ref cls) = slow.class_context {
                self.class_context_stack.push(Some(cls.clone()));
            }
            // The frame declares the root's class (its declared one, else
            // the object's own), so a member write resolves without
            // whichever call frame the event loop still holds (#613).
            let pushed_root = if let Some((name, val, declared)) = slow.root_frame {
                let class = declared.or_else(|| {
                    val.to_u64()
                        .and_then(|h| self.heap.get(h as usize))
                        .and_then(|o| o.as_ref())
                        .map(|o| o.class_name.to_string())
                });
                let mut frame: HashMap<String, Value> = HashMap::default();
                let mut types = self.take_pooled_types();
                if let Some(c) = class {
                    types.0.insert(name.clone(), c);
                }
                frame.insert(name, val);
                self.push_local_frame_typed(frame, types);
                true
            } else {
                false
            };
            // §7.8.6 / §10.4: a collection local's storage rename, so
            // `bagel[32][15:8] <= v` in a task commits to the task's own
            // associative table rather than resolving to nothing (write
            // dropped) or to a same-named module variable.
            let pushed_dyn = if let Some((bare, mapped)) = slow.local_rename.clone() {
                self.local_dyn.push(vec![(bare, mapped)]);
                true
            } else {
                false
            };
            let value = if let Some((dst, src, len)) = slow.static_slice {
                let mut stored = self.eval_expr(&lhs);
                stored.copy_bits_from(dst as usize, &entry.value, src as usize, len as usize);
                stored
            } else {
                entry.value
            };
            if let Some(bound) = slow.virtual_iface {
                let rhs = Self::bound_iface_expr(bound.as_deref(), lhs.span);
                let stmt = Statement::new(
                    StatementKind::BlockingAssign {
                        lvalue: lhs.clone(),
                        rvalue: rhs.clone(),
                    },
                    lhs.span,
                );
                self.exec_stmt_blocking_assign(&stmt, &lhs, &rhs);
            } else if let Some(captured) = slow.struct_pattern {
                let (rhs, release) = *captured;
                let stmt = Statement::new(StatementKind::BlockingAssign {
                    lvalue: lhs.clone(), rvalue: rhs.clone(),
                }, lhs.span);
                self.exec_stmt_blocking_assign(&stmt, &lhs, &rhs);
                if let Some(release) = release {
                    self.exec_statement(&release);
                }
            } else if let Some(elements) = slow.elements {
                let rhs = self.saved_array_pattern(elements, lhs.span);
                let stmt = Statement::new(StatementKind::BlockingAssign {
                    lvalue: lhs.clone(), rvalue: rhs.clone(),
                }, lhs.span);
                self.exec_stmt_blocking_assign(&stmt, &lhs, &rhs);
            } else {
                self.assign_value(&lhs, &value);
            }
            if pushed_dyn {
                self.local_dyn.pop();
            }
            if pushed_root {
                self.pop_local_frame();
            }
            self.current_spec = previous_spec;
            if slow.class_context.is_some() {
                self.class_context_stack.pop();
            }
            if slow.this_handle.is_some() {
                self.this_stack.pop();
            }
        } else if let Some(id) = entry.resolved_id {
            self.apply_queued_whole_nba(id, entry.value);
        }
    }

    /// §6.11.2: `v` as 2-state signal `id` holds it, its x and z bits 0;
    /// `v` itself for any other signal.
    #[inline]
    pub(super) fn two_state_fit(&self, id: usize, v: Value) -> Value {
        if v.has_xz() && self.signal_two_state.get(id).copied().unwrap_or(false) {
            v.to_two_state()
        } else {
            v
        }
    }

    /// §10.7 implicit-conversion fit: coerce `val` to the type of signal `id`
    /// (real target, 2-state X/Z drop, sign/X-Z-aware width padding, signedness)
    /// exactly as an assignment / continuous-assign RHS is converted to its LHS.
    /// The single chokepoint used by every commit path so blocking, nonblocking
    /// and continuous assignments agree byte-for-byte.
    #[inline]
    pub(super) fn fit_value_to_signal(&self, id: usize, val: &Value) -> Value {
        let width = self.signal_widths[id];
        if self.signal_real[id] {
            let mut r = if !self.shortreal_signals.is_empty() && self.shortreal_signals.contains(&id)
            {
                Value::from_f64(val.to_f64() as f32 as f64)
            } else if val.is_real {
                val.clone()
            } else {
                Value::from_f64(val.to_f64())
            };
            // Match the destination's stored signedness so an unchanged real
            // write elides (a mismatched is_signed made the value compare
            // unequal and emitted a spurious duplicate VCD record).
            r.is_signed = self.signal_signed[id];
            return r;
        }
        if width == 0 {
            // Untracked class-handle var — never truncate to nothing.
            return val.clone();
        }
        // §6.16: a string has no declared length; the table width is only a
        // placeholder. Resizing to it truncates from the TOP, which for a
        // packed string means losing the FRONT of the text.
        if self.signal_is_string.get(id).copied().unwrap_or(false) && !val.is_real {
            return val.clone();
        }
        // So does a `string` member cell of an unpacked struct.
        if width == super::string_members::STRING_CELL_WIDTH
            && val.width > width
            && self
                .id_to_name
                .get(id)
                .is_some_and(|n| self.member_text_overflows(n, width, val))
        {
            return val.clone();
        }
        let mut v = if val.is_real {
            Self::real_to_int(val.to_f64(), width)
        } else {
            val.resize_for_assign(width)
        };
        if self.signal_two_state.get(id).copied().unwrap_or(false) {
            v = v.to_two_state();
        }
        v.is_signed = self.signal_signed[id];
        v
    }

    #[inline]
    /// Queue an NBA into a packed-arena cell: §10.4.2 last-write-wins against
    /// the pending entry first, then eval-time elision against the cell.
    /// O(1) via `packed_nba_index` instead of a linear scan (#1872 P2 item 3).
    pub(super) fn queue_packed_nba(&mut self, eid: usize, v: u64, x: u64) {
        if let Some(&pos) = self.packed_nba_index.get(&eid) {
            let e = &mut self.packed_nba[pos as usize];
            debug_assert_eq!(e.0, eid, "packed_nba_index points at the wrong cell");
            e.1 = v;
            e.2 = x;
        } else {
            let (cv, cx, _) = self.packed.raw(eid);
            if cv != v || cx != x {
                self.packed_nba_index.insert(eid, self.packed_nba.len() as u32);
                self.packed_nba.push((eid, v, x));
            } else {
                self.prof_nba_elided += 1;
            }
        }
    }

    /// Queue a wide (`> 64`-bit) NBA into a packed-arena cell. O(1) via
    /// `packed_wide_nba_index` (#1872 P2 item 3).
    pub(super) fn queue_packed_wide_nba(&mut self, eid: usize, val: Value) {
        if let Some(&pos) = self.packed_wide_nba_index.get(&eid) {
            self.packed_wide_nba[pos as usize].1 = val;
        } else if self.packed.read(eid) != val {
            self.packed_wide_nba_index
                .insert(eid, self.packed_wide_nba.len() as u32);
            self.packed_wide_nba.push((eid, val));
        } else {
            self.prof_nba_elided += 1;
        }
    }

    /// A whole-signal update queued behind a partial one
    /// (`nba_behind_queued_partial`). Out of line, so the `nba_fast` commit
    /// loop keeps `apply_nba_entry` inlined.
    #[cold]
    #[inline(never)]
    fn apply_queued_whole_nba(&mut self, id: usize, value: Value) {
        self.apply_nba_entry(NbaFast {
            block_index: 0,
            signal_id: id,
            value,
         mask: None,
});
    }

    /// §10.4.2. Only a known 1 in the mask selects the scheduled value.
    /// Merge both planes against the live word, including on X/Z writes.
    #[inline]
    fn merge_nba_mask(live: &mut Value, val: &Value, mask: &Value) {
        let bits = live.width.min(val.width).min(mask.width) as usize;
        if bits == 0 {
            return;
        }
        if bits <= 64
            && let (Some((lv, lx)), Some((v, x)), Some((m, mx))) =
                (live.inline_bits(), val.inline_bits(), mask.inline_bits())
        {
            let select = m & !mx & (u64::MAX >> (64 - bits));
            live.set_inline_bits(lv ^ ((lv ^ v) & select), lx ^ ((lx ^ x) & select));
            return;
        }
        Self::merge_wide_nba_mask(live, val, mask, bits);
    }

    #[inline(never)]
    fn merge_wide_nba_mask(live: &mut Value, val: &Value, mask: &Value, bits: usize) {
        for pos in (0..bits).step_by(64) {
            let n = (bits - pos).min(64);
            let (m, mx) = mask.slice_bits_swar(pos, n);
            let select = m & !mx;
            if select == 0 {
                continue;
            }
            let (v, x) = val.slice_bits_swar(pos, n);
            let (lv, lx) = live.slice_bits_swar(pos, n);
            live.splice_bits64(pos, lv ^ ((lv ^ v) & select), lx ^ ((lx ^ x) & select), n);
        }
    }

    #[inline(always)]
    pub(super) fn apply_nba_entry(&mut self, entry: NbaFast) {
        // Defensive landing for a packed-arena id: the per-signal table
        // indexing below cannot take one (it would index far out of bounds).
        if is_packed_id(entry.signal_id) {
            self.packed_store_value(entry.signal_id, &entry.value);
            return;
        }
        let id = entry.signal_id;
        // A whole-variable write of a narrow value already at the signal's
        // width, with nothing forced, x-watched or value-traced: the common
        // `q <= d` commit. It is exactly the path below for that case: the
        // value moves into place with the signal's signedness (no fitting:
        // not real, string, fill, or a two-state target taking x), an
        // unchanged value is dropped, and a change does `write_sig!`'s
        // bookkeeping in the same order, minus the branches that cannot
        // apply (shortreal rounding, the force lookups, the `--warn-x` and
        // value-trace checks, the second compare and the wide-value
        // repack of the inline mirror).
        if entry.mask.is_none()
            && self.forced_signals.is_empty()
            && !self.warn_x
            && self.value_trace_ids.is_none()
        {
            let width = self.signal_widths[id];
            let v = &entry.value;
            if let Some((nv, nx)) = v.inline_planes()
                && width != 0
                && v.width == width
                && !v.is_fill
                && !v.is_real
                && !self.signal_real[id]
                && !self.signal_is_string.get(id).copied().unwrap_or(false)
                && !(nx != 0 && self.signal_two_state.get(id).copied().unwrap_or(false))
            {
                let mut val = entry.value;
                val.is_signed = self.signal_signed[id];
                if self.signal_table[id] == val {
                    return;
                }
                if !self.dirty_signals[id] {
                    self.dirty_signals[id] = true;
                    self.dirty_list.push(id);
                }
                self.dirty_any = true;
                self.write_sig_changed_inline(id, val, nv, nx);
                self.table_modified = true;
                if self
                    .is_edge_signal_non_clock
                    .get(id)
                    .copied()
                    .unwrap_or(false)
                {
                    self.nba_touched_edge_non_clock = true;
                }
                return;
            }
        }
        let signed = self.signal_signed[id];
        // §10.7: fit the queued value to the destination type (real / 2-state /
        // width / signedness). A bare `resize` here dropped real conversions
        // (integer bits reinterpreted as a double) and left X/Z in 2-state nets.
        // A value already at the signal's width (the usual `q <= d`) is
        // MOVED into place instead of cloned through the fitting path: for
        // a wide value that clone was a fresh allocation per non-blocking
        // assignment per edge. The move is exact — a resize to the same
        // width copies the bits unchanged — and the shapes the fitting
        // path converts (fills, reals, strings, two-state targets with x/z)
        // are excluded.
        let width = self.signal_widths[id];
        let v = &entry.value;
        let mut val = if width != 0
            && v.width == width
            && !v.is_fill
            && !v.is_real
            && !self.signal_real[id]
            && !self.signal_is_string.get(id).copied().unwrap_or(false)
            && !(self.signal_two_state.get(id).copied().unwrap_or(false) && v.has_xz())
        {
            entry.value
        } else {
            self.fit_value_to_signal(id, v)
        };
        if val.is_signed != signed {
            val.is_signed = signed;
        }
        // §23.3.3: before the merge and the compare (see `note_port_store`).
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            self.note_port_store(id, 0, &val, entry.mask.as_ref());
        }
        // §10.4.2: a PARTIAL NBA (bit / range select) commits only its
        // masked bits, merged against the LIVE vector at commit time. The
        // snapshot carried the pre-edge value, so committing it wholesale
        // wiped a same-region blocking write to the vector's other bits
        // (`v[0] <= 1; v[7:4] = 4'hF;` left `v=01` instead of `v=f1`) and
        // let concurrent partial NBAs from separate partitions overwrite
        // each other (#1872 P1 item 5).
        if let Some(mask) = entry.mask {
            let live = &self.signal_table[id];
            let mut merged = live.clone();
            Self::merge_nba_mask(&mut merged, &val, &mask);
            merged.is_signed = signed;
            val = merged;
        }
        if self.signal_table[id] != val {
            if !self.dirty_signals[id] {
                self.dirty_signals[id] = true;
                self.dirty_list.push(id);
            }
            self.dirty_any = true;
            write_sig!(self, id, val);
            self.table_modified = true;
            // Clocks-only fast-path bookkeeping: a real (non-no-op) NBA
            // write to a non-clock edge signal is the case we must catch —
            // missing it would let check_edges_clocks_only skip a posedge
            // that should have fired.  The lookup is a single bool load.
            if self
                .is_edge_signal_non_clock
                .get(id)
                .copied()
                .unwrap_or(false)
            {
                self.nba_touched_edge_non_clock = true;
            }
        }
    }

    /// `write_sig!(self, id, val)` for a value that differs from the stored
    /// one and holds inline planes `(nv, nx)`, is not real and already
    /// carries the signal's signedness, while nothing is forced, x-watched
    /// (`--warn-x`) or value-traced (the caller checks all of these). The
    /// macro's remaining steps, in its order: the x-plane byte and inline
    /// mirror, the armed clocked readers, the store, `write_sig_done!`.
    #[inline(always)]
    fn write_sig_changed_inline(&mut self, id: usize, val: Value, nv: u64, nx: u64) {
        if id < self.signal_has_xz.len() {
            self.signal_has_xz[id] = u8::from(nx != 0);
        }
        if id < self.signal_inline_bits.len() {
            self.signal_inline_bits[id] = [nv, nx];
        }
        arm_edge_readers!(
            self,
            id,
            crate::compiler::simulator::Simulator::edge_input_delta(&self.signal_table[id], &val)
        );
        self.signal_table[id] = val;
        write_sig_done!(self, id, true);
    }

    /// Apply delayed signal updates that are due at or before the current time.
    /// Returns true if any updates were applied.
    pub(super) fn apply_delayed_updates(&mut self) -> bool {
        if !self.delayed_updates.may_be_due(self.time) {
            return false;
        }
        // Matured assignments are scheduler writes (§9.4.2).
        let was_no_writer = std::mem::replace(&mut self.edge_exec_no_writer, true);
        let mut applied = false;
        let mut from = 0;
        while let Some((_, id, val, mask)) = self.delayed_updates.take_due(&mut from, self.time) {
            applied |= self.commit_delayed_update(id, val, mask);
        }
        if self.delayed_updates.is_empty() {
            self.delayed_slice_chains = false;
        }
        self.edge_exec_no_writer = was_no_writer;
        applied
    }

    /// Write one matured delayed update; returns whether the signal changed.
    fn commit_delayed_update(&mut self, id: usize, mut val: Value, mask: Option<Value>) -> bool {
        // §23.3.3: before the merge and the compare (see `note_port_store`).
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            self.note_port_store(id, 0, &val, mask.as_ref());
        }
        if let Some(mask) = mask {
            // Merge at maturity, not when the driver first schedules.
            // Other bits may have changed in the intervening time.
            for bit in 0..val.width as usize {
                if mask.get_bit_code(bit) != 1 {
                    val.set_bit_code(bit, self.signal_table[id].get_bit_code(bit));
                }
            }
        }
        // §10.6.2: the forced bits of a partly forced net keep their value,
        // and the others take the update.
        let partial = if let Some(pf) = self.partial_forces.get(&id) {
            for (i, b) in pf.bits.iter().enumerate().take(val.width as usize) {
                if b.is_some() {
                    val.set_bit_code(i, self.signal_table[id].get_bit_code(i));
                }
            }
            true
        } else {
            false
        };
        // The committed value carries the TARGET's signedness — a
        // delayed NBA of a signed 32-bit literal into a plain
        // `reg [3:0]` must not read back signed (-7 for 4'b1001).
        val.is_signed = self.signal_signed[id];
        if self.signal_table[id] == val {
            return false;
        }
        let held = partial.then(|| self.forced_signals.remove(&id)).flatten();
        write_sig!(self, id, val);
        if held.is_some() {
            self.forced_signals
                .insert(id, self.signal_table[id].clone());
        }
        self.mark_dirty_id(id);
        self.table_modified = true;
        true
    }

    /// §4.4.2.2, §4.9.1: one round of the updates explicit zero delays hold
    /// (`assign #0`, a run-time delay that is 0 now). The Active region's
    /// events run in any order; these run last, so a process the source's
    /// edge wakes reads its operands before a zero-delay copy of the source
    /// moves. The round first finishes the Active work already there:
    /// settling, due updates and edges, until their writes are done, so a
    /// pulse that ends there cancels its update. Processes queued for this
    /// time come first as well: the caller runs them and calls again. The
    /// round then commits its updates together, and runs their fan-out and
    /// the processes their edges wake. An update that fan-out schedules
    /// waits for the next round. Returns whether an update was applied.
    #[inline(never)]
    pub(super) fn apply_late_updates(&mut self) -> bool {
        if !self.delayed_updates.has_late() || self.finished {
            self.late_round_time = None;
            self.late_catch = None;
            return false;
        }
        self.finish_active_writes();
        if self.finished || !self.delayed_updates.has_late() || self.active_work_queued_now() {
            return false;
        }
        // Each bit counts how often the updates the fan-out of a round
        // queued (`late_fanout`) change it, against the settle limit: a loop
        // of zero-delay drivers stops once one of its own bits has changed
        // that often, and a net on no loop runs to its end, a chain of `#0`
        // hops that changes a bit once or twice (a ripple through a vector,
        // an adder's carry) or a net it feeds that changes at every hop. An
        // update a process's write queued starts the net's count again, as
        // a new settle does with no delay, so a loop through a process runs
        // as the process does. The count restarts once no late update is
        // left, as a settle ends. Past `LATE_LOOP_ROUNDS` times the settle
        // limit of rounds in the slot, every update counts and the count no
        // longer restarts, so a loop through a process that never ends
        // stops too.
        let limit = u64::from(self.settle_limit.max(1));
        if self.late_round_time != Some(self.time) {
            self.late_round_time = Some(self.time);
            if self.late_slot.0 != self.time {
                self.late_slot = (self.time, 0);
                self.late_slot_inputs.clear();
                self.late_slot_redriven.clear();
                self.late_warned.clear();
                self.late_passed.clear();
            }
            if !self.late_slot_saturated() {
                self.late_rounds = 0;
                self.late_seen.clear();
                self.late_churn.clear();
                self.late_written.clear();
                self.late_frozen.clear();
                self.late_loop.clear();
                self.late_feeders.clear();
                self.late_feeder_vals.clear();
                self.late_inputs.clear();
                self.late_count_round = self.late_round_no;
            }
        }
        if self.late_rounds >= limit {
            self.give_up_late_updates(limit);
        }
        if self.late_caught_up.0 != self.time {
            self.late_catch = None;
        }
        if self
            .late_catch
            .as_ref()
            .is_some_and(|(left, ..)| *left == 0)
        {
            self.stop_late_catch_up();
        }
        self.late_round_no += 1;
        if self.late_when.len() < self.signal_table.len() {
            self.late_when.resize(self.signal_table.len(), 0);
        }
        let saturated = self.late_slot_saturated();
        let was_in_edge_cont = std::mem::replace(&mut self.in_edge_cont, true);
        let was_no_writer = std::mem::replace(&mut self.edge_exec_no_writer, true);
        let mut applied = false;
        let tail = self.late_rounds + LATE_CHURN_TAIL >= limit || !self.late_loop.is_empty();
        let mut fed = false;
        let mut off = false;
        while let Some((_, id, val, mask)) = self.delayed_updates.take_late() {
            let queued = !self.late_from_fanout.is_empty() && self.late_from_fanout.contains(&id);
            let from_fanout = saturated || queued;
            // A stopped net drops the updates of zero-delay drivers alone; one
            // that a process's write queued commits.
            if from_fanout && !self.late_frozen.is_empty() && self.late_frozen.contains(&id) {
                continue;
            }
            // A net's first commit in a count is only noted; from the second
            // on, each bit counts its changes.
            let old = (from_fanout && self.late_seen.contains_key(&id))
                .then(|| self.signal_table[id].clone());
            if !self.commit_delayed_update(id, val, mask) {
                continue;
            }
            applied = true;
            if let Some(when) = self.late_when.get_mut(id) {
                *when = self.late_round_no;
            }
            off |= self
                .late_catch
                .as_ref()
                .is_none_or(|(.., m)| m.binary_search(&id).is_err());
            // A change from outside the stopped loops that reaches one, or a
            // process's write to one, starts them over, with a new count.
            if !self.late_loop.is_empty()
                && (self.late_feeders.contains(&id) || (!queued && self.late_loop.contains(&id)))
            {
                fed = true;
            }
            if !from_fanout {
                self.late_seen.remove(&id);
                if tail {
                    self.late_written.push(id);
                }
                continue;
            }
            let Some(old) = old else {
                self.late_seen.insert(id, Vec::new());
                continue;
            };
            // A forced net the commit leaves as it was counts on every bit.
            let new = &self.signal_table[id];
            let held = old == *new;
            let counts = self.late_seen.entry(id).or_default();
            counts.resize(new.width as usize, 0);
            let mut most = 0;
            for (i, n) in counts.iter_mut().enumerate() {
                if held || old.get_bit_code(i) != new.get_bit_code(i) {
                    *n += 1;
                    most = most.max(*n);
                }
            }
            if most > 1 {
                self.late_rounds = self.late_rounds.max(u64::from(most - 1));
                if tail {
                    let writer = self.comb_writers_of(id).first().copied();
                    self.late_churn.push((id, writer));
                }
            }
        }
        if fed {
            self.restart_late_loops();
        }
        self.late_from_fanout.clear();
        self.late_slot.1 += u64::from(applied);
        self.late_off += u64::from(off);
        if self.delayed_updates.is_empty() {
            self.delayed_slice_chains = false;
        }
        self.edge_exec_no_writer = was_no_writer;
        if applied {
            self.dirty_any = true;
            self.late_fanout = true;
            self.settle_combinatorial();
            self.apply_due_delayed_now();
            self.late_fanout = false;
            if let Some((left, ..)) = self.late_catch.as_mut() {
                *left = left.saturating_sub(1);
            }
            self.drain_edge_exec_rescan();
        }
        self.in_edge_cont = was_in_edge_cont;
        if applied && !self.finished {
            // The processes the round woke have run; their writes' fan-out
            // is Active work too, and an update it schedules is the next
            // round's.
            self.finish_active_writes();
            self.resume_waiters_after_late_round();
        }
        if !self.delayed_updates.has_late() {
            self.late_round_time = None;
            self.late_catch = None;
        }
        applied
    }

    /// §9.4.3: a `wait` the round made true resumes before the next round
    /// and before `#0` continuations, as after any other Active work: what
    /// one round shows can be gone after the next (`wait (y && !z)` with
    /// `assign #0 z = y;`). Its writes' fan-out is Active work too. A nested
    /// scheduler leaves waiters to its own pass at the end of the slot.
    fn resume_waiters_after_late_round(&mut self) {
        if (self.condition_waiters.is_empty() && self.ready_condition_waiters.is_empty())
            || (self.stmts_depth != 0 && self.dpi_export_depth == 0)
            || self.finished
            || !self.promote_true_ungated_waiters()
        {
            return;
        }
        let prev = std::mem::replace(&mut self.in_edge_cont, true);
        self.drain_condition_waiters(true, false);
        self.in_edge_cont = prev;
        self.drain_edge_exec_rescan();
        if !self.finished {
            self.finish_active_writes();
        }
    }

    /// Whether the late rounds of the current slot have passed
    /// `LATE_LOOP_ROUNDS` times the settle limit.
    pub(super) fn late_slot_saturated(&self) -> bool {
        let limit = u64::from(self.settle_limit.max(1));
        self.late_slot.0 == self.time && self.late_slot.1 >= limit.saturating_mul(LATE_LOOP_ROUNDS)
    }

    /// The signals written since the last settle, a process's write among
    /// them, that changed since a settle last saw them (`late_inputs`; the
    /// first time in the slot, any) take the late round's number in
    /// `late_when`, as a late commit does: a loop they reach does not stop
    /// while their change may still be running through it
    /// (`give_up_late_updates`). The round's own commits already have it.
    #[cold]
    #[inline(never)]
    pub(super) fn note_late_inputs(&mut self) {
        let round = self.late_round_no;
        for &id in &self.dirty_list {
            if !self.dirty_signals[id] || self.late_when.get(id).is_none_or(|&w| w == round) {
                continue;
            }
            let now = &self.signal_table[id];
            if self.late_inputs.get(&id) != Some(now) {
                self.late_inputs.insert(id, now.clone());
                self.late_when[id] = round;
            }
        }
    }

    /// §4.4.2.2: a settle runs the zero-delay driver of `id`, or evaluates
    /// its forced expression again (§10.6.2); a stopped net (`late_dirty`)
    /// runs again once it ends (`redrive_reached_late_nets`).
    #[inline]
    pub(super) fn note_late_driver(&mut self, id: usize) {
        if !self.late_dirty.is_empty() && self.late_dirty.contains(&id) {
            self.late_noted.push(id);
        }
    }

    /// §10.6.1, §10.6.2: a force, a procedural `assign` or a release that
    /// sets, replaces or lifts the override on a net that reaches a stopped
    /// net (`late_dirty`) through comb drivers changes what drives that net,
    /// though no value may change: the stopped nets it reaches catch up again
    /// (`catch_up_stopped_late_nets`), in any slot, with a new count of
    /// catch-ups until the slot saturates. One that reaches a net of the
    /// loops of a running catch-up gives that catch-up the rounds to go round
    /// them again, until the slot saturates. An override set or lifted on any
    /// other net starts no stopped loop, nor does a release while nothing is
    /// forced (it is skipped). Through VPI and `uvm_hdl_force` too: each
    /// counts in `override_stmts`, which this follows. A release of a net
    /// that nothing forces while something else is forced still re-drives
    /// that net (`release_override`), and the settle that follows runs the
    /// drivers of the stopped nets, as any settle that runs them does.
    #[cold]
    #[inline(never)]
    pub(super) fn note_late_overrides(&mut self) {
        self.late_overrides_seen = self.override_stmts;
        let hits = std::mem::take(&mut self.late_override_hits);
        if self.late_dirty.is_empty() && self.late_catch.is_none() {
            self.late_forced.clear();
            return;
        }
        let now: HashSet<usize> = self.forced_signals.keys().copied().collect();
        // A force that replaces another sets a new override too.
        let mut changed: Vec<usize> = now
            .symmetric_difference(&self.late_forced)
            .copied()
            .collect();
        changed.extend(hits.into_iter().filter(|n| now.contains(n)));
        self.late_forced = now;
        if changed.is_empty() {
            return;
        }
        let cone = self.comb_cone_of(&changed);
        let fresh = !self.late_slot_saturated();
        let nets: Vec<usize> = self
            .late_dirty
            .iter()
            .copied()
            .filter(|n| cone.contains(n))
            .collect();
        if fresh {
            for n in &nets {
                self.late_caught_nets.remove(n);
            }
        }
        // The override may have broken the cycle through them.
        self.late_overridden.extend(nets.iter().copied());
        self.late_stale.extend(nets);
        let Some((left, _, members)) = &mut self.late_catch else {
            return;
        };
        if fresh && members.iter().any(|n| cone.contains(n)) {
            let bits: u64 = members
                .iter()
                .map(|&n| u64::from(self.signal_widths[n]))
                .sum();
            *left = (*left).max(bits + LATE_CATCH_UP_MARGIN);
        }
    }

    /// A force or procedural `assign` sets an override on `id`, which may
    /// have had one (`note_late_overrides`).
    #[inline]
    pub(super) fn note_late_override_hit(&mut self, id: usize) {
        if !self.late_dirty.is_empty() || self.late_catch.is_some() {
            self.late_override_hits.push(id);
        }
    }

    /// §4.4.2.2: a signal off a stopped loop that a comb driver of the loop
    /// reads has changed since a settle last looked (`keep_late_gates`):
    /// the stopped nets it reaches run their drivers again
    /// (`redrive_reached_late_nets`), though the net of the loop that the
    /// driver writes keeps its value (`a` of `a = f & ~w; w = g ? a : 0;`
    /// once `g` falls while `w` is 0).
    #[cold]
    #[inline(never)]
    pub(super) fn note_late_gates(&mut self) {
        if self.late_dirty.is_empty() {
            self.late_gates.clear();
            self.late_gate_segs.clear();
            self.late_gate_ranges.clear();
            return;
        }
        for (&g, v) in &mut self.late_gates {
            if let Some(now) = self.signal_table.get(g)
                && now != v
            {
                *v = now.clone();
                self.late_noted.push(g);
            }
        }
    }

    /// §4.4.2.2: a cell changed of packed array `seg`, which a comb driver
    /// of a stopped loop reads through a variable index (`keep_late_gates`),
    /// whoever wrote it, a process or another comb driver: as for a signal
    /// that one reads, the stopped nets that the loop's net reaches run
    /// their drivers again at the settle's end, whatever the cell. Each
    /// array's nets are noted once until the redrive takes them
    /// (`late_noted_gen`), however many of its cells change.
    #[cold]
    #[inline(never)]
    pub(super) fn note_late_gate_seg(&mut self, seg: usize) {
        let now = self.late_noted_gen;
        if let Some((nets, at)) = self.late_gate_segs.get_mut(&seg)
            && *at != now
        {
            *at = now;
            self.late_noted.extend_from_slice(nets);
        }
    }

    /// As `note_late_gate_seg`, for signal `id` of a large array held as a
    /// run of signals, which woke the comb drivers that read the run.
    #[cold]
    #[inline(never)]
    pub(super) fn note_late_gate_cell(&mut self, id: usize) {
        let now = self.late_noted_gen;
        for (range, nets, at) in &mut self.late_gate_ranges {
            if *at != now && range.contains(&id) {
                *at = now;
                self.late_noted.extend_from_slice(nets);
            }
        }
    }

    /// Signal `id` was marked dirty though its value did not change, as it
    /// stands for data held elsewhere that changed (`mark_proxy_dirty`): as
    /// a change of `id`, if a comb driver of a stopped loop reads it
    /// (`keep_late_gates`).
    #[cold]
    #[inline(never)]
    pub(super) fn note_late_gate_touch(&mut self, id: usize) {
        if self.late_gates.contains_key(&id) && self.late_noted.last() != Some(&id) {
            self.late_noted.push(id);
        }
    }

    /// Keep the signals off stopped loop `members` that its comb drivers
    /// read, with their values now, and the large arrays they read, with the
    /// net of the loop that reads each (`note_late_gates`,
    /// `note_late_gate_seg`, `note_late_gate_cell`): a change of a cell of
    /// one counts, whatever the cell, so that a large array costs no more
    /// than a signal. An array that gains a net is noted again on its next
    /// write, though it was noted since the redrive last ran.
    fn keep_late_gates(&mut self, members: &[usize]) {
        let on: HashSet<usize> = members.iter().copied().collect();
        for &m in members {
            for e in self.comb_writers_of(m) {
                let cold = &self.comb_entries[e].cold;
                let mut segs: Vec<usize> = cold.read_packed_segs.clone();
                for &r in &cold.read_signal_ids {
                    let r = r as usize;
                    if is_packed_id(r) {
                        segs.push(packed_seg_idx(r));
                    } else if !on.contains(&r)
                        && let Some(v) = self.signal_table.get(r)
                    {
                        self.late_gates.insert(r, v.clone());
                    }
                }
                for &(lo, hi) in &cold.read_sig_ranges {
                    let k = match self.late_gate_ranges.iter().position(|r| r.0 == (lo..hi)) {
                        Some(k) => k,
                        None => {
                            self.late_gate_ranges.push((lo..hi, Vec::new(), u64::MAX));
                            self.late_gate_ranges.len() - 1
                        }
                    };
                    let (_, nets, at) = &mut self.late_gate_ranges[k];
                    if !nets.contains(&m) {
                        nets.push(m);
                        *at = u64::MAX;
                    }
                }
                for seg in segs {
                    let (nets, at) = self
                        .late_gate_segs
                        .entry(seg)
                        .or_insert((Vec::new(), u64::MAX));
                    if !nets.contains(&m) {
                        nets.push(m);
                        *at = u64::MAX;
                    }
                }
            }
        }
    }

    /// After a restore from a checkpoint: the stopped loops keep again what
    /// they kept when they stopped (`keep_late_gates`, `keep_late_forced`),
    /// with the values there are now, which a settle had noted before the
    /// checkpoint was taken, so no override already there counts as new.
    pub(super) fn rebuild_late_records(&mut self) {
        self.late_gates.clear();
        self.late_gate_segs.clear();
        self.late_gate_ranges.clear();
        self.late_forced.clear();
        self.late_override_hits.clear();
        self.late_overridden.clear();
        if self.late_dirty.is_empty() {
            return;
        }
        let nets: Vec<usize> = self.late_dirty.iter().copied().collect();
        let (cycle_of, cycles) = self.comb_cycles_through(&nets);
        let mut loops: Vec<usize> = nets
            .iter()
            .filter_map(|n| cycle_of.get(n).copied())
            .collect();
        loops.sort_unstable();
        loops.dedup();
        for c in loops {
            self.keep_late_gates(&cycles[c]);
        }
        self.late_forced = self.forced_signals.keys().copied().collect();
    }

    /// The loops that stop see the overrides there are now
    /// (`note_late_overrides`), once those set or lifted since a settle last
    /// looked have been noted.
    fn keep_late_forced(&mut self) {
        if self.override_stmts != self.late_overrides_seen {
            self.note_late_overrides();
        }
        if self.late_dirty.is_empty() {
            self.late_forced = self.forced_signals.keys().copied().collect();
        }
    }

    /// The nets the late rounds stopped stay apart from their drivers: once
    /// a settle has run the driver of one (`note_late_driver`), the stopped
    /// nets that net reaches through comb drivers run theirs again, so they
    /// follow the change (`b` of `a = e & ~b; b = a;` once `e` falls, which
    /// leaves `a` as it is), and start it again. Once the slot's late rounds
    /// have saturated (`late_slot_saturated`), a net does so again only once
    /// a signal changes that had not since, so a loop through a process that
    /// never ends stays stopped, and a write that ends it still takes
    /// effect.
    pub(super) fn redrive_reached_late_nets(&mut self) {
        let mut noted = std::mem::take(&mut self.late_noted);
        self.late_noted_gen += 1;
        if self.late_slot_saturated() {
            let fresh = self.late_fresh;
            noted.retain(|&n| self.late_slot_redriven.insert(n, fresh) != Some(fresh));
        }
        let cone = self.comb_cone_of(&noted);
        // In a late round, the stopped loops (`late_loop`) still there have
        // changed only from inside, which does not start them again, unless
        // a net off them that reaches one has changed since they stopped;
        // any other change that reaches one starts them over, with a new
        // count.
        let late = self.late_fanout && !self.late_feeder_moved();
        let nets: Vec<usize> = self
            .late_dirty
            .iter()
            .copied()
            .filter(|n| cone.contains(n) && !(late && self.late_loop.contains(n)))
            .collect();
        if nets.is_empty() {
            return;
        }
        if !late {
            self.restart_late_loops();
        }
        self.run_late_drivers(&nets);
    }

    /// The stopped loops start over: their nets lose their counts.
    fn restart_late_loops(&mut self) {
        for n in std::mem::take(&mut self.late_loop) {
            self.late_seen.remove(&n);
        }
        self.late_feeders.clear();
        self.late_feeder_vals.clear();
    }

    /// Whether a net off the stopped loops that reaches one has changed
    /// since it stopped, however it changed (a process's write, a force, a
    /// release, a write through an export).
    fn late_feeder_moved(&self) -> bool {
        self.late_feeder_vals
            .iter()
            .any(|(f, v)| self.signal_table.get(*f).is_some_and(|now| now != v))
    }

    /// The signals off cycle `members` that reach it through comb drivers.
    fn comb_feeders_of(&mut self, members: &[usize]) -> HashSet<usize> {
        let mut seen: HashSet<usize> = members.iter().copied().collect();
        let mut work = members.to_vec();
        while let Some(id) = work.pop() {
            for e in self.comb_writers_of(id) {
                for &r in &self.comb_entries[e].cold.read_signal_ids {
                    if seen.insert(r as usize) {
                        work.push(r as usize);
                    }
                }
            }
        }
        for n in members {
            seen.remove(n);
        }
        seen
    }

    /// Run the zero-delay drivers of stopped nets `nets` again, and only
    /// those: their late updates go to the next round. An `always_comb`
    /// writing other bits of a net runs when its own inputs change.
    fn run_late_drivers(&mut self, nets: &[usize]) {
        for n in nets {
            self.late_dirty.remove(n);
            self.late_frozen.remove(n);
        }
        let mut entries: Vec<usize> = Vec::new();
        for &n in nets {
            let writers = self.comb_writers_of(n);
            entries.extend(writers.into_iter().filter(|&e| {
                matches!(
                    self.comb_entries[e].item,
                    CombItem::ContAssign {
                        hdl_delay: true,
                        ..
                    } | CombItem::CompiledContAssign { .. }
                )
            }));
        }
        entries.sort_unstable();
        entries.dedup();
        let saved_hint = self.name_resolve_hint.borrow().clone();
        for e in entries {
            let entry = self.comb_entries[e].clone();
            *self.name_resolve_hint.borrow_mut() = entry.cold.scope_hint.clone();
            self.eval_released_comb_entry(&entry);
        }
        *self.name_resolve_hint.borrow_mut() = saved_hint;
        self.dirty_any = true;
    }

    /// Queue late update `e` (`apply_late_updates`), noting whether it
    /// comes from the fan-out of a late round.
    fn push_late_update(&mut self, e: super::delayed_queue::DelayedEntry) {
        if self.late_fanout {
            self.late_from_fanout.insert(e.1);
        }
        self.delayed_updates.push_late(e);
    }

    /// Settle, apply the updates due now and run the edges, until their
    /// writes are done.
    fn finish_active_writes(&mut self) {
        let mut fuel = 1000u32;
        loop {
            if self.dirty_any {
                self.settle_combinatorial();
            }
            self.apply_due_delayed_now();
            self.check_edges();
            fuel -= 1;
            if !self.dirty_any || fuel == 0 || self.finished {
                break;
            }
        }
    }

    /// Late-update rounds (see `apply_late_updates`) until none is left, or
    /// processes queued for this time have to run first. Returns whether an
    /// update was applied. The settle limit bounds the changes of zero-delay
    /// drivers alone: each time a bit's count reaches it, one more net stops
    /// changing.
    pub(super) fn drain_late_updates(&mut self) -> bool {
        let mut applied = false;
        while self.apply_late_updates() {
            applied = true;
        }
        applied
    }

    /// A bit's count of late changes reached the settle limit. A net on a
    /// cycle of comb drivers with a bit within one change of the limit stops,
    /// and with it every other net of its cycle (each one it reaches that
    /// reaches it) still changing (changed a bit again in the last rounds),
    /// whatever its own count: a loop stops as a whole, so the next change of
    /// a slower net of it does not start it again. Another net of it goes on,
    /// and so does, at the loop's first stop, one with an update in flight: a
    /// change of a slower net, and the last changes of a loop that would end,
    /// then commit. A loop that a net off the cycle reaches through comb
    /// drivers, and that net changed in the rounds the loop takes to go
    /// round, does not stop: that change runs through it, and it starts a new
    /// count, `LATE_FEEDER_PASSES` times a slot at most. Past that it stops
    /// with its updates in flight: what keeps that net changing is the loop
    /// itself (a process it wakes that writes other bits of a vector it
    /// reads). Warn as a settle does, naming the nets still changing, and drop
    /// the stopped nets' late updates of zero-delay drivers until the count
    /// restarts. They wait in `late_dirty` for a change that reaches them
    /// (`redrive_reached_late_nets`). The nets of a stopped loop keep their
    /// counts (`late_loop`): a change from inside it that runs one again, or
    /// one in flight at the first stop, lets it change once more, and it
    /// stops again with no new warning; a change from outside it, or a
    /// process's write, starts it over. The other nets' updates still commit,
    /// those queued later in the slot and the ones they cause included. A net
    /// on no cycle changes only as its inputs do, however often (the parity
    /// of a long chain of `#0` hops), and goes on with no warning. So does a
    /// net that a process's write in the last rounds reaches through comb
    /// drivers: it changes again because of that write, as it does with no
    /// delay, and is no loop of its own; that write reaches all the nets of a
    /// cycle or none. The other nets at the limit start a new count and the
    /// rest keep theirs, so a loop still reaches the limit though a net it
    /// feeds changes faster. A net is on a cycle when any of its bits reaches
    /// it: the bits of one vector that drive each other (`v[i+1] = v[i]`)
    /// stop too once they carry a net that changes as often as the limit.
    /// Past the slot's bound of rounds (`late_slot_saturated`), the sign of a
    /// loop through a process, the nets still changing stop though none is on
    /// a cycle. The stopped nets catch up at the slot's end
    /// (`catch_up_stopped_late_nets`), and a loop the slot's warnings already
    /// named stops with no new one.
    #[cold]
    fn give_up_late_updates(&mut self, limit: u64) {
        // A net off the stopped loops that changed since they stopped
        // without a late commit (`fed` takes those) starts them over too.
        if !self.late_loop.is_empty() && self.late_feeder_moved() {
            self.restart_late_loops();
        }
        let mut churn = std::mem::take(&mut self.late_churn);
        let written = std::mem::take(&mut self.late_written);
        let reached = if written.is_empty() {
            HashSet::default()
        } else {
            self.comb_cone_of(&written)
        };
        churn.retain(|&(id, _)| !reached.contains(&id));
        let mut nets: Vec<usize> = churn.iter().map(|&(id, _)| id).collect();
        nets.sort_unstable();
        nets.dedup();
        let saturated = self.late_slot_saturated();
        let warn;
        if saturated {
            self.late_rounds = 0;
            self.late_seen.clear();
            let (cycle_of, cycles) = self.comb_cycles_through(&nets);
            if nets.iter().any(|id| cycle_of.contains_key(id)) {
                nets.retain(|id| cycle_of.contains_key(id));
            }
            let mut stopped: Vec<usize> = nets
                .iter()
                .filter_map(|n| cycle_of.get(n).copied())
                .collect();
            stopped.sort_unstable();
            stopped.dedup();
            for c in stopped {
                self.keep_late_gates(&cycles[c]);
            }
            warn = nets.iter().any(|n| !self.late_warned.contains(n));
            self.late_warned.extend(nets.iter().copied());
        } else {
            let full: HashSet<usize> = self
                .late_seen
                .iter()
                .filter(|(_, counts)| counts.iter().any(|&n| u64::from(n) >= limit))
                .map(|(&id, _)| id)
                .collect();
            let changing: HashSet<usize> = nets.iter().copied().collect();
            nets.retain(|id| full.contains(id));
            let (cycle_of, cycles) = self.comb_cycles_through(&nets);
            let mut taken = vec![false; cycles.len()];
            let mut stop: Vec<usize> = Vec::new();
            let mut first = false;
            for id in &nets {
                let Some(&c) = cycle_of.get(id) else {
                    continue;
                };
                if std::mem::replace(&mut taken[c], true) {
                    continue;
                }
                let new = !cycles[c].iter().all(|n| self.late_loop.contains(n));
                let mut flight = new;
                if new {
                    let feeders = self.comb_feeders_of(&cycles[c]);
                    // A change from outside it, a process's write among them,
                    // in the rounds it takes to go round the cycle, one for
                    // each bit, may still be running through it.
                    let bits: u64 = cycles[c]
                        .iter()
                        .map(|&n| u64::from(self.signal_widths[n]))
                        .sum();
                    let since =
                        (self.late_round_no.saturating_sub(bits + 1)).max(self.late_count_round);
                    // A net that a process the loop wakes keeps changing does
                    // so too: past `LATE_FEEDER_PASSES` times, the loop stops
                    // with its updates in flight, which would wake it again.
                    if feeders
                        .iter()
                        .any(|&f| self.late_when.get(f).is_some_and(|&w| w > since))
                    {
                        let passed = cycles[c]
                            .iter()
                            .filter_map(|n| self.late_passed.get(n))
                            .max()
                            .copied()
                            .unwrap_or(0);
                        if passed < LATE_FEEDER_PASSES {
                            for &n in &cycles[c] {
                                *self.late_passed.entry(n).or_default() += 1;
                            }
                            continue;
                        }
                        flight = false;
                    }
                    self.keep_late_feeders(feeders);
                }
                let held = |n: &usize| {
                    changing.contains(n) && !(flight && self.delayed_updates.count_of(*n) > 0)
                };
                stop.extend(cycles[c].iter().copied().filter(held));
                self.keep_late_gates(&cycles[c]);
                first |= new && cycles[c].iter().any(|n| !self.late_warned.contains(n));
                self.late_warned.extend(cycles[c].iter().copied());
                self.late_loop.extend(cycles[c].iter().copied());
            }
            self.late_seen
                .retain(|id, _| !full.contains(id) || self.late_loop.contains(id));
            self.late_rounds = self
                .late_seen
                .iter()
                .filter(|(id, _)| !self.late_loop.contains(id))
                .filter_map(|(_, counts)| counts.iter().max())
                .map(|&n| u64::from(n.saturating_sub(1)))
                .max()
                .unwrap_or(0);
            nets = stop;
            warn = first;
        }
        if warn {
            let named: Vec<(usize, usize)> = churn
                .iter()
                .filter_map(|&(id, writer)| Some((id, writer?)))
                .collect();
            self.note_settle_limit(limit, &named, LATE_CHURN_TAIL);
        }
        if !nets.is_empty() {
            self.keep_late_forced();
        }
        for &id in &nets {
            self.late_frozen.insert(id);
            self.late_dirty.insert(id);
        }
        self.late_stale.extend(nets);
    }

    /// Keep the nets off a stopped loop that reach it (`comb_feeders_of`),
    /// with their values now (`late_feeder_moved`).
    fn keep_late_feeders(&mut self, feeders: HashSet<usize>) {
        for &f in &feeders {
            if let Some(v) = self.signal_table.get(f) {
                self.late_feeder_vals.push((f, v.clone()));
            }
        }
        self.late_feeders.extend(feeders);
    }

    /// §4.4.2.2: once the slot's Active, Inactive and NBA work is done
    /// (`drain_edge_cascade`), and before time moves on or the run ends, the
    /// nets the late rounds stopped (`late_stale`) run their drivers again,
    /// in a new count, and their loops go round: a loop that something
    /// ended, however it did (a force, a store into an array cell, a write
    /// to other bits of its vector), settles before the Observed region. A
    /// change runs through a loop in one round for each of its bits, so past
    /// those and `LATE_CATCH_UP_MARGIN` more, the nets of one that has not
    /// ended stop again, with no new warning (`stop_late_catch_up`). A
    /// process the catch-up wakes can end a loop, or start it again: a write
    /// from outside a stopped loop that reaches its drivers runs them again,
    /// as for any stopped loop (`redrive_reached_late_nets`), and a loop that
    /// then stops at the settle limit, that such a write reached as the
    /// catch-up ran out, or that the catch-up stopped though something that
    /// may have ended it ran since it began (`late_mark`), catches up again,
    /// up to `LATE_CATCH_UPS` times a slot for each loop, the loops of one
    /// catch-up together. A force or release on a net that reaches a stopped
    /// loop runs it again in any slot (`note_late_overrides`).
    /// Until then, a `#0` continuation or a nonblocking assignment may see a
    /// stopped loop's values, as it sees a loop's values at the settle limit.
    /// The nets a saturated slot stopped that are on no cycle of comb
    /// drivers, a loop through a process, catch up once a slot, under the
    /// settle limit, and go on in the next, unless such an override reached
    /// them: then they catch up again, `LATE_CATCH_UPS` times at most once
    /// the slot has saturated. Returns whether nets ran.
    #[inline]
    pub(super) fn catch_up_stopped_late_nets(&mut self) -> bool {
        // Nothing stopped, catching up or pending: a design whose loops
        // never reach the settle limit pays these checks only.
        if self.late_stale.is_empty()
            && self.late_catch.is_none()
            && self.late_quiet.is_none()
            && self.late_overridden.is_empty()
            && self.override_stmts == self.late_overrides_seen
        {
            return false;
        }
        self.catch_up_stopped_late_nets_now()
    }

    /// The work of `catch_up_stopped_late_nets`, once a net may need it:
    /// picks the stopped nets that may run again now, counts the catch-up
    /// against each loop, and runs their drivers with a round budget.
    #[inline(never)]
    fn catch_up_stopped_late_nets_now(&mut self) -> bool {
        // No late update is left: the last catch-up is over.
        self.late_catch = None;
        // The counts of catch-ups are per time slot.
        if self.late_caught_up.0 != self.time {
            self.late_caught_up = (self.time, 0);
            self.late_caught_nets.clear();
            self.late_quiet = None;
        }
        if self.override_stmts != self.late_overrides_seen {
            self.note_late_overrides();
        }
        // The loops the last catch-up stopped wait until something that may
        // end them has run (`late_mark`).
        if let Some((mark, quiet)) = self.late_quiet.take() {
            if mark == self.late_mark() {
                self.late_quiet = Some((mark, quiet));
            } else {
                self.late_stale.extend(quiet);
            }
        }
        let overridden = std::mem::take(&mut self.late_overridden);
        if self.late_stale.is_empty() {
            return false;
        }
        let done = self.late_caught_up.1;
        let mut nets = std::mem::take(&mut self.late_stale);
        nets.sort_unstable();
        nets.dedup();
        // A net whose driver has run since it stopped is up to date.
        nets.retain(|n| self.late_dirty.contains(n));
        // `run` gets the nets on a cycle of comb drivers, which catch up as a
        // loop, and `other` those on none: they stopped with a loop through a
        // process, which no cycle shows, and go by the count of the slot.
        let (cycle_of, cycles) = self.comb_cycles_through(&nets);
        // Once a loop has caught up as often as it may in the slot, its nets
        // wait in `late_dirty` for a change that reaches them.
        let (mut run, other): (Vec<usize>, Vec<usize>) =
            nets.into_iter().partition(|n| cycle_of.contains_key(n));
        run.retain(|n| self.late_may_catch_up(n));
        // The slot's first catch-up runs `other` too. Later ones run only
        // those that a force or release has reached since, and leave the rest
        // for the next slot: the loop through the process would otherwise
        // start over at each catch-up.
        if done == 0 {
            run.extend(other);
        } else {
            let (now, wait): (Vec<usize>, Vec<usize>) = other
                .into_iter()
                .partition(|n| overridden.contains(n) && self.late_may_catch_up(n));
            for &n in &now {
                *self.late_caught_nets.entry(n).or_default() += 1;
            }
            run.extend(now);
            self.late_stale = wait;
        }
        if run.is_empty() {
            return false;
        }
        self.late_caught_up.1 += 1;
        // Every net of a loop that runs counts this catch-up, not only those
        // that were behind, so whichever of them stops next, the loop has
        // used the same number of its `LATE_CATCH_UPS`.
        let mut loops: Vec<usize> = run
            .iter()
            .filter_map(|n| cycle_of.get(n).copied())
            .collect();
        loops.sort_unstable();
        loops.dedup();
        let mut members: Vec<usize> = loops
            .into_iter()
            .flat_map(|c| cycles[c].iter().copied())
            .collect();
        members.sort_unstable();
        for &n in &members {
            *self.late_caught_nets.entry(n).or_default() += 1;
        }
        // A change goes round a loop in one round per bit at most (a loop
        // through the bits of one vector takes that many). A loop still
        // changing after that many rounds and the margin has not ended, and
        // `stop_late_catch_up` stops it again.
        let bits: u64 = members
            .iter()
            .map(|&n| u64::from(self.signal_widths[n]))
            .sum();
        let from = self.late_off;
        self.late_catch =
            (!members.is_empty()).then(|| (bits + LATE_CATCH_UP_MARGIN, from, members));
        self.late_rounds = 0;
        self.late_seen.clear();
        self.late_churn.clear();
        self.late_written.clear();
        self.run_late_drivers(&run);
        self.settle_combinatorial();
        self.drain_late_updates();
        true
    }

    /// A catch-up (`catch_up_stopped_late_nets`) has had the rounds for a
    /// change to run through the loops it runs, and the processes the last
    /// of them woke have run. Those loops still changing stop again, as a
    /// loop stops at the settle limit, with no new warning: their nets with
    /// an update queued drop it, and every net of them waits for a change
    /// from outside them that runs the driver of one of them
    /// (`redrive_reached_late_nets`), though that net's own value may not
    /// change (the first net of a ring that a falling enable leaves at 0).
    /// A change from outside them in those rounds, a process's write among
    /// them, may still be running through them: they go round again, as a
    /// catch-up of its own (`LATE_CATCH_UPS`). What runs in those rounds or
    /// after they stop may end them through a force or an array cell that no
    /// feeder shows: they catch up again once `late_mark` moves
    /// (`late_quiet`).
    #[cold]
    fn stop_late_catch_up(&mut self) {
        let Some((_, from, members)) = self.late_catch.take() else {
            return;
        };
        if !members
            .iter()
            .any(|&n| self.delayed_updates.count_of(n) > 0)
        {
            return;
        }
        let feeders = self.comb_feeders_of(&members);
        let bits: u64 = members
            .iter()
            .map(|&n| u64::from(self.signal_widths[n]))
            .sum();
        let since = self.late_round_no.saturating_sub(bits + 1);
        if members.iter().all(|n| self.late_may_catch_up(n))
            && feeders
                .iter()
                .any(|&f| self.late_when.get(f).is_some_and(|&w| w > since))
        {
            self.late_caught_up.1 += 1;
            for &n in &members {
                *self.late_caught_nets.entry(n).or_default() += 1;
            }
            self.late_catch = Some((bits + LATE_CATCH_UP_MARGIN, from, members));
            return;
        }
        self.keep_late_feeders(feeders);
        self.keep_late_gates(&members);
        self.keep_late_forced();
        for &id in &members {
            if self.delayed_updates.count_of(id) > 0 {
                self.late_frozen.insert(id);
            }
            self.late_dirty.insert(id);
        }
        let mut quiet = self.late_quiet.take().map_or_else(Vec::new, |(_, q)| q);
        quiet.extend(members.iter().copied());
        let mark = from + self.late_resume_epoch + self.active_force_evals;
        self.late_quiet = Some((mark, quiet));
        self.late_loop.extend(members);
    }

    /// Whether the loop of net `n` may catch up again in the slot.
    fn late_may_catch_up(&self, n: &usize) -> bool {
        self.late_caught_nets
            .get(n)
            .is_none_or(|&k| k < LATE_CATCH_UPS)
    }

    /// Moves when something that may end a loop a catch-up stopped runs: a
    /// late round that commits a net off the loops of the running catch-up
    /// (`late_off`), a process resumed in a later region of the slot
    /// (`late_resume_epoch`), or a forced expression evaluated again
    /// (§10.6). Each only grows. The first counts from the start of the
    /// catch-up (`late_catch`), the others from its stop, as its own rounds
    /// may move them (a forced expression that reads a net of the loop). A
    /// force or release of a net of the loop goes another way
    /// (`note_late_overrides`).
    fn late_mark(&self) -> u64 {
        self.late_off + self.late_resume_epoch + self.active_force_evals
    }

    /// The signals that the comb drivers reading signal `id` write.
    fn comb_successors(&self, id: usize) -> Vec<usize> {
        let Some(&hi) = self.comb_dep_offsets.get(id + 1) else {
            return Vec::new();
        };
        let lo = self.comb_dep_offsets[id] as usize;
        self.comb_dep_entries[lo..hi as usize]
            .iter()
            .filter_map(|&e| self.comb_entries.get(e as usize))
            .flat_map(|entry| entry.cold.write_signal_ids.iter().map(|&w| w as usize))
            .collect()
    }

    /// The cycles of comb drivers among the signals `from` reaches, found in
    /// one pass, linear in what it reaches (Tarjan's strongly connected
    /// components): each signal on a cycle maps to the index of its cycle in
    /// the list of the cycles' signals. A signal on none is absent.
    fn comb_cycles_through(&self, from: &[usize]) -> (HashMap<usize, usize>, Vec<Vec<usize>>) {
        // Each signal reached: its visit number and the lowest one it reaches
        // back to on the stack.
        let mut order: HashMap<usize, (usize, usize)> = HashMap::default();
        let mut stack: Vec<usize> = Vec::new();
        let mut on_stack: HashSet<usize> = HashSet::default();
        let mut looped: HashSet<usize> = HashSet::default();
        let mut cycle_of: HashMap<usize, usize> = HashMap::default();
        let mut cycles: Vec<Vec<usize>> = Vec::new();
        for &root in from {
            if order.contains_key(&root) {
                continue;
            }
            order.insert(root, (order.len(), order.len()));
            stack.push(root);
            on_stack.insert(root);
            let mut calls = vec![(root, self.comb_successors(root), 0usize)];
            while let Some(top) = calls.len().checked_sub(1) {
                let (v, i) = (calls[top].0, calls[top].2);
                if let Some(&w) = calls[top].1.get(i) {
                    calls[top].2 += 1;
                    if w == v {
                        looped.insert(v);
                    }
                    match order.get(&w).copied() {
                        None => {
                            order.insert(w, (order.len(), order.len()));
                            stack.push(w);
                            on_stack.insert(w);
                            calls.push((w, self.comb_successors(w), 0));
                        }
                        Some((seen, _)) if on_stack.contains(&w) => {
                            if let Some(o) = order.get_mut(&v) {
                                o.1 = o.1.min(seen);
                            }
                        }
                        Some(_) => {}
                    }
                    continue;
                }
                calls.pop();
                let (seen, low) = order[&v];
                if let Some(&(u, _, _)) = calls.last()
                    && let Some(o) = order.get_mut(&u)
                {
                    o.1 = o.1.min(low);
                }
                if low != seen {
                    continue;
                }
                let mut members = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack.remove(&w);
                    members.push(w);
                    if w == v {
                        break;
                    }
                }
                if members.len() > 1 || looped.contains(&v) {
                    for &w in &members {
                        cycle_of.insert(w, cycles.len());
                    }
                    cycles.push(members);
                }
            }
        }
        (cycle_of, cycles)
    }

    /// The signals that `from` reaches through comb drivers, `from`
    /// included.
    fn comb_cone_of(&self, from: &[usize]) -> HashSet<usize> {
        let mut seen: HashSet<usize> = from.iter().copied().collect();
        let mut work = from.to_vec();
        while let Some(id) = work.pop() {
            let Some(&hi) = self.comb_dep_offsets.get(id + 1) else {
                continue;
            };
            let lo = self.comb_dep_offsets[id] as usize;
            for &e in &self.comb_dep_entries[lo..hi as usize] {
                let Some(entry) = self.comb_entries.get(e as usize) else {
                    continue;
                };
                for &w in &entry.cold.write_signal_ids {
                    if seen.insert(w as usize) {
                        work.push(w as usize);
                    }
                }
            }
        }
        seen
    }

    /// §4.4, §30.4: a delayed update already due now (a module path or SDF
    /// delay that rounds to zero ticks, or a path-delayed net with no enabled
    /// path) is a change of this slot's Active region. Apply it, and any
    /// zero-delay hop it causes in turn, then settle, so the caller's next
    /// edge check sees it: an edge it raises (a clock through a zero-delay
    /// library cell) must sample pre-NBA values, like the undelayed edge
    /// beside it. It used to wait for the next pass of the time step, after
    /// this slot's NBAs had committed. Out of line: callers test
    /// `delayed_updates.is_empty()` first, so the common case costs one load.
    #[inline(never)]
    pub(super) fn apply_due_delayed_now(&mut self) -> bool {
        let mut applied = false;
        let mut hops = 0;
        while hops < 1024 && self.apply_delayed_updates() {
            applied = true;
            self.dirty_any = true;
            self.settle_combinatorial();
            hops += 1;
        }
        applied
    }

    /// A driver that evaluates to zero delay belongs to Active (§4.4.2).
    /// Deliver its edges before an inactive continuation or NBA can observe
    /// the old net or change the values an edge-sensitive process samples.
    /// Current-slot VPI puts (§38.34) also mature before Inactive.
    /// Returns whether a VPI put matured.
    pub(super) fn drain_active_delayed_updates(&mut self) -> bool {
        if self.delayed_updates.is_empty() && self.vpi_puts.is_empty() {
            return false;
        }
        let was_in_edge_cont = self.in_edge_cont;
        self.in_edge_cont = true;
        let vpi_applied = !self.vpi_puts.is_empty() && self.apply_due_vpi_puts();
        if vpi_applied {
            self.settle_combinatorial();
        }
        if self.apply_due_delayed_now() || vpi_applied {
            self.drain_edge_exec_rescan();
        }
        self.in_edge_cont = was_in_edge_cont;
        vpi_applied
    }

    /// Get the next time a delayed update is due (for time advancement).
    pub(super) fn next_delayed_time(&self) -> Option<u64> {
        let a = self.delayed_updates.next_time();
        // The unified delayed-NBA map is ordered by due time, so the earliest
        // due is its first key — no linear scan (#1872 P2 item 2).
        let b = self.delayed_nba_map.first_key().map(|(t, _)| t);
        match (a, b) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, None) => x,
            (None, y) => y,
        }
    }

    /// Next scheduler-visible deadline from VPI or a timing check.
    pub(super) fn next_timer_time(&self) -> Option<u64> {
        let timer = match (self.next_vpi_cb_time(), self.next_timing_timer()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if self.vpi_puts.is_empty() {
            timer
        } else {
            timer.into_iter().chain(self.next_vpi_put_time()).min()
        }
    }

    /// End of a delta: the VPI work that belongs there (`vpi_tick_end`) —
    /// cbReadWriteSynch, which is where a VPI client applies its QUEUED
    /// signal writes (cocotb drives clocks and resets from there, not from
    /// the `Timer` callback itself), plus value changes made by paths that
    /// bypass `write_sig!` and deferred release/disable notifications.
    /// cbReadOnlySynch belongs to the end of the whole slot (`vpi_slot_end`).
    pub(super) fn fire_vpi_synch_cbs(&mut self) {
        if self.vpi_cb_mask != 0 {
            self.vpi_tick_end();
        }
    }

    /// Any future-time NBA matured at (or before) the current time?
    pub(super) fn delayed_nba_due(&self) -> bool {
        self.delayed_nba_map
            .first_key()
            .is_some_and(|(t, _)| t <= self.time)
    }

    /// Schedule a delayed signal update (inertial delay model).
    pub(super) fn schedule_delayed(&mut self, id: usize, val: Value) {
        let delay = self.sdf_delays.get(id).copied().unwrap_or(0);
        self.schedule_delayed_with_delay(id, val, delay);
    }

    /// §10.3.3 inertial cancellation: a driver reverting to the signal's
    /// CURRENT value while an opposite-value update is still pending means
    /// the pulse was narrower than the delay — the pending update must be
    /// dropped (no visible glitch), not left to fire.
    pub(super) fn cancel_delayed(&mut self, id: usize) {
        // §30.7: a pulse-controlled path output may show the pulse.
        if self.pulsed_path_net(id) {
            self.end_path_pulse(id);
            return;
        }
        // §31.9.1: a delayed copy shows every pulse of its source.
        if self.neg_delayed_net(id) {
            let back = self.signal_table[id].clone();
            self.schedule_neg_delayed_net(id, back);
            return;
        }
        self.delayed_updates.cancel(id);
    }

    /// §10.3.3 inertial delay: is an update of `id` to exactly `val` already
    /// in flight? A delayed driver whose operands moved but whose result did
    /// not (`c ^ d` through `10 -> 00 -> 11`) is not a new transition: the
    /// update keeps its time. Rescheduling it pushed the change a whole delay
    /// later for every such re-evaluation.
    pub(super) fn delayed_update_pending_is(&self, id: usize, val: &Value) -> bool {
        // `schedule_pulse_path` compares with the net's last pending change.
        !self.pulsed_path_net(id)
            && !self.neg_delayed_net(id)
            && self.delayed_updates.pending_is(id, val)
    }

    /// Schedule a delayed signal update with an explicit delay (inertial delay model).
    pub(super) fn schedule_delayed_with_delay(&mut self, id: usize, val: Value, delay: u64) {
        self.schedule_delayed_transition(id, val, delay, None, None, false);
    }

    /// Queue a delayed update due `delay` ticks from now. §4.4.2.2, §4.9.1: a
    /// zero delay the source gives (`hdl`: `assign #0`, a run-time delay that
    /// is 0 now) commits late in the Active region with `--late-zero-delays`;
    /// one that only an annotation or a module path makes zero commits with
    /// the other due updates.
    fn push_delayed_update(
        &mut self,
        e: super::delayed_queue::DelayedEntry,
        delay: u64,
        hdl: bool,
    ) {
        if hdl && delay == 0 && late_zero_delays() {
            self.push_late_update(e);
        } else {
            self.delayed_updates.push(e);
        }
    }

    /// §10.3.3 / §28.16: the delay of a change from `old` to `new` with the
    /// rise delay `rise` and the given fall and turn-off delays: fall for a
    /// change to 0, turn-off for a change to z (with only two delays, the
    /// smaller of rise and fall), and rise otherwise, except that a scalar
    /// target (`vector` false) takes the smallest delay for a change to x.
    pub(super) fn transition_delay(
        new: &Value,
        old: &Value,
        rise: u64,
        fall: Option<u64>,
        off: Option<u64>,
        vector: bool,
    ) -> u64 {
        // NB: `to_u64()` MASKS x/z to 0 rather than returning None, so it
        // cannot distinguish a genuine 0 from z — use an explicit bit test.
        // The initial x/z -> 0 settle counts as a fall as well, so the
        // test is "the new value is a real 0 and the old one was not".
        let all_zero = |v: &Value| -> bool {
            !v.has_xz() && (0..v.width as usize).all(|i| v.get_bit(i) == LogicBit::Zero)
        };
        let all_z = |v: &Value| -> bool {
            v.width > 0 && (0..v.width as usize).all(|i| v.get_bit(i) == LogicBit::Z)
        };
        if fall.is_none() && off.is_none() {
            rise
        } else if all_zero(new) && !all_zero(old) {
            fall.unwrap_or(rise)
        } else if all_z(new) {
            // §10.3.3 / §28.16: to z uses the turn-off delay; with only
            // two delays given, the smaller of rise and fall.
            off.unwrap_or_else(|| fall.map_or(rise, |f| f.min(rise)))
        } else if new.has_xz() && !vector {
            // §28.16: scalar/gate to x uses the smallest delay. For a
            // vector continuous assignment, §10.3.3 uses rise for every
            // case other than nonzero -> all 0 or -> all z.
            [Some(rise), fall, off]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(rise)
        } else {
            rise
        }
    }

    /// §10.3.3 vector assignments use rise for x and mixed values;
    /// scalar assignments and gate/net delays retain §28.16.
    pub(super) fn schedule_delayed_transition(
        &mut self,
        id: usize,
        val: Value,
        delay: u64,
        delay_target: Option<DelayTarget>,
        runtime: Option<(Option<u64>, Option<u64>)>,
        hdl: bool,
    ) {
        let val = self.two_state_fit(id, val);
        // §30.4 path-delayed net: the module paths pick the delay.
        if let Some(k) = self.module_paths.as_ref().and_then(|mp| mp.table_of(id)) {
            self.schedule_module_path(id, k, val);
            return;
        }
        if self.neg_delayed_net(id) {
            self.schedule_neg_delayed_net(id, val);
            return;
        }
        let delay = if !hdl && runtime.is_none() && !self.sdf_interconnect_rise.is_empty() {
            self.interconnect_rise(id, delay)
        } else {
            delay
        };
        // §28.16: a gate declared `#(rise, fall)` uses the FALL value for a
        // transition to 0. The lowered cont-assign only carries the rise
        // delay, so consult the per-driver fall map here — this is the single
        // choke point where both the target and the new value are known.
        // Scalar gate outputs are the case that matters; "to 0" is judged on
        // the whole value so a vector net keeps using the rise delay unless it
        // goes fully zero.
        let delay = if runtime.is_none() && self.gate_fall_delay_by_id.is_empty() && self.gate_off_delay_by_id.is_empty()
        {
            delay
        } else {
            // §10.3.3 / §28.16: select the transition delay from the
            // original target bits, not z padding added for resolution.
            let selected = delay_target
                .filter(|target| target.lo != 0 || target.width != val.width)
                .map(|target| {
                    let hi = (target.lo + target.width - 1) as usize;
                    (
                        val.range_select(hi, target.lo as usize),
                        self.signal_table[id].range_select(hi, target.lo as usize),
                    )
                });
            let vector_assign = delay_target.is_some_and(|target| target.vector);
            let new_value = selected.as_ref().map_or(&val, |(new, _)| new);
            let old_value = selected
                .as_ref()
                .map_or(&self.signal_table[id], |(_, old)| old);
            let (fall, off) = runtime.unwrap_or_else(|| (
                self.gate_fall_delay_by_id.get(&id).copied(),
                self.gate_off_delay_by_id.get(&id).copied(),
            ));
            Self::transition_delay(new_value, old_value, delay, fall, off, vector_assign)
        };
        let target_time = self.time + delay;
        // Inertial delay: remove any pending update for this signal
        self.delayed_updates.cancel(id);
        self.push_delayed_update((target_time, id, val, None), delay, hdl);
    }

    /// Schedule a delayed update to a SLICE of `id`, composing against the
    /// PENDING delayed value when one exists (else the current value).
    ///
    /// `schedule_delayed_with_delay` is whole-signal inertial — it replaces
    /// any pending entry for the id — so two slice drivers on one base
    /// clobbered each other's bits, and the callers' "did anything change"
    /// compares ran against `signal_table` while a pending entry held the
    /// truth: the #142 elision class, in the delayed dimension. Composing
    /// into pending-or-current keeps every slice's contribution, and a slice
    /// that reverts to the CURRENT value reduces the pending entry (cancelling
    /// it outright when nothing is left to change — the inertial glitch
    /// swallow, issues #143/#144).
    ///
    /// §10.3.3 / §28.16: select drivers of one net may choose different
    /// delays (a bit falling beside a bit rising). An update due at another
    /// time than the net's pending one joins it as a second update instead
    /// of moving it (`schedule_delayed_slice_chain`).
    ///
    /// §6.11.2: the bits of a 2-state target take 0 for x and z here, as
    /// `schedule_delayed_transition` does for a whole value, so every update
    /// pending for it holds what it commits, whichever way the slice came.
    pub(super) fn schedule_delayed_slice(
        &mut self,
        id: usize,
        lo: u32,
        sel_w: u32,
        sel_val: &Value,
        delay: u64,
        hdl: bool,
    ) {
        let two_state;
        let sel_val = if self.signal_two_state.get(id).copied().unwrap_or(false) && sel_val.has_xz()
        {
            two_state = sel_val.to_two_state();
            &two_state
        } else {
            sel_val
        };
        let target = self.time + delay;
        let first = self.delayed_updates.first_of(id);
        let more = self.delayed_slice_chains && self.delayed_updates.count_of(id) > 1;
        // One pending update that only this slice changes (its own earlier
        // change, the usual inertial reschedule) or that is due at `target`
        // merges as before; anything else is a chain of updates.
        if let Some(k) = first
            && !self
                .module_paths
                .as_ref()
                .is_some_and(|mp| mp.table_of(id).is_some())
        {
            let merges = !more && {
                let (t, _, v, _) = &self.delayed_updates[k];
                *t == target || {
                    let current = &self.signal_table[id];
                    let mut others = v.clone();
                    for i in 0..sel_w as usize {
                        others.set_bit_code(lo as usize + i, current.get_bit_code(lo as usize + i));
                    }
                    others == *current
                }
            };
            if !merges {
                let late = hdl && delay == 0 && late_zero_delays();
                self.schedule_delayed_slice_chain(
                    id,
                    lo as usize,
                    sel_w as usize,
                    sel_val,
                    target,
                    late,
                );
                return;
            }
        }
        // The slice already holds these bits in the pending update, or in
        // the net with none pending: nothing new to schedule, and an update
        // keeps its time (see `delayed_update_pending_is`).
        let held = first.map_or(&self.signal_table[id], |k| &self.delayed_updates[k].2);
        if (0..sel_w as usize)
            .all(|i| held.get_bit_code(lo as usize + i) == sel_val.get_bit_code(i))
        {
            return;
        }
        let mut mask = first.map_or_else(
            || {
                let width = self.signal_table[id].width;
                (lo != 0 || sel_w != width).then(|| Value::zero(width))
            },
            |k| self.delayed_updates[k].3.clone(),
        );
        if let Some(mask) = &mut mask {
            for bit in lo..lo + sel_w {
                mask.set_bit_code(bit as usize, 1);
            }
        }
        let pending = first.map(|k| self.delayed_updates[k].2.clone());
        let mut merged = pending.unwrap_or_else(|| self.signal_table[id].clone());
        for i in 0..sel_w as usize {
            merged.set_bit_code(lo as usize + i, sel_val.get_bit_code(i));
        }
        if merged == self.signal_table[id] {
            self.cancel_delayed(id);
        } else {
            // §28.16: the slice driver has already chosen the edge delay.
            // Re-evaluating the merged vector can turn a falling bit into
            // a rise when a neighboring bit is still high.
            self.schedule_delayed_transition(id, merged, delay, None, Some((None, None)), hdl);
            if !self.module_paths.as_ref().is_some_and(|mp| mp.table_of(id).is_some()) {
                // Scheduling left `id` exactly one pending update.
                if let Some(k) = self.delayed_updates.first_of(id) {
                    *self.delayed_updates.mask_mut(k) = mask;
                }
            }
        }
    }

    /// `schedule_delayed_slice` for a net with an update pending at another
    /// time. The net's pending updates are kept as a chain ordered by time,
    /// each holding the net's whole value from its time on, so the slice's
    /// bits are its current bits in every update before `target` (an update
    /// of its own pending there is descheduled, §10.3.3) and the new bits in
    /// `target`'s update and every later one. An update that changes nothing
    /// from the value before it is dropped.
    #[cold]
    #[inline(never)]
    fn schedule_delayed_slice_chain(
        &mut self,
        id: usize,
        lo: usize,
        sel_w: usize,
        sel_val: &Value,
        target: u64,
        late: bool,
    ) {
        let mut chain: Vec<(u64, usize)> = self
            .delayed_updates
            .iter()
            .enumerate()
            .filter(|(_, (_, sid, _, _))| *sid == id)
            .map(|(k, (t, _, _, _))| (*t, k))
            .collect();
        chain.sort_unstable();
        // The slice is already scheduled to take these bits: keep its time.
        if let Some(&(_, last)) = chain.last()
            && (0..sel_w).all(|i| {
                self.delayed_updates[last].2.get_bit_code(lo + i) == sel_val.get_bit_code(i)
            })
        {
            return;
        }
        let current = self.signal_table[id].clone();
        let mut base = current.clone();
        for &(t, k) in &chain {
            if let Some(mask) = self.delayed_updates.mask_mut(k) {
                // Cancel this slice's old event; only its new due time owns
                // these bits. Later snapshots retain values for composition.
                for bit in lo..lo + sel_w {
                    mask.set_bit_code(bit, u8::from(t == target));
                }
            }
            let v = self.delayed_updates.value_mut(k);
            for i in 0..sel_w {
                let bit = if t < target {
                    current.get_bit_code(lo + i)
                } else {
                    sel_val.get_bit_code(i)
                };
                v.set_bit_code(lo + i, bit);
            }
            if t < target {
                base = v.clone();
            }
        }
        if !chain.iter().any(|&(t, _)| t == target) {
            for i in 0..sel_w {
                base.set_bit_code(lo + i, sel_val.get_bit_code(i));
            }
            chain.push((target, self.delayed_updates.len()));
            let mut mask = Value::zero(base.width);
            for bit in lo..lo + sel_w {
                mask.set_bit_code(bit, 1);
            }
            let e = (target, id, base, Some(mask));
            if late {
                self.push_late_update(e);
            } else {
                self.delayed_updates.push(e);
            }
            chain.sort_unstable();
        }
        let mut prev = current;
        let mut drop: Vec<usize> = Vec::new();
        for &(_, k) in &chain {
            if self.delayed_updates[k].2 == prev
                || self.delayed_updates[k].3.as_ref().is_some_and(|m| {
                    (0..m.width as usize).all(|bit| m.get_bit_code(bit) == 0)
                })
            {
                drop.push(k);
            } else {
                prev = self.delayed_updates[k].2.clone();
            }
        }
        if chain.len() > drop.len() + 1 {
            self.delayed_slice_chains = true;
        }
        self.delayed_updates.remove_all(&drop);
    }

    /// Base signal id + (physical lo bit, width) for a CONSTANT select LHS —
    /// `sig[hi:lo]` or `sig[bit]` on a plain vector. Zero-based declared
    /// ranges only (a non-zero-based base would need rebasing; returning None
    /// keeps the caller's fallback behavior). Used by the delayed
    /// cont-assign path, which historically handled bare idents only.
    pub(super) fn delayed_lhs_select_range(
        &mut self,
        lhs: &Expression,
    ) -> Option<(usize, u32, u32)> {
        let (base, hi, lo) = match &lhs.kind {
            ExprKind::RangeSelect(bx_range_select11) => {let (expr, left, right, kind) = (&bx_range_select11.expr, &bx_range_select11.left, &bx_range_select11.right, &bx_range_select11.kind);
                // §11.5.1: for the indexed forms the RIGHT operand is a
                // WIDTH, not a second index. Only `Constant` was accepted
                // here, so `assign #1 d[64 +: 32] = ...` fell through to the
                // caller's silent-drop path and the slice stayed z forever —
                // the same drop this helper was created to close for
                // constant ranges (issue #143).
                let l = self.eval_expr(left).to_u64()?;
                let r = self.eval_expr(right).to_u64()?;
                match kind {
                    RangeKind::Constant => (expr, l.max(r) as u32, l.min(r) as u32),
                    RangeKind::IndexedUp => {
                        if r == 0 {
                            return None;
                        }
                        (expr, (l + r - 1) as u32, l as u32)
                    }
                    RangeKind::IndexedDown => {
                        if r == 0 || l + 1 < r {
                            return None;
                        }
                        (expr, l as u32, (l + 1 - r) as u32)
                    }
                }
            }
            ExprKind::Index { expr, index } => {
                let i = self.eval_expr(index).to_u64()? as u32;
                (expr, i, i)
            }
            _ => return None,
        };
        let ExprKind::Ident(_) = &base.kind else {
            return None;
        };
        let id = self.get_lhs_signal_id(base)?;
        let w = self.signal_widths[id] as u32;
        if hi >= w {
            return None;
        }
        Some((id, lo, hi - lo + 1))
    }

    /// Get the signal ID for a simple LHS identifier expression.
    pub(super) fn get_lhs_signal_id(&self, lhs: &Expression) -> Option<usize> {
        if let ExprKind::Ident(hier) = &lhs.kind {
            let is_ambiguous_leaf = hier.path.len() == 1 && !hier.path[0].name.name.contains('.');
            if let Some(id) = hier.cached_signal_id.get() {
                if !is_ambiguous_leaf {
                    return Some(id);
                }
            }
            let resolved = self.resolve_hier_name(hier);
            if let Some(&id) = self.signal_name_to_id.get(resolved.as_ref()) {
                return Some(id);
            }
            // §7.2.1: a packed-struct member (`s.resp`, `s.r.resp`) is a run of
            // its container's bits and has no signal of its own. The leaf
            // fallback below would name an unrelated `resp` instead.
            if hier.path.len() >= 2 && self.packed_leaf_of_hier(resolved.as_ref()).is_some() {
                return None;
            }
            // Fallback for legacy single-segment names.
            let leaf = hier.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            self.signal_name_to_id.get(leaf).copied()
        } else {
            None
        }
    }

    pub(super) fn snapshot_wide(
        previous: &mut HashMap<usize, Value>,
        id: usize,
        current: &Value,
    ) {
        match previous.entry(id) {
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                slot.get_mut().copy_from(current);
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(current.clone());
            }
        }
    }

    pub(super) fn wide_edge_baseline(
        previous: &HashMap<usize, Value>,
        id: usize,
        width: u32,
    ) -> std::borrow::Cow<'_, Value> {
        match previous.get(&id) {
            Some(value) => std::borrow::Cow::Borrowed(value),
            None => std::borrow::Cow::Owned(Value::new(width)),
        }
    }

    /// Snapshot only edge-sensitive signals + event_waiter signals into
    /// the prev_val/prev_xz parallel arrays (A3 from the compression
    /// analysis). Wide signals (> 64 bits) also update `prev_wide`.
    /// Under the dirty-edge scan the edge-signal walk below is redundant:
    /// every scanned signal that changed was re-baselined by
    /// `check_edges_inner` (`fired_snap`), and a signal no write hook touched
    /// already equals its baseline — so only the initial baseline, the shadow
    /// mode and dirty-edge-off take the full walk. The event-waiter
    /// sensitivities are always refreshed.
    pub(super) fn snapshot_edge_signals(&mut self) {
        self.snapshot_edge_signals_inner(false);
    }

    pub(super) fn snapshot_edge_signals_full(&mut self) {
        self.snapshot_edge_signals_inner(true);
    }

    pub(super) fn snapshot_edge_signals_inner(&mut self, full: bool) {
        // New snapshot generation: waiters registered before this point
        // become eligible for edges detected against it (see EventWaiter).
        self.snap_gen = self.snap_gen.wrapping_add(1);
        let walk_edges = full || !self.dirty_edge || self.dirty_edge_shadow;
        #[inline]
        fn snap_one(
            id: usize,
            signal_table: &[Value],
            signal_widths: &[u32],
            prev_val: &mut [u64],
            prev_xz: &mut [u64],
            prev_wide: &mut HashMap<usize, Value>,
        ) {
            let (v, x) = signal_table[id].raw_bits_fast();
            prev_val[id] = v;
            prev_xz[id] = x;
            if signal_widths[id] > 64 {
                Simulator::snapshot_wide(prev_wide, id, &signal_table[id]);
            }
        }
        // Hot loop: this runs over the WHOLE edge-signal set on every snapshot
        // (once per tick, plus once per edge/NBA cascade round), so anything
        // constant per id is multiplied by ~|edge_signal_ids| × passes.
        //
        // Two costs are removed versus calling `snap_one` per id:
        //  * `snap_one` did not actually inline (six parameters, one a
        //    `&mut HashMap`), so every id paid a call plus a seven-register
        //    prologue/epilogue — visible as the `push`/`pop` block at the head
        //    of its disassembly.
        //  * each of the four table indexings re-derived its (ptr, len) from
        //    `self` and bounds-checked separately. Borrowing the tables once
        //    as local slices keeps the bases in registers, and a single
        //    `id < lim` test (lim = the shortest of the four) proves all four
        //    accesses in range.
        // `edge_signal_ids` is NOT guaranteed sorted — `sampled_watch_for`
        // appends to it at run time — so `lim` is compared per id rather than
        // once against the last element. Any id at or past `lim` falls back to
        // the checked path, preserving the original panic-on-out-of-range.
        if walk_edges {
            let st: &[Value] = &self.signal_table;
            let widths: &[u32] = &self.signal_widths;
            let pv: &mut [u64] = &mut self.prev_val;
            let px: &mut [u64] = &mut self.prev_xz;
            let pw: &mut HashMap<usize, Value> = &mut self.prev_wide;
            let lim = st.len().min(widths.len()).min(pv.len()).min(px.len());
            for &id in self.edge_signal_ids.iter() {
                if id >= lim {
                    // Out of range for at least one table: keep the original
                    // (indexing, therefore panicking) behavior.
                    let (v, x) = st[id].raw_bits_fast();
                    pv[id] = v;
                    px[id] = x;
                    if widths[id] > 64 {
                        Self::snapshot_wide(pw, id, &st[id]);
                    }
                    continue;
                }
                // SAFETY: `id < lim <= len` of each of the four slices.
                let sv = unsafe { st.get_unchecked(id) };
                let (v, x) = sv.raw_bits_fast();
                unsafe {
                    *pv.get_unchecked_mut(id) = v;
                    *px.get_unchecked_mut(id) = x;
                }
                if unsafe { *widths.get_unchecked(id) } > 64 {
                    Self::snapshot_wide(pw, id, sv);
                }
            }
        }
        if !walk_edges {
            for k in 0..self.preponed_ids.len() {
                let sid = self.preponed_ids[k];
                snap_one(
                    sid,
                    &self.signal_table,
                    &self.signal_widths,
                    &mut self.prev_val,
                    &mut self.prev_xz,
                    &mut self.prev_wide,
                );
            }
        }
        self.snapshot_waiter_signals();
        for i in 0..self.cg_event_waiters.len() {
            for j in 0..self.cg_event_waiters[i].1.len() {
                let sid = self.cg_event_waiters[i].1[j].signal_id;
                snap_one(
                    sid,
                    &self.signal_table,
                    &self.signal_widths,
                    &mut self.prev_val,
                    &mut self.prev_xz,
                    &mut self.prev_wide,
                );
            }
        }
    }

    /// Check edge: compare signal_table[id] vs (prev_val[id], prev_xz[id]).
    #[inline]
    pub(super) fn check_edge_id(&self, id: usize, edge: EdgeKind) -> bool {
        let wide = (self.signal_widths[id] > 64 && matches!(edge, EdgeKind::AnyEdge))
            .then(|| Self::wide_edge_baseline(&self.prev_wide, id, self.signal_widths[id]));
        self.edge_fires_prev(id, edge, self.prev_val[id], self.prev_xz[id], wide.as_deref())
    }

    /// Edge comparison against an EXPLICIT prev baseline (rather than the
    /// global `prev_val`/`prev_xz` snapshot). Used by event_waiters, which
    /// capture each sensitivity's value at registration so they fire on a
    /// change relative to that point — critical for `nba <= v; @(nba)`
    /// patterns, where the NBA commits to the new value AFTER registration in the
    /// same tick and the waiter must wake (IEEE 1800-2023 §4.10, §9.4.2.3).
    pub(super) fn edge_fires_prev(
        &self,
        id: usize,
        edge: EdgeKind,
        prev_v: u64,
        prev_x: u64,
        prev_wide: Option<&Value>,
    ) -> bool {
        let (cur_v, cur_x) = self.signal_table[id].raw_bits_fast();
        // LogicBit at bit 0: One iff v&1==1 && x&1==0; Zero iff v&1==0 && x&1==0.
        let cb_one = (cur_v & 1) == 1 && (cur_x & 1) == 0;
        let cb_zero = (cur_v & 1) == 0 && (cur_x & 1) == 0;
        let pb_one = (prev_v & 1) == 1 && (prev_x & 1) == 0;
        let pb_zero = (prev_v & 1) == 0 && (prev_x & 1) == 0;
        match edge {
            EdgeKind::Posedge => (pb_zero && !cb_zero) || (!pb_one && cb_one),
            EdgeKind::Negedge => (pb_one && !cb_one) || (!pb_zero && cb_zero),
            EdgeKind::AnyEdge => {
                if self.signal_widths[id] > 64 {
                    if let Some(p) = prev_wide {
                        return self.signal_table[id] != *p;
                    }
                }
                cur_v != prev_v || cur_x != prev_x
            }
            // §9.4.2 `@(edge x)`: posedge OR negedge of the LSB.
            EdgeKind::LsbEdge => {
                (pb_zero && !cb_zero)
                    || (!pb_one && cb_one)
                    || (pb_one && !cb_one)
                    || (!pb_zero && cb_zero)
            }
        }
    }

    pub(super) fn check_edges(&mut self) {
        self.check_edges_pass();
        self.drain_edge_exec_rescan();
    }

    /// §9.2 re-trigger drain. A blocking write to an edge-sensitive signal
    /// made WHILE an edge block executed (recorded into `edge_exec_wrote`
    /// via write_sig!/note_edge_write) is a change that must re-trigger
    /// blocks sensitive to it — check_edges used to coalesce it away
    /// (prev was only refreshed by the NEXT snapshot, which erased the
    /// pending edge before any detect saw it: silent event loss). Re-detect
    /// exactly the written positions, repeating while the re-triggered
    /// blocks keep producing new writes. A mutual ping-pong
    /// (`always @(a) b=~b;` / `always @(b) a=~a;`) is then a genuine
    /// zero-delay livelock: bounded by the stall detector
    /// (XEZIM_STALL_LIMIT), which terminates with an attributed report
    /// naming the blocks instead of hanging.
    pub(super) fn drain_edge_exec_rescan(&mut self) {
        if self.edge_exec_wrote.is_empty() {
            return;
        }
        let mut passes: u64 = 0;
        let mut window_state = 0;
        self.edge_rescan_block_hits.clear();
        self.in_edge_rescan = true;
        let prev_phase = self.edge_dispatch_phase;
        self.edge_dispatch_phase = "rescan";
        let mut subset: Vec<usize> = Vec::new();
        while !self.edge_exec_wrote.is_empty() && !self.finished {
            subset.clear();
            std::mem::swap(&mut subset, &mut self.edge_exec_wrote);
            for &p in &subset {
                if p < self.edge_exec_seen.len() {
                    self.edge_exec_seen[p] = false;
                }
            }
            passes += 1;
            if self.stall_limit > 0
                && passes > self.stall_limit
                && !self.fixpoint_window_progressed_u64(&mut passes, &mut window_state)
            {
                self.report_edge_rescan_stall(passes);
                self.abort_run();
                break;
            }
            self.check_edges_inner(Some(&subset), false);
        }
        self.in_edge_rescan = false;
        self.edge_dispatch_phase = prev_phase;
    }

    /// A zero-delay livelock sustained entirely by edge-triggered always
    /// blocks re-triggering each other through blocking writes (no process
    /// ever re-enters the scheduler, so the pid-based stall report cannot
    /// see it). Names the most frequently re-triggered blocks — kind,
    /// file:line, instance scope, sensitivity list — mirroring
    /// `report_zero_delay_stall`'s shape.
    pub(super) fn report_edge_rescan_stall(&mut self, passes: u64) {
        eprintln!(
            "[xezim][error] simulation STALLED at time {} — no progress after {} edge-cascade delta cycles at this timestamp.",
            self.time, passes
        );
        eprintln!(
            "               This is a zero-delay (delta) livelock: edge-sensitive always blocks keep"
        );
        eprintln!(
            "               re-triggering each other at the same timestamp, so simulated time can never move."
        );
        let mut top: Vec<(usize, u64)> = self
            .edge_rescan_block_hits
            .iter()
            .map(|(b, c)| (*b, *c))
            .collect();
        top.sort_by_key(|&(bi, c)| (std::cmp::Reverse(c), bi));
        top.truncate(5);
        if !top.is_empty() {
            eprintln!("               Most frequently re-triggered blocks:");
            for (bi, count) in top {
                let Some(block) = self.edge_blocks.get(bi) else {
                    continue;
                };
                let kind = match block.kind {
                    AlwaysKind::AlwaysFf => "always_ff block",
                    AlwaysKind::AlwaysComb => "always_comb block",
                    AlwaysKind::AlwaysLatch => "always_latch block",
                    AlwaysKind::Always => "always block",
                };
                let mut line = format!("                 {}", kind);
                let scope = if block.scope.is_empty() {
                    None
                } else {
                    Some(block.scope.as_str())
                };
                let src_file = self.scope_src_file(scope);
                if let Some(loc) = self.span_file_line_in(block.stmt.span, src_file) {
                    line.push_str(" at ");
                    line.push_str(&loc);
                }
                if let Some(s) = scope {
                    match self.scope_def_module(Some(s)) {
                        Some(m) if m != self.module.name => {
                            line.push_str(&format!(" ({}, module {})", s, m));
                        }
                        _ => line.push_str(&format!(" ({})", s)),
                    }
                }
                let sens = block
                    .resolved_sensitivities
                    .iter()
                    .map(|si| {
                        let edge = si.edge.print_str();
                        format!("{}{}", edge, self.name_for_id(si.signal_id))
                    })
                    .collect::<Vec<_>>()
                    .join(" or ");
                if !sens.is_empty() {
                    line.push_str(&format!(" — sensitive to @({})", sens));
                }
                line.push_str(&format!(" — ran {} times at this timestamp", count));
                eprintln!("{}", line);
            }
        }
        eprintln!("               Common causes:");
        eprintln!(
            "                 * two always blocks each writing a signal in the other's sensitivity list with no delay"
        );
        eprintln!(
            "                 * a combinational feedback loop expressed through @(...) blocks"
        );
        eprintln!(
            "               Raise or disable the check with XEZIM_STALL_LIMIT=<n> (0 = never stall-check)."
        );
    }

    /// One edge detect+dispatch pass (mode dispatcher). Callers should use
    /// `check_edges`, which additionally drains the §9.2 re-triggers
    /// produced by blocking writes during edge-block execution.
    pub(super) fn check_edges_pass(&mut self) {
        // Time-0 init detect is special (initial values set via non-hot paths
        // vs uninitialized prev → everything "fires"). Run it as a full scan
        // and reset the dirty accumulator so steady-state (time>0) starts clean.
        if (self.dirty_edge || self.dirty_edge_shadow) && self.time == 0 {
            self.check_edges_inner(None, false);
            let positions = std::mem::take(&mut self.changed_edge_pos);
            for &p in &positions {
                if p < self.edge_pos_seen.len() {
                    self.edge_pos_seen[p] = false;
                }
            }
            let mut s = positions;
            s.clear();
            self.changed_edge_pos = s;
            return;
        }
        if self.dirty_edge && !self.dirty_edge_shadow {
            // No edge signal was written and no clock toggled: the lean pass
            // over an empty subset would detect and run nothing. With no
            // event waiter or covergroup it would only count the edge phase
            // and clear the triggered-event list, so do just that.
            if self.changed_edge_pos.is_empty()
                && self.toggled_clock_positions.is_empty()
                && self.event_waiters.is_empty()
                && self.event_waiters.early_woken.is_empty()
                && self.cg_event_waiters.is_empty() && self.cg_member_waiters.is_empty()
                && self.small_edge_pass_ok(&[])
            {
                if self.edge_pass_depth < super::edges::EDGE_PASS_DEPTH_LIMIT && self.event_measure
                {
                    self.event_phase += 1;
                }
                self.event_waiters.toggled_events.clear();
                return;
            }
            // Dirty-driven detect: scan only edge positions that changed since
            // the last detect (written via write_sig!/after_signal_write hooks)
            // plus the clocks that toggled this iter. Merge the toggled clocks
            // into the changed set (deduped), scan that subset, then clear.
            for &cp in &self.toggled_clock_positions {
                if cp < self.edge_pos_seen.len() && !self.edge_pos_seen[cp] {
                    self.edge_pos_seen[cp] = true;
                    self.changed_edge_pos.push(cp);
                }
            }
            let subset = std::mem::take(&mut self.changed_edge_pos);
            self.changed_edge_pos = std::mem::take(&mut self.edge_pos_scratch);
            self.check_edges_inner(Some(&subset), false);
            for &p in &subset {
                if p < self.edge_pos_seen.len() {
                    self.edge_pos_seen[p] = false;
                }
            }
            // A process resumed INSIDE the scan (an edge continuation) may
            // write an edge-sensitive signal; that position is pushed onto
            // the list during the scan. Overwriting the list with the
            // emptied subset dropped it while its `edge_pos_seen` stayed
            // set, so no later write to that signal could ever queue it
            // again: an `always @(sig)` fired once and was dead for the
            // rest of the run. Carry those positions into the next pass.
            let mut pushed_during_scan = std::mem::take(&mut self.changed_edge_pos);
            let mut s = subset;
            s.clear();
            s.extend_from_slice(&pushed_during_scan);
            for &p in &pushed_during_scan {
                if p < self.edge_pos_seen.len() {
                    self.edge_pos_seen[p] = true;
                }
            }
            self.changed_edge_pos = s;
            pushed_during_scan.clear();
            self.edge_pos_scratch = pushed_during_scan;
            return;
        }
        if self.dirty_edge_shadow {
            // Shadow: full scan drives the sim (truth); mark the dirty set
            // (clocks + accumulated writes) so check_edges_inner can assert
            // every FIRING position was captured — validating hook coverage.
            for &cp in &self.toggled_clock_positions {
                if cp < self.edge_pos_seen.len() && !self.edge_pos_seen[cp] {
                    self.edge_pos_seen[cp] = true;
                    self.changed_edge_pos.push(cp);
                }
            }
            self.check_edges_inner(None, true);
            let positions = std::mem::take(&mut self.changed_edge_pos);
            for &p in &positions {
                if p < self.edge_pos_seen.len() {
                    self.edge_pos_seen[p] = false;
                }
            }
            let mut s = positions;
            s.clear();
            self.changed_edge_pos = s;
            return;
        }
        self.check_edges_inner(None, false);
    }
}

#[cfg(test)]
mod wide_snapshot_tests {
    use super::*;

    #[test]
    fn untouched_wide_cells_share_an_implicit_initial_baseline() {
        let mut sim = crate::simulate(
            "module tb; logic [129:0] mem[0:127]; initial $finish; endmodule",
            0,
        )
        .unwrap();
        let id = *sim.signal_name_to_id.get("mem[3]").unwrap();
        assert!(!sim.prev_wide.contains_key(&id));
        assert_eq!(sim.preponed_value_of(id), Value::new(130));
        sim.signal_table[id] = Value::new(130);
        assert!(!sim.check_edge_id(id, EdgeKind::AnyEdge));
        sim.signal_table[id].set_bit(129, LogicBit::Z);
        assert!(sim.check_edge_id(id, EdgeKind::AnyEdge));
        sim.edge_signal_ids.push(id);
        sim.snapshot_edge_signals_full();
        assert!(!sim.check_edge_id(id, EdgeKind::AnyEdge));
        assert_eq!(sim.preponed_value_of(id).get_bit(129), LogicBit::Z);
        assert!(!sim.prev_wide.contains_key(&(id + 1)));
    }
}

#[cfg(test)]
mod nba_mask_tests {
    use super::*;

    /// §10.4.2 and §11.5.1. Compare against individual bit writes across
    /// storage boundaries and with short masks and unknown enable bits.
    #[test]
    fn partial_nba_matches_per_bit_merge() {
        for width in [1, 7, 63, 64, 65, 127, 128, 129, 257] {
            for (lo, hi) in [(-8, -1), (-2, 2), (0, 63), (17, 153), (63, 64), (127, 300)] {
                let mask = bytecode_runtime::nba_range_mask(width, lo, hi);
                for bit in 0..width as usize {
                    assert_eq!(mask.get_bit_code(bit), u8::from((lo..=hi).contains(&(bit as i64))));
                }
            }
            for mask_width in [width, width / 2 + 1, width + 3] {
                let mut live = Value::zero(width);
                let mut val = Value::zero(width);
                let mut mask = Value::zero(mask_width);
                for bit in 0..width as usize {
                    live.set_bit_code(bit, (bit % 4) as u8);
                    val.set_bit_code(bit, 3 - (bit % 4) as u8);
                    mask.set_bit_code(bit, ((bit / 5) % 4) as u8);
                }
                let mut expected = live.clone();
                for bit in 0..mask_width.min(width) as usize {
                    if mask.get_bit_code(bit) == 1 {
                        expected.set_bit_code(bit, val.get_bit_code(bit));
                    }
                }
                Simulator::merge_nba_mask(&mut live, &val, &mask);
                assert_eq!(live, expected, "width={width} mask={mask_width}");
            }
        }
    }
}
