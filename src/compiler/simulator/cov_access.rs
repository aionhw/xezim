//! Coverage access during a run (IEEE 1800-2023 §40.3): `$coverage_control`,
//! `$coverage_get_max`, `$coverage_get`, `$coverage_merge` and
//! `$coverage_save`, and the same operations of `vpi_control` (§40.5.3).
//!
//! Statement and toggle coverage read the code coverage counters
//! (`code_cov.rs`), so they exist in a run that collects those kinds
//! (`--code-coverage`). Assertion coverage counts the assertion statements
//! of the instances' procedures and module items, covered once one has
//! passed. FSM state coverage counts the states of the machines that
//! `--code-coverage=fsm` finds.
//!
//! The counters themselves always run. Stopping, resetting and merging keep
//! an adjustment per item instead (`Adjust`), so the code that counts pays
//! nothing for this module.
use super::*;
use crate::ast::stmt::AssertionStatement;
use libc::c_int;

// `SV_COV_*` (§40.3.1).
const START: i64 = 0;
const STOP: i64 = 1;
const RESET: i64 = 2;
const CHECK: i64 = 3;
const SCOPE_MODULE: i64 = 10;
const SCOPE_HIER: i64 = 11;
const OVERFLOW: i64 = -2;
const ERROR: i64 = -1;
const NOCOV: i64 = 0;
const OK: i64 = 1;
const PARTIAL: i64 = 2;

// Annex M: `vpi_control` operations and coverage types.
const VPI_COVERAGE_START: c_int = 750;
const VPI_COVERAGE_MERGE: c_int = 754;
const VPI_COVERAGE_SAVE: c_int = 755;
const VPI_ASSERT_COVERAGE: c_int = 760;

/// Whether a `vpi_get` property is one of the `vpi*Coverage` types.
pub(super) fn is_coverage_type(property: c_int) -> bool {
    CovType::from_vpi(property).is_some()
}

/// First bytes of a file `$coverage_save` writes.
const SAVE_MAGIC: &[u8; 8] = b"XEZCOV\x001";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CovType {
    Assertion,
    FsmState,
    Statement,
    Toggle,
}

impl CovType {
    /// A `SV_COV_*` coverage type.
    fn from_sv(v: i64) -> Option<Self> {
        Some(match v {
            20 => CovType::Assertion,
            21 => CovType::FsmState,
            22 => CovType::Statement,
            23 => CovType::Toggle,
            _ => return None,
        })
    }

    /// A `vpi*Coverage` property: the same types in the same order.
    fn from_vpi(v: c_int) -> Option<Self> {
        Self::from_sv(i64::from(v.checked_sub(VPI_ASSERT_COVERAGE)?) + 20)
    }
}

/// How the count of one item differs from its running counter.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Adjust {
    /// Counts made before the last reset or while stopped.
    discard: u64,
    /// The counter when collection stopped.
    stopped: Option<u64>,
    /// Counts merged from saved coverage.
    merged: u64,
}

impl Adjust {
    fn value(&self, raw: u64) -> u64 {
        self.stopped
            .unwrap_or(raw)
            .saturating_sub(self.discard)
            .saturating_add(self.merged)
    }

    fn control(&mut self, op: i64, raw: u64) {
        match op {
            STOP => {
                self.stopped.get_or_insert(raw);
            }
            START => {
                if let Some(at) = self.stopped.take() {
                    self.discard = self.discard.saturating_add(raw.saturating_sub(at));
                }
            }
            _ => {
                self.discard = self.stopped.unwrap_or(raw);
                self.merged = 0;
            }
        }
    }
}

/// One assertion statement of an instance.
#[derive(serde::Serialize, serde::Deserialize)]
struct AssertItem {
    /// The scope its procedure runs in, and the statement's position.
    scope: String,
    start: usize,
    passed: u64,
}

/// The state behind the coverage access functions.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct CovAccess {
    asserts: Vec<AssertItem>,
    #[serde(skip)]
    index: HashMap<(String, usize), usize>,
    /// Adjustments by item, empty until one is needed.
    statement: Vec<Adjust>,
    toggle: Vec<Adjust>,
    assertion: Vec<Adjust>,
}

