//! VPI statement objects (IEEE 1800-2023 §37.60 to §37.79) and the statement
//! a `cbStmt` callback watches (§38.36.1.1).
//!
//! The model keeps one table of the statements of each procedure in the
//! source, shared by the instances of its module. An object for a statement
//! of one instance is made when an application asks for it. A named block is
//! a scope, so its handle is the scope's.
use super::vpi_model::{MObj, MRef, NONE, OData, SKind, VpiModel, c};
use super::*;
use crate::ast::Span;
use libc::c_int;

/// A statement of the source.
pub(super) struct StmtDecl {
    pub ty: c_int,
    pub file: u32,
    pub line: u32,
    /// Start of its source span.
    pub start: u32,
    /// The name of a named block.
    pub name: String,
    /// The statements directly inside it, `StmtDecl` indices.
    pub kids: Vec<u32>,
}

/// The `vpi*` type of a statement, `None` for a declaration and for the
/// markers the simulator puts between statements.
pub(super) fn stmt_type(s: &Statement) -> Option<c_int> {
    use crate::ast::stmt::{AssertionKind, ProceduralContinuous as P, TimingControl};
    Some(match &s.kind {
        StatementKind::BlockingAssign { .. } | StatementKind::NonblockingAssign { .. } => 3,
        StatementKind::SeqBlock { name: None, .. } => 4,
        StatementKind::SeqBlock { .. } => c::NAMED_BEGIN,
        StatementKind::ParBlock { name: None, .. } => 18,
        StatementKind::ParBlock { .. } => c::NAMED_FORK,
        StatementKind::Case { .. } | StatementKind::RandCase { .. } => 5,
        StatementKind::Disable(_) => 12,
        StatementKind::TimingControl {
            control: TimingControl::Delay(_),
            ..
        } => 11,
        StatementKind::TimingControl { .. } => 13,
        StatementKind::EventTrigger { .. } => 14,
        StatementKind::For { .. } => 15,
        StatementKind::Forever { .. } => 17,
        StatementKind::If { else_stmt, .. } => 22 + c_int::from(else_stmt.is_some()),
        StatementKind::Null => 38,
        StatementKind::Repeat { .. } => 51,
        StatementKind::Wait { .. } => 69,
        StatementKind::While { .. } => 70,
        StatementKind::DoWhile { .. } => 670,
        StatementKind::WaitFork => 672,
        StatementKind::DisableFork => 673,
        StatementKind::Foreach { .. } => 675,
        StatementKind::Break => 684,
        StatementKind::Continue => 685,
        StatementKind::Return(_) => 691,
        StatementKind::Assertion(a) if !a.is_property => match a.kind {
            AssertionKind::Assert => 665,
            AssertionKind::Assume => 694,
            AssertionKind::Cover => 695,
        },
        StatementKind::Assertion(a) => match a.kind {
            AssertionKind::Assert => c::ASSERT,
            AssertionKind::Assume => c::ASSUME,
            AssertionKind::Cover => c::COVER,
        },
        StatementKind::ProceduralContinuous(p) => match p {
            P::Assign { .. } => 2,
            P::Deassign(_) => 9,
            P::Force { .. } => 16,
            P::Release(_) => 50,
        },
        StatementKind::Expr(e) => match &e.kind {
            ExprKind::SystemCall(d) if d.name.starts_with("$__xz") => return None,
            ExprKind::SystemCall(_) => 57,
            ExprKind::Call { .. } => 60,
            // `i++;` assigns (§11.4.2).
            _ => 3,
        },
        _ => return None,
    })
}

