//! What a `disable` names (IEEE 1800-2023 §9.6.2, §23.6, §23.8): the scopes of
//! every definition, with its named blocks, subroutines and instances.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind<'a> {
    Definition,
    /// A class, subroutine, generate block, or an unnamed block or loop that
    /// declares something.
    Scope,
    Block,
    Fork,
    /// An instance of the named definition.
    Instance(&'a str),
}

struct Scope<'a> {
    name: Option<&'a str>,
    parent: Option<usize>,
    kind: Kind<'a>,
    /// An unnamed `fork` that declares nothing: labels in it belong to the
    /// scope around it (§9.3.4).
    transparent: bool,
    children: Vec<usize>,
}

#[derive(Default)]
pub(super) struct DisableScopes<'a> {
    scopes: Vec<Scope<'a>>,
    definitions: Vec<usize>,
    /// Each `disable` with the scope that holds it.
    disables: Vec<(usize, &'a HierarchicalIdentifier)>,
}

impl<'a> DisableScopes<'a> {
    pub(super) fn new(defs: &[&'a SourceDefinition]) -> Self {
        let mut s = Self::default();
        for def in defs {
            match def {
                SourceDefinition::Module(m) => s.definition(&m.name.name, &m.items),
                SourceDefinition::Interface(m) => s.definition(&m.name.name, &m.items),
                SourceDefinition::Program(m) => s.definition(&m.name.name, &m.items),
                SourceDefinition::Class(c) => {
                    let root = s.add(None, None, Kind::Definition);
                    s.class(c, root);
                }
                SourceDefinition::Package(p) => {
                    use xezim_core::ast::decl::PackageItem;
                    let root = s.add(Some(&p.name.name), None, Kind::Definition);
                    for it in &p.items {
                        match it {
                            PackageItem::Class(c) => s.class(c, root),
                            PackageItem::Function(f) => {
                                s.subroutine(&f.name.name.name, &f.items, root)
                            }
                            PackageItem::Task(t) => s.subroutine(&t.name.name.name, &t.items, root),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn add(&mut self, name: Option<&'a str>, parent: Option<usize>, kind: Kind<'a>) -> usize {
        let id = self.scopes.len();
        self.scopes.push(Scope {
            name,
            parent,
            kind,
            transparent: false,
            children: Vec::new(),
        });
        match parent {
            Some(p) => self.scopes[p].children.push(id),
            None => self.definitions.push(id),
        }
        id
    }

    fn definition(&mut self, name: &'a str, items: &'a [ModuleItem]) {
        let root = self.add(Some(name), None, Kind::Definition);
        self.items(items, root);
    }

    /// Add what `items` declare to the scope `at`. Every branch of a
    /// conditional generate is kept, as which one exists is only known after
    /// elaboration; `descend` then follows all that share a label.
    fn items(&mut self, items: &'a [ModuleItem], at: usize) {
        for it in items {
            match it {
                ModuleItem::InitialConstruct(i) => self.stmt(&i.stmt, at),
                ModuleItem::AlwaysConstruct(a) => self.stmt(&a.stmt, at),
                ModuleItem::FinalConstruct(f) => self.stmt(&f.stmt, at),
                ModuleItem::FunctionDeclaration(f) => {
                    self.subroutine(&f.name.name.name, &f.items, at)
                }
                ModuleItem::TaskDeclaration(t) => self.subroutine(&t.name.name.name, &t.items, at),
                ModuleItem::ClassDeclaration(c) => self.class(c, at),
                ModuleItem::ModuleInstantiation(m) => {
                    for i in &m.instances {
                        let kind = Kind::Instance(&m.module_name.name);
                        self.add(Some(&i.name.name), Some(at), kind);
                    }
                }
                ModuleItem::GenerateRegion(g) => self.items(&g.items, at),
                ModuleItem::GenerateIf(g) => {
                    for (i, (_, items)) in g.branches.iter().enumerate() {
                        let label = g.branch_labels.get(i).and_then(Option::as_deref);
                        self.generate(label, items, at);
                    }
                }
                ModuleItem::GenerateFor(g) => self.generate(g.name.as_deref(), &g.items, at),
                ModuleItem::GenerateCase(g) => {
                    for arm in &g.arms {
                        self.generate(arm.label.as_deref(), &arm.items, at);
                    }
                }
                _ => {}
            }
        }
    }

    fn generate(&mut self, label: Option<&'a str>, items: &'a [ModuleItem], at: usize) {
        let s = self.add(label, Some(at), Kind::Scope);
        self.items(items, s);
    }

    fn subroutine(&mut self, name: &'a str, body: &'a [Statement], at: usize) {
        let s = self.add(Some(name), Some(at), Kind::Scope);
        body.iter().for_each(|st| self.stmt(st, s));
    }

    fn class(&mut self, c: &'a ClassDeclaration, at: usize) {
        let s = self.add(Some(&c.name.name), Some(at), Kind::Scope);
        for it in &c.items {
            match it {
                ClassItem::Method(m) => match &m.kind {
                    ClassMethodKind::Function(f) => self.subroutine(&f.name.name.name, &f.items, s),
                    ClassMethodKind::Task(t) => self.subroutine(&t.name.name.name, &t.items, s),
                    _ => {}
                },
                ClassItem::Class(c) => self.class(c, s),
                _ => {}
            }
        }
    }

    fn stmt(&mut self, st: &'a Statement, at: usize) {
        let inner = match &st.kind {
            StatementKind::Disable(h) => {
                self.disables.push((at, h));
                return;
            }
            StatementKind::SeqBlock { name, stmts } => {
                let name = name.as_ref().map(|n| n.name.as_str());
                if name.is_some() || block_declares(stmts) {
                    let kind = name.map_or(Kind::Scope, |_| Kind::Block);
                    self.add(name, Some(at), kind)
                } else {
                    at
                }
            }
            StatementKind::ParBlock { name, stmts, .. } => {
                let name = name.as_ref().map(|n| n.name.as_str());
                let s = self.add(name, Some(at), Kind::Fork);
                self.scopes[s].transparent = name.is_none() && !block_declares(stmts);
                s
            }
            // §12.7.1, §12.7.3: a loop that declares its variables is a scope.
            StatementKind::For { init, .. }
                if init.iter().any(|i| matches!(i, ForInit::VarDecl { .. })) =>
            {
                self.add(None, Some(at), Kind::Scope)
            }
            StatementKind::Foreach { .. } => self.add(None, Some(at), Kind::Scope),
            _ => at,
        };
        for_each_child_stmt(st, &mut |s| self.stmt(s, inner));
    }

    /// The scopes around `at`, itself first.
    fn around(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(at), |&s| self.scopes[s].parent)
    }

    /// The scopes in `at` named `name`: the branches of a conditional
    /// generate may share one (§27.5).
    fn children(&self, at: usize, name: &str, out: &mut Vec<usize>) {
        for &c in &self.scopes[at].children {
            let s = &self.scopes[c];
            if s.transparent {
                self.children(c, name, out);
            } else if s.name == Some(name) {
                out.push(c);
            }
        }
    }

    /// The scopes that `path` may lead to from `at`, through instances too.
    fn descend(&self, at: usize, path: &[HierPathSegment]) -> Vec<usize> {
        let mut found = vec![at];
        for seg in path {
            let mut next = Vec::new();
            for at in found {
                let at = match self.scopes[at].kind {
                    Kind::Instance(module) => self.definition_named(module),
                    _ => Some(at),
                };
                if let Some(at) = at {
                    self.children(at, &seg.name.name, &mut next);
                }
            }
            found = next;
        }
        found
    }

    fn definition_named(&self, name: &str) -> Option<usize> {
        let mut roots = self.definitions.iter().copied();
        roots.find(|&d| self.scopes[d].name == Some(name))
    }

    /// §23.8: the scopes `path` may name at `at`: looked up in each scope
    /// around it, then in those around every instance of the definition, and
    /// last from the definition its first name gives.
    fn resolve(&self, at: usize, path: &[HierPathSegment]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut todo = vec![at];
        while let Some(at) = todo.pop() {
            for s in self.around(at) {
                if !seen.insert(s) {
                    break;
                }
                let found = self.descend(s, path);
                if !found.is_empty() {
                    out.extend(found);
                    break;
                }
                if self.scopes[s].kind == Kind::Definition
                    && let Some(name) = self.scopes[s].name
                {
                    let held = self
                        .scopes
                        .iter()
                        .filter(|i| i.kind == Kind::Instance(name));
                    todo.extend(held.filter_map(|i| i.parent));
                }
            }
        }
        if out.is_empty()
            && let Some((first, rest)) = path.split_first()
            && let Some(d) = self.definition_named(&first.name.name)
        {
            out = self.descend(d, rest);
        }
        out
    }

    fn is_block(&self, s: usize) -> bool {
        matches!(self.scopes[s].kind, Kind::Block | Kind::Fork)
    }

    /// The `disable` statements that name a block.
    pub(super) fn naming_a_block(&self) -> HashSet<*const HierarchicalIdentifier> {
        let named = self
            .disables
            .iter()
            .filter(|(at, h)| self.resolve(*at, &h.path).iter().any(|&t| self.is_block(t)));
        named.map(|(_, h)| std::ptr::from_ref(*h)).collect()
    }

    /// Every block that holds, or is held by, another of its label.
    fn repeated(&self) -> HashSet<usize> {
        let mut out = HashSet::new();
        for s in (0..self.scopes.len()).filter(|&s| self.is_block(s)) {
            let Some(name) = self.scopes[s].name else {
                continue;
            };
            for o in self.around(s).skip(1) {
                if self.is_block(o) && self.scopes[o].name == Some(name) {
                    out.extend([s, o]);
                }
            }
        }
        out
    }

    /// A running block is found by its label alone, the innermost first, so a
    /// `disable` of a block that nests in, or holds, another of its label ends
    /// the right one only inside that block, with neither another of the label
    /// nor a `fork` in between. Returns the label of every other such
    /// `disable`, and of one whose path leads nowhere but ends in such a label.
    /// A path that may lead to several blocks is judged by all of them.
    pub(super) fn ambiguous(&self) -> Vec<&'a str> {
        let repeated = self.repeated();
        if repeated.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &(at, h) in &self.disables {
            let name = xezim_core::ast::stmt::disable_name(h);
            let reached = |t: usize| {
                let own = self.around(at).take_while(|&s| {
                    s != t && self.scopes[s].name != Some(name) && self.scopes[s].kind != Kind::Fork
                });
                self.around(at).nth(own.count()) == Some(t)
            };
            let targets = self.resolve(at, &h.path);
            let refused = if targets.is_empty() {
                repeated.iter().any(|&r| self.scopes[r].name == Some(name))
            } else {
                targets
                    .iter()
                    .any(|&t| repeated.contains(&t) && !reached(t))
            };
            if refused && !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }
}