impl CovAccess {
    fn adjusts(&mut self, ty: CovType, n: usize) -> &mut Vec<Adjust> {
        let v = match ty {
            CovType::Statement => &mut self.statement,
            CovType::Toggle => &mut self.toggle,
            _ => &mut self.assertion,
        };
        if v.len() < n {
            v.resize(n, Adjust::default());
        }
        v
    }

    fn adjust(&self, ty: CovType, item: usize) -> Adjust {
        let v = match ty {
            CovType::Statement => &self.statement,
            CovType::Toggle => &self.toggle,
            _ => &self.assertion,
        };
        v.get(item).copied().unwrap_or_default()
    }

    /// The reported count of code coverage statement `item`.
    pub(super) fn statement_count(&self, item: usize, raw: u64) -> u64 {
        self.adjust(CovType::Statement, item).value(raw)
    }

    /// The reported count of toggle counter `item` (see `toggle_counters`).
    pub(super) fn toggle_count(&self, item: usize, raw: u32) -> u32 {
        let v = self.adjust(CovType::Toggle, item).value(u64::from(raw));
        v.min(u64::from(u32::MAX)) as u32
    }
}

/// What `$coverage_save` writes for a design: the counts of every item, by
/// coverage type.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedCoverage {
    design: u64,
    statement: Option<Vec<u64>>,
    toggle: Option<Vec<u64>>,
    assertion: Option<Vec<u64>>,
}

impl SavedCoverage {
    fn slot(&mut self, ty: CovType) -> Option<&mut Option<Vec<u64>>> {
        match ty {
            CovType::Statement => Some(&mut self.statement),
            CovType::Toggle => Some(&mut self.toggle),
            CovType::Assertion => Some(&mut self.assertion),
            CovType::FsmState => None,
        }
    }

    fn read(path: &std::path::Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let body = bytes.strip_prefix(SAVE_MAGIC.as_slice())?;
        bincode::serde::decode_from_slice(body, xezim_core::xez_bincode_decode_config())
            .ok()
            .map(|(v, _)| v)
    }

    fn write(&self, path: &std::path::Path) -> std::io::Result<()> {
        let body = bincode::serde::encode_to_vec(self, xezim_core::xez_bincode_config())
            .map_err(std::io::Error::other)?;
        std::fs::write(path, [SAVE_MAGIC.as_slice(), &body].concat())
    }
}

/// The file a coverage name stands for.
fn saved_path(name: &str) -> std::path::PathBuf {
    format!("{name}.xezcov").into()
}

/// The instance paths a call selects.
type Instances = std::collections::BTreeSet<String>;