/// The name of a statement type, for `vpi_get_str(vpiType)`.
pub(super) fn stmt_type_name(ty: c_int) -> Option<&'static str> {
    Some(match ty {
        2 => "vpiAssignStmt",
        3 => "vpiAssignment",
        4 => "vpiBegin",
        5 => "vpiCase",
        9 => "vpiDeassign",
        11 => "vpiDelayControl",
        12 => "vpiDisable",
        13 => "vpiEventControl",
        14 => "vpiEventStmt",
        15 => "vpiFor",
        16 => "vpiForce",
        17 => "vpiForever",
        18 => "vpiFork",
        22 => "vpiIf",
        23 => "vpiIfElse",
        38 => "vpiNullStmt",
        50 => "vpiRelease",
        51 => "vpiRepeat",
        57 => "vpiSysTaskCall",
        60 => "vpiTaskCall",
        69 => "vpiWait",
        70 => "vpiWhile",
        665 => "vpiImmediateAssert",
        670 => "vpiDoWhile",
        672 => "vpiWaitFork",
        673 => "vpiDisableFork",
        675 => "vpiForeachStmt",
        684 => "vpiBreak",
        685 => "vpiContinue",
        691 => "vpiReturnStmt",
        694 => "vpiImmediateAssume",
        695 => "vpiImmediateCover",
        _ => return None,
    })
}

const BEGIN: c_int = 4;
const FORK: c_int = 18;
const CASE: c_int = 5;
const IF_ELSE: c_int = 23;

fn is_block(ty: c_int) -> bool {
    matches!(ty, BEGIN | FORK | c::NAMED_BEGIN | c::NAMED_FORK)
}

/// Add `s` and the statements inside it to `out`. `loc` gives the file and
/// line of a span.
pub(super) fn declare(
    s: &Statement,
    out: &mut Vec<StmtDecl>,
    loc: &mut dyn FnMut(Span) -> (u32, u32),
) -> u32 {
    let Some(ty) = stmt_type(s) else {
        return NONE;
    };
    let mut kids = Vec::new();
    // An assertion's action blocks are not statements of the procedure.
    if !matches!(s.kind, StatementKind::Assertion(_)) {
        crate::should_fail_lint::for_each_child_stmt(s, &mut |k| {
            let k = declare(k, out, loc);
            if k != NONE {
                kids.push(k);
            }
        });
    }
    let name = match &s.kind {
        StatementKind::SeqBlock { name: Some(n), .. }
        | StatementKind::ParBlock { name: Some(n), .. } => n.name.clone(),
        _ => String::new(),
    };
    let (file, line) = loc(s.span);
    out.push(StmtDecl {
        ty,
        file,
        line,
        start: s.span.start,
        name,
        kids,
    });
    out.len() as u32 - 1
}

/// The object of statement `decl` written directly in `scope`; `parent` is
/// the process or statement object around it.
fn stmt_obj(m: &mut VpiModel, scope: u32, decl: u32, parent: u32) -> Option<MRef> {
    let d = m.stmts.get(decl as usize)?;
    if !d.name.is_empty() {
        let child = m.scopes[scope as usize]
            .children
            .iter()
            .copied()
            .find(|&s| m.scopes[s as usize].name == d.name);
        if let Some(s) = child {
            m.block_stmts.insert(s, decl);
            return Some(MRef::Scope(s));
        }
    }
    let (type_code, file, line) = (d.ty, d.file, d.line);
    Some(MRef::Obj(m.memo_obj((9, scope, decl), |_| MObj {
        type_code,
        name: String::new(),
        full: String::new(),
        scope,
        parent,
        file,
        line,
        d: OData::Stmt(decl),
    })))
}

/// The statement of process `o`.
pub(super) fn process_stmt(m: &mut VpiModel, o: u32) -> Option<MRef> {
    let ob = &m.objs[o as usize];
    let OData::Process { body, .. } = ob.d else {
        return None;
    };
    stmt_obj(m, ob.scope, body, o)
}

/// `vpi_handle(vpiStmt | vpiElseStmt, statement)`: the statement a loop, a
/// condition or a timing control runs.
pub(super) fn inner_stmt(m: &mut VpiModel, o: u32, other: bool) -> Option<MRef> {
    let ob = &m.objs[o as usize];
    let OData::Stmt(decl) = ob.d else {
        return None;
    };
    let d = &m.stmts[decl as usize];
    if is_block(d.ty) || d.ty == CASE || (other && d.ty != IF_ELSE) {
        return None;
    }
    let kid = *d.kids.get(usize::from(other))?;
    stmt_obj(m, ob.scope, kid, o)
}