impl Simulator {
    /// List the assertion statements of the procedures and module items, for
    /// a design that can ask for assertion coverage. Runs before any block
    /// is lowered.
    pub(super) fn cov_access_collect(&mut self) {
        if !self.cov_access_on {
            return;
        }
        // Instances share their source statements: walk each once.
        let mut memo: HashMap<usize, Vec<usize>> = HashMap::default();
        let mut found: Vec<(String, usize)> = Vec::new();
        let mut add = |scope: String, stmt: &Statement| {
            let starts = memo.entry(stmt as *const _ as usize).or_insert_with(|| {
                let mut v = Vec::new();
                crate::should_fail_lint::for_each_stmt(stmt, &mut |s| {
                    if let StatementKind::Assertion(a) = &s.kind {
                        v.push(Self::cov_assert_start(a));
                    }
                });
                v
            });
            found.extend(starts.iter().map(|&start| (scope.clone(), start)));
        };
        let m = &self.module;
        for b in m.initial_blocks.iter().chain(&m.program_initial_blocks) {
            add(b.scope.clone(), &b.stmt);
        }
        for b in &m.always_blocks {
            add(b.scope.clone(), &b.stmt);
        }
        let pending = |prefix: &str, gen_scope: &str| {
            format!("{prefix}{gen_scope}")
                .trim_end_matches('.')
                .to_string()
        };
        for b in &m.pending_initial {
            add(pending(&b.ctx.prefix, &b.gen_scope), &b.source);
        }
        for b in &m.pending_always {
            add(pending(&b.ctx.prefix, &b.gen_scope), &b.source);
        }
        for d in &self.deferred_always {
            match d {
                DeferredAlways::Eager(b) => add(b.scope.clone(), &b.stmt),
                DeferredAlways::Lazy { lazy, .. } => {
                    let b = &lazy.src;
                    add(pending(&b.ctx.prefix, &b.gen_scope), &b.source);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        self.cov_access.asserts = found
            .into_iter()
            .map(|(scope, start)| AssertItem {
                scope,
                start,
                passed: 0,
            })
            .collect();
    }

    fn cov_assert_start(a: &AssertionStatement) -> usize {
        a.span.start as usize
    }

    /// The assertion at `start`, running in `scope`, passed.
    #[cold]
    #[inline(never)]
    pub(super) fn cov_assert_passed(&mut self, scope: &str, start: usize) {
        let c = &mut *self.cov_access;
        if c.index.is_empty() {
            c.index = c
                .asserts
                .iter()
                .enumerate()
                .map(|(i, a)| ((a.scope.clone(), a.start), i))
                .collect();
        }
        if let Some(&i) = c.index.get(&(scope.to_string(), start)) {
            c.asserts[i].passed += 1;
        }
    }

    /// The instance a procedure's scope belongs to.
    fn cov_instance_of(&self, scope: &str) -> String {
        let mut path = scope;
        while !path.is_empty() && self.instance_by_path(path).is_none() {
            path = path.rsplit_once('.').map_or("", |(p, _)| p);
        }
        path.to_string()
    }

    /// The items of a coverage type in `inst`, with their running counters.
    /// A statement or an assertion is one counter, a toggling bit two (its
    /// rises and its falls), numbered as `toggle_counters` lists them.
    fn cov_items(&self, ty: CovType, inst: &Instances) -> Vec<(usize, u64)> {
        match ty {
            CovType::Assertion => self
                .cov_access
                .asserts
                .iter()
                .enumerate()
                .filter(|(_, a)| inst.contains(&self.cov_instance_of(&a.scope)))
                .map(|(i, a)| (i, a.passed))
                .collect(),
            CovType::Statement => self
                .code_cov
                .as_ref()
                .map(|c| c.statement_counters(inst, &self.code_cov_hits))
                .unwrap_or_default(),
            CovType::Toggle => self
                .code_cov
                .as_ref()
                .map(|c| c.toggle_counters(inst))
                .unwrap_or_default(),
            CovType::FsmState => self
                .code_cov
                .as_ref()
                .map(|c| c.fsm_state_counters(inst, &self.code_cov_hits))
                .unwrap_or_default(),
        }
    }

    /// Whether instance `path` can have coverage of a type: `CHECK`.
    fn cov_available(&self, ty: CovType, path: &str) -> bool {
        match ty {
            CovType::Assertion => true,
            CovType::FsmState | CovType::Statement | CovType::Toggle => {
                let kind = match ty {
                    CovType::FsmState => code_cov::KIND_FSM_STATE,
                    CovType::Toggle => code_cov::KIND_TOGGLE,
                    _ => code_cov::KIND_STATEMENT,
                };
                self.code_cov
                    .as_ref()
                    .is_some_and(|c| c.collects(kind, &self.module, path))
            }
        }
    }

    /// §40.3.2.1 for the selected instances; `op` is a `SV_COV_*` control.
    fn cov_control(&mut self, op: i64, ty: CovType, inst: &Instances) -> i64 {
        let items = self.cov_items(ty, inst);
        if matches!(op, START | STOP | RESET) {
            let n = items.iter().map(|(i, _)| i + 1).max().unwrap_or(0);
            let adjusts = self.cov_access.adjusts(ty, n);
            for &(i, raw) in &items {
                adjusts[i].control(op, raw);
            }
        }
        if matches!(op, STOP | RESET) {
            return OK;
        }
        let available = inst.iter().filter(|p| self.cov_available(ty, p)).count();
        if items.is_empty() {
            NOCOV
        } else if available == inst.len() {
            OK
        } else {
            PARTIAL
        }
    }

    /// §40.3.2.2 (`max`) and §40.3.2.3: the coverable and covered items.
    fn cov_number(&self, ty: CovType, inst: &Instances, max: bool) -> i64 {
        let items = self.cov_items(ty, inst);
        let hit = |&(i, raw): &(usize, u64)| self.cov_access.adjust(ty, i).value(raw) > 0;
        let n = match ty {
            // A bit is covered once it has been both 0 and 1.
            CovType::Toggle if max => items.len() / 2,
            CovType::Toggle => items.chunks(2).filter(|b| b.iter().any(hit)).count(),
            _ if max => items.len(),
            _ => items.iter().filter(|i| hit(i)).count(),
        };
        i32::try_from(n).map_or(OVERFLOW, i64::from)
    }

    fn cov_all_instances(&self) -> Instances {
        self.module
            .instances
            .iter()
            .map(|i| i.path.to_string())
            .chain((!self.root_is_multi_top()).then(String::new))
            .collect()
    }

    /// The instances of `roots`, with everything below them for
    /// `SV_COV_HIER`.
    fn cov_select(&self, hier: bool, roots: Instances) -> Instances {
        if !hier {
            return roots;
        }
        self.cov_all_instances()
            .into_iter()
            .filter(|p| {
                let mut at = p.as_str();
                loop {
                    if roots.contains(at) {
                        return true;
                    }
                    if at.is_empty() {
                        return false;
                    }
                    at = at.rsplit_once('.').map_or("", |(up, _)| up);
                }
            })
            .collect()
    }

    /// The instances of module definition `name`.
    fn cov_instances_named(&self, name: &str) -> Instances {
        let top = (!self.root_is_multi_top() && self.module.name == name).then(String::new);
        self.module
            .instances
            .iter()
            .filter(|i| i.def_name == name)
            .map(|i| i.path.to_string())
            .chain(top)
            .collect()
    }

    /// The scope arguments of a call: a definition name (a string) or an
    /// instance (a hierarchical name, `$root` for the design). `None` when
    /// they select nothing.
    fn cov_scope_args(&mut self, scope: i64, arg: &Expression) -> Option<Instances> {
        let hier = match scope {
            SCOPE_MODULE => false,
            SCOPE_HIER => true,
            _ => return None,
        };
        let named = match &arg.kind {
            ExprKind::SystemCall(call) if call.name == "$root" => {
                return Some(self.cov_all_instances());
            }
            ExprKind::Ident(h) => {
                let root = h.path.first().is_some_and(|s| s.name.name == "$root");
                if root && h.path.len() == 1 {
                    return Some(if hier {
                        self.cov_all_instances()
                    } else {
                        self.cov_select(false, [String::new()].into())
                    });
                }
                // `$root.top.u` names the instance `u` from the top.
                let rooted = root
                    || matches!(h.root, Some(crate::ast::expr::HierRoot::Root));
                if rooted {
                    let mut names: Vec<&str> =
                        h.path.iter().map(|s| s.name.name.as_str()).collect();
                    if names.first() == Some(&"$root") {
                        names.remove(0);
                    }
                    if !self.root_is_multi_top() && names.first() == Some(&self.module.name.as_str()) {
                        names.remove(0);
                    }
                    let path = names.join(".");
                    (path.is_empty() || self.instance_by_path(&path).is_some()).then_some(path)
                } else {
                    self.assert_ctl_target(arg)
                        .filter(|p| p.is_empty() || self.instance_by_path(p.as_str()).is_some())
                }
            }
            _ => None,
        };
        let roots: Instances = match named {
            Some(path) => [path].into(),
            None => {
                let name = self.system_string_arg(arg);
                self.cov_instances_named(&name)
            }
        };
        (!roots.is_empty()).then(|| self.cov_select(hier, roots))
    }

    /// The counts of every item of a type, or `None` when it has no items.
    fn cov_counts(&self, ty: CovType) -> Option<Vec<u64>> {
        let items = self.cov_items(ty, &self.cov_all_instances());
        let n = items.iter().map(|(i, _)| i + 1).max()?;
        let mut out = vec![0; n];
        for (i, raw) in items {
            out[i] = self.cov_access.adjust(ty, i).value(raw);
        }
        Some(out)
    }

    /// §40.3.2.5. Each name is a file that holds one count list per type.
    fn cov_save(&self, ty: CovType, name: &str) -> i64 {
        let Some(counts) = self.cov_counts(ty) else {
            return NOCOV;
        };
        if name.is_empty() {
            return ERROR;
        }
        let path = saved_path(name);
        let design = self.design_digest();
        let mut saved = SavedCoverage::read(&path)
            .filter(|s| s.design == design)
            .unwrap_or_default();
        saved.design = design;
        if let Some(slot) = saved.slot(ty) {
            *slot = Some(counts);
        }
        if let Err(e) = saved.write(&path) {
            eprintln!("[COV] cannot save coverage to {}: {e}", path.display());
            // §40.3.2.5: no partly written entry stays.
            let _ = std::fs::remove_file(&path);
            return ERROR;
        }
        OK
    }

    /// §40.3.2.4: add saved counts to this run's.
    fn cov_merge(&mut self, ty: CovType, name: &str) -> i64 {
        let Some(mut saved) =
            SavedCoverage::read(&saved_path(name)).filter(|s| s.design == self.design_digest())
        else {
            return ERROR;
        };
        let Some(counts) = saved.slot(ty).and_then(Option::take) else {
            return NOCOV;
        };
        if self.cov_counts(ty).map(|c| c.len()) != Some(counts.len()) {
            return ERROR;
        }
        let adjusts = self.cov_access.adjusts(ty, counts.len());
        for (a, n) in adjusts.iter_mut().zip(counts) {
            a.merged = a.merged.saturating_add(n);
        }
        OK
    }

    /// One `$coverage_*` call.
    pub(super) fn coverage_access(&mut self, name: &str, args: &[Expression]) -> Value {
        let result = self.coverage_access_result(name, args).unwrap_or(ERROR);
        let mut v = Value::from_u64(result as u32 as u64, 32);
        v.is_signed = true;
        v
    }

    fn coverage_access_result(&mut self, name: &str, args: &[Expression]) -> Option<i64> {
        let int = |sim: &mut Self, i: usize| sim.eval_expr(args.get(i)?).to_i64();
        match name {
            "$coverage_control" => {
                let op = int(self, 0).filter(|op| (START..=CHECK).contains(op))?;
                let ty = CovType::from_sv(int(self, 1)?)?;
                let scope = int(self, 2)?;
                let inst = self.cov_scope_args(scope, args.get(3)?)?;
                Some(self.cov_control(op, ty, &inst))
            }
            "$coverage_get_max" | "$coverage_get" => {
                let ty = CovType::from_sv(int(self, 0)?)?;
                let scope = int(self, 1)?;
                let inst = self.cov_scope_args(scope, args.get(2)?)?;
                Some(self.cov_number(ty, &inst, name == "$coverage_get_max"))
            }
            _ => {
                let ty = CovType::from_sv(int(self, 0)?)?;
                let file = self.system_string_arg(args.get(1)?);
                Some(if name == "$coverage_save" {
                    self.cov_save(ty, &file)
                } else {
                    self.cov_merge(ty, &file)
                })
            }
        }
    }

    /// `vpi_get(<coverageType>, instance_handle)` (§40.5.2): the covered
    /// items of the instance.
    pub(super) fn vpi_instance_coverage(&self, property: c_int, h: &VpiHandle) -> Option<c_int> {
        let ty = CovType::from_vpi(property)?;
        let path = self.cov_vpi_instance(h)?;
        Some(self.cov_number(ty, &[path].into(), false) as c_int)
    }

    fn cov_vpi_instance(&self, h: &VpiHandle) -> Option<String> {
        if h.kind != VpiKind::Module {
            return None;
        }
        match usize::try_from(h.inst_idx) {
            Err(_) => Some(String::new()),
            Ok(i) => self.module.instances.get(i).map(|i| i.path.to_string()),
        }
    }

    /// The items of the assertion a handle names, as `cov_items` numbers
    /// them.
    fn cov_vpi_assertion(&self, r: &vpi_assert::AssertRef) -> Vec<(usize, u64)> {
        let scope = self.vpi_assert_rel_scope(r);
        self.cov_access
            .asserts
            .iter()
            .enumerate()
            .filter(|(_, a)| a.scope == scope && a.start == r.span_key)
            .map(|(i, a)| (i, a.passed))
            .collect()
    }
}

/// Backend of the coverage operations of `vpi_control` (§40.5.3), called
/// from `src/vpi_printf_shim.c`. `arg` is an instance or assertion handle, or
/// the name of a save or merge. Returns 1 when the operation succeeded.
///
/// # Safety
/// `arg` must be a VPI handle or, for a save or merge, a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_vpi_control_coverage(
    op: c_int,
    coverage_type: c_int,
    arg: *mut libc::c_void,
) -> c_int {
    let done = try_active_sim("vpi_control", |sim| -> Result<c_int, &'static str> {
        let ty = CovType::from_vpi(coverage_type).ok_or("unknown coverage type")?;
        if matches!(op, VPI_COVERAGE_MERGE | VPI_COVERAGE_SAVE) {
            if arg.is_null() {
                return Err("needs a coverage name");
            }
            // SAFETY: the caller's contract.
            let name = unsafe { std::ffi::CStr::from_ptr(arg.cast::<libc::c_char>()) }
                .to_string_lossy()
                .into_owned();
            let r = if op == VPI_COVERAGE_SAVE {
                sim.cov_save(ty, &name)
            } else {
                sim.cov_merge(ty, &name)
            };
            return match r {
                OK => Ok(1),
                NOCOV => Err("no coverage of this type"),
                _ => Err("the coverage data could not be written or read"),
            };
        }
        let control = i64::from(op - VPI_COVERAGE_START);
        let h = vpi_lookup(arg).ok_or("needs an instance or assertion handle")?;
        if let Some(path) = sim.cov_vpi_instance(&h) {
            return match sim.cov_control(control, ty, &[path].into()) {
                NOCOV => Err("no coverage of this type in the instance"),
                _ => Ok(1),
            };
        }
        let (_, r) = vpi_model::assert_ref(sim, &h).ok_or("needs an instance or assertion handle")?;
        if ty != CovType::Assertion {
            return Err("an assertion has assertion coverage only");
        }
        let items = sim.cov_vpi_assertion(&r);
        let Some(n) = items.iter().map(|(i, _)| i + 1).max() else {
            return Err("no coverage of this assertion");
        };
        if control != CHECK {
            let adjusts = sim.cov_access.adjusts(ty, n);
            for (i, raw) in items {
                adjusts[i].control(control, raw);
            }
        }
        Ok(1)
    });
    match done {
        Some(Ok(n)) => n,
        Some(Err(msg)) => {
            vpi_error(vpi::ERROR, format!("vpi_control({op}): {msg}"));
            0
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::{Adjust, RESET, START, STOP};

    #[test]
    fn counts_made_while_stopped_or_before_a_reset_do_not_show() {
        let mut a = Adjust::default();
        assert_eq!(a.value(3), 3);
        a.control(STOP, 3);
        a.control(STOP, 5);
        assert_eq!(a.value(9), 3);
        a.control(START, 9);
        a.control(START, 10);
        assert_eq!(a.value(10), 4);
        a.merged = 2;
        assert_eq!(a.value(10), 6);
        a.control(RESET, 10);
        assert_eq!(a.value(10), 0);
        a.control(STOP, 12);
        a.control(RESET, 15);
        a.control(START, 15);
        assert_eq!(a.value(16), 1);
    }
}