/// `vpi_iterate(vpiStmt, object)`: the statements of a block, those of the
/// items of a `case`, or the one statement of a process.
pub(super) fn obj_stmts(m: &mut VpiModel, o: u32) -> Vec<MRef> {
    let ob = &m.objs[o as usize];
    let scope = ob.scope;
    let OData::Stmt(decl) = ob.d else {
        return process_stmt(m, o).into_iter().collect();
    };
    let d = &m.stmts[decl as usize];
    if !is_block(d.ty) && d.ty != CASE {
        return Vec::new();
    }
    d.kids
        .clone()
        .into_iter()
        .filter_map(|k| stmt_obj(m, scope, k, o))
        .collect()
}

/// `vpi_iterate(vpiStmt, scope)`: the statements of a named block.
pub(super) fn scope_stmts(m: &mut VpiModel, s: u32) -> Vec<MRef> {
    let Some(decl) = block_decl(m, s) else {
        return Vec::new();
    };
    m.stmts[decl as usize]
        .kids
        .clone()
        .into_iter()
        .filter_map(|k| stmt_obj(m, s, k, NONE))
        .collect()
}

/// The statement of named block `s`, found from the procedures of the scopes
/// around it when no statement handle led to it.
fn block_decl(m: &mut VpiModel, s: u32) -> Option<u32> {
    if let Some(&d) = m.block_stmts.get(&s) {
        return Some(d);
    }
    let sc = &m.scopes[s as usize];
    if !matches!(sc.kind, SKind::NamedBegin | SKind::NamedFork) || sc.parent == NONE {
        return None;
    }
    let parent = sc.parent;
    let name = sc.name.clone();
    let roots: Vec<u32> = match block_decl(m, parent) {
        Some(d) => m.stmts[d as usize].kids.clone(),
        None => m.scopes[parent as usize]
            .members
            .iter()
            .filter_map(|&o| match m.objs[o as usize].d {
                OData::Process { body, .. } => Some(body),
                _ => None,
            })
            .collect(),
    };
    let mut todo = roots;
    while let Some(d) = todo.pop() {
        let Some(st) = m.stmts.get(d as usize) else {
            continue;
        };
        if st.name == name {
            m.block_stmts.insert(s, d);
            return Some(d);
        }
        // Another named block is a scope of its own.
        if st.name.is_empty() {
            todo.extend(&st.kids);
        }
    }
    None
}

/// The statement a `cbStmt` callback waits for.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct StmtTarget {
    /// The scope its process runs in.
    scope: String,
    /// Its span start and type. A block runs with its first statement.
    start: u32,
    ty: c_int,
}

/// The target for a `cbStmt` on handle `h`, `None` when it is no statement.
pub(super) fn stmt_target(sim: &mut Simulator, h: &VpiHandle) -> Option<StmtTarget> {
    vpi_model::with_model(sim, |m, _| {
        let (scope, mut decl) = match h.kind {
            VpiKind::Obj => match m.objs.get(h.signal_id)?.d {
                OData::Stmt(d) => (m.objs[h.signal_id].scope, d),
                _ => return None,
            },
            VpiKind::Scope if h.signal_id < m.scopes.len() => {
                let s = h.signal_id as u32;
                (s, block_decl(m, s)?)
            }
            _ => return None,
        };
        // Table 38-6: a block's callback comes before any of its statements.
        while is_block(m.stmts[decl as usize].ty) {
            match m.stmts[decl as usize].kids.first() {
                Some(&k) => decl = k,
                None => break,
            }
        }
        // The instance or generate block around it.
        let mut s = scope;
        while matches!(
            m.scopes[s as usize].kind,
            SKind::NamedBegin | SKind::NamedFork
        ) {
            s = m.scopes[s as usize].parent;
        }
        let d = &m.stmts[decl as usize];
        Some(StmtTarget {
            scope: m.scopes[s as usize]
                .flat_prefix
                .trim_end_matches('.')
                .to_string(),
            start: d.start,
            ty: d.ty,
        })
    })
    .flatten()
}

impl StmtTarget {
    /// Whether `stmt`, about to run in `scope`, is the one waited for.
    pub(super) fn is(&self, stmt: &Statement, scope: &str) -> bool {
        stmt.span.start == self.start && scope == self.scope && stmt_type(stmt) == Some(self.ty)
    }
}
