//! Second-pass `should_fail` lint.
//!
//! Additive error detection for illegal SystemVerilog constructs that the main
//! parse/elaborate path is too permissive to reject. Runs AFTER a successful
//! elaboration in `--compile` mode and, on any violation, emits an error and a
//! non-zero exit — so sv-tests `should_fail` cases are correctly rejected.
//!
//! IMPORTANT: this pass NEVER changes the existing compile/elaborate behavior.
//! It only inspects the already-built AST + elaborated module and *adds*
//! diagnostics, so a clean design cannot regress unless a check is imprecise.
//! Every check is kept conservative (only fire on a definite LRM violation),
//! and the whole pass is validated to hold the static-suite baseline (1005).

use xezim_core::SourceDefinition;
use xezim_core::Value;
use xezim_core::ast::decl::{
    ClassDeclaration, ClassItem, ClassMethodKind, ClassQualifier, ModuleItem, ParameterDeclaration,
    ParameterKind, TypedefDeclaration,
};
use xezim_core::ast::expr::{
    AssignmentPatternItem, ExprKind, Expression, NumberBase, NumberLiteral, RangeKind,
};
use xezim_core::ast::stmt::{Statement, StatementKind, VarDeclarator};
use xezim_core::ast::types::{
    DataType, EnumType, IntegerAtomType, PackedDimension, PortDirection, Signing, UnpackedDimension,
};
use xezim_core::elaborate::{ElaboratedModule, ParamEnv, ParamLookup};

/// The elaboration's parameter table type (`ElaboratedModule::parameters`).
type ParamMap = xezim_core::hasher::HashMap<String, Value>;

/// Run the second-pass lint over every top-level definition. Returns a list of
/// error messages (empty == clean).
pub fn lint_should_fail(defs: &[&SourceDefinition], elab: &ElaboratedModule) -> Vec<String> {
    let mut errs = Vec::new();
    // §23.3.2: map every module/interface/program to its declared port names,
    // so a named port connection to a non-existent port can be rejected.
    let port_map = build_port_map(defs);
    let pkg_decls = package_decls(defs);
    let pkg_names: HashSet<String> = pkg_decls.values().flatten().cloned().collect();
    // Built once per run, not per identifier and per module (#872): the last
    // segments of the parameter keys and the classes every unit sees.
    let _leaves = ParamLeaves::install(elab);
    let global = global_classes(defs);
    // One set of per-instance views, shared with the type lint's generate
    // selection (a large design has many instances and parameters).
    let gen_sel = GenerateSelection::new(elab);
    let views = &gen_sel.views;
    let elaborated = elaborated_definitions(defs, elab);
    for def in defs {
        match def {
            SourceDefinition::Class(c) => check_class(c, &global, &mut errs),
            SourceDefinition::Typedef(t) => {
                // §3.12.1: `$unit` folds in the top's table.
                let unit = ConstScope {
                    elab,
                    top: true,
                    inst: None,
                };
                check_typedef(t, unit, &Default::default(), &mut errs);
                // Width-identifier check is restricted to TOP-LEVEL typedefs
                // (no enclosing module scope), where every value parameter is
                // global and present in `elab.parameters` — so an unresolved
                // width identifier is definitely undeclared.
                check_struct_typedef_widths(t, elab, &mut errs);
            }
            SourceDefinition::Module(m) => {
                let unit = Unit {
                    name: &m.name.name,
                    params: &m.params,
                    ports: &m.ports,
                    items: &m.items,
                    elaborated: elaborated.as_ref().is_none_or(|e| e.contains(&m.name.name)),
                };
                check_unit(
                    &unit, defs, elab, &global, &pkg_decls, &pkg_names, &mut errs,
                );
                let mut local_types = std::collections::HashSet::new();
                collect_local_type_names(&m.params, &m.items, &mut local_types);
                check_subroutine_port_types(&m.items, &local_types, &pkg_names, elab, &mut errs);
                let scope = ConstScope::of(elab, &m.name.name);
                let classes = visible_classes(&global, &m.items);
                check_items_in_scopes(
                    &m.name.name,
                    &m.items,
                    scope,
                    views,
                    &local_types,
                    &classes,
                    &mut errs,
                );
                check_proc_net_assign(&m.name.name, &m.ports, &m.items, elab, &mut errs);
                check_monitor_automatic(&m.items, &mut errs);
                check_this_in_module(&m.name.name, &m.items, &mut errs);
                check_unpacked_pattern_counts(&m.items, &mut errs);
                check_stream_widths(&m.items, scope, &mut errs);
                check_wildcard_cmp(&m.items, elab, &mut errs);
                if unit.elaborated {
                    check_instantiations(&m.items, &port_map, &mut errs);
                    check_implicit_ports(
                        &m.ports,
                        &m.items,
                        m.default_net_type.is_some(),
                        &port_map,
                        &mut errs,
                    );
                }
            }
            SourceDefinition::Interface(m) => {
                let unit = Unit {
                    name: &m.name.name,
                    params: &m.params,
                    ports: &m.ports,
                    items: &m.items,
                    elaborated: elaborated.as_ref().is_none_or(|e| e.contains(&m.name.name)),
                };
                check_unit(
                    &unit, defs, elab, &global, &pkg_decls, &pkg_names, &mut errs,
                );
                let mut local_types = std::collections::HashSet::new();
                collect_local_type_names(&m.params, &m.items, &mut local_types);
                check_subroutine_port_types(&m.items, &local_types, &pkg_names, elab, &mut errs);
                let scope = ConstScope::of(elab, &m.name.name);
                let classes = visible_classes(&global, &m.items);
                check_items_in_scopes(
                    &m.name.name,
                    &m.items,
                    scope,
                    views,
                    &local_types,
                    &classes,
                    &mut errs,
                );
                check_stream_widths(&m.items, scope, &mut errs);
                check_wildcard_cmp(&m.items, elab, &mut errs);
                check_monitor_automatic(&m.items, &mut errs);
                check_this_in_module(&m.name.name, &m.items, &mut errs);
                check_unpacked_pattern_counts(&m.items, &mut errs);
                if unit.elaborated {
                    check_instantiations(&m.items, &port_map, &mut errs);
                    check_implicit_ports(
                        &m.ports,
                        &m.items,
                        m.default_net_type.is_some(),
                        &port_map,
                        &mut errs,
                    );
                }
            }
            SourceDefinition::Program(m) => {
                let unit = Unit {
                    name: &m.name.name,
                    params: &m.params,
                    ports: &m.ports,
                    items: &m.items,
                    elaborated: elaborated.as_ref().is_none_or(|e| e.contains(&m.name.name)),
                };
                check_unit(
                    &unit, defs, elab, &global, &pkg_decls, &pkg_names, &mut errs,
                );
                let mut local_types = std::collections::HashSet::new();
                collect_local_type_names(&m.params, &m.items, &mut local_types);
                check_subroutine_port_types(&m.items, &local_types, &pkg_names, elab, &mut errs);
                let scope = ConstScope::of(elab, &m.name.name);
                let classes = visible_classes(&global, &m.items);
                check_items_in_scopes(
                    &m.name.name,
                    &m.items,
                    scope,
                    views,
                    &local_types,
                    &classes,
                    &mut errs,
                );
                check_stream_widths(&m.items, scope, &mut errs);
                check_wildcard_cmp(&m.items, elab, &mut errs);
                check_program_items(&m.items, &mut errs);
                check_monitor_automatic(&m.items, &mut errs);
                check_this_in_module(&m.name.name, &m.items, &mut errs);
                check_unpacked_pattern_counts(&m.items, &mut errs);
                if unit.elaborated {
                    check_instantiations(&m.items, &port_map, &mut errs);
                    check_implicit_ports(
                        &m.ports,
                        &m.items,
                        m.default_net_type.is_some(),
                        &port_map,
                        &mut errs,
                    );
                }
            }
            SourceDefinition::Package(p) => {
                use xezim_core::ast::decl::PackageItem;
                // A package's own bare names are not resolved here.
                let scope = ConstScope {
                    elab,
                    top: false,
                    inst: None,
                };
                let mut pkg_classes = global.clone();
                for it in &p.items {
                    if let PackageItem::Class(c) = it {
                        pkg_classes.insert(c.name.name.as_str(), c);
                    }
                }
                for it in &p.items {
                    match it {
                        PackageItem::Class(c) => check_class(c, &pkg_classes, &mut errs),
                        PackageItem::Data(d) => check_enum_type(&d.data_type, scope, &mut errs),
                        PackageItem::Typedef(td) => {
                            check_enum_type(&td.data_type, scope, &mut errs)
                        }
                        PackageItem::Function(f) if f.name.scopes.is_empty() => {
                            check_this_in_stmts(&p.name.name, &f.items, &mut errs);
                        }
                        PackageItem::Task(t) if t.name.scopes.is_empty() => {
                            check_this_in_stmts(&p.name.name, &t.items, &mut errs);
                        }
                        _ => {}
                    }
                }
            }
            // §29 UDPs carry no should-fail lints (truth tables only).
            SourceDefinition::Udp(_) => {}
        }
    }
    check_class_and_package_undeclared(defs, elab, &pkg_names, &mut errs);
    check_undeclared_type_names(defs, elab, &pkg_names, &mut errs);
    check_nettype_partial_drivers(defs, elab, &mut errs);
    check_named_block_refs(defs, &mut errs);
    if xezim_core::sv_parser::strict_checks() {
        errs.extend(crate::type_lint::check_with_selection(defs, elab, &gen_sel));
        // §23.8: a hierarchical name that does not resolve is an error.
        errs.extend(crate::hier_ref_lint::check(defs, elab));
    }
    errs
}

/// A module, interface or program, as the scope checks see it.
struct Unit<'a> {
    name: &'a str,
    params: &'a [xezim_core::ast::decl::ParameterDeclaration],
    ports: &'a PortList,
    items: &'a [ModuleItem],
    /// Some instance of the definition may be elaborated (see
    /// `elaborated_definitions`); its instantiations are judged only then.
    elaborated: bool,
}

/// The declaration and reference checks shared by modules, interfaces and
/// programs. Checks that resolve names against the elaborated design run on
/// the top unit only, whose names the elaboration holds.
fn check_unit<'a>(
    u: &Unit<'a>,
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    global: &HashMap<&'a str, &'a ClassDeclaration>,
    pkg_decls: &HashMap<String, HashSet<String>>,
    pkg_names: &HashSet<String>,
    errs: &mut Vec<String>,
) {
    let is_top = ConstScope::of(elab, u.name).top;
    check_param_value_refs(u.params, u.items, is_top, pkg_names, elab, errs);
    check_pattern_counts(defs, u.items, elab, is_top, errs);
    check_foreach_dims(u.items, errs);
    check_select_depth(u.items, errs);
    if u.elaborated {
        check_port_actuals(defs, u.items, errs);
    }
    check_generate_block_names(u.items, errs);
    check_system_task_values(u.items, errs);
    check_wildcard_import_conflicts(u.name, u.ports, u.params, u.items, pkg_decls, errs);
    check_imported_hier_refs(defs, u.items, pkg_decls, errs);
    let classes = visible_classes(global, u.items);
    check_inherited_local_access(&classes, u.items, errs);
    check_unspecialized_class_scope(&classes, u.items, errs);
    check_udp_instance_delays(defs, u.items, errs);
    check_member_access_roots(u.items, errs);
    check_event_arguments(u.items, errs);
    check_subroutine_range_idents(u.items, is_top, pkg_names, elab, errs);
    check_param_override_idents(u.items, is_top, pkg_names, elab, errs);
    check_cont_assign_rhs_names(u.ports, u.items, is_top, pkg_names, elab, errs);
    check_nonansi_ports_declared(u.name, u.ports, u.items, errs);
}

/// The per-item value checks of a definition, in every scope its constants
/// fold in: the top's own table, or the table of each instance of any other
/// definition (#893) — a child's constants are checked for every instance,
/// since an override may make one instance illegal. The same message from
/// several instances is reported once. A definition nothing instantiates
/// keeps the definition-only fold (`ConstScope::of`).
fn check_items_in_scopes<'a>(
    name: &str,
    items: &'a [ModuleItem],
    scope: ConstScope,
    views: &InstanceViews,
    local_types: &std::collections::HashSet<String>,
    classes: &HashMap<&'a str, &'a ClassDeclaration>,
    errs: &mut Vec<String>,
) {
    let scoped = &views.scoped;
    let views = if scope.top { &[][..] } else { views.of(name) };
    if views.is_empty() {
        for it in items {
            check_module_item(it, scope, local_types, classes, true, errs);
        }
        return;
    }
    let mut seen: HashSet<String> = HashSet::default();
    let mut found = Vec::new();
    for view in views {
        let scope = ConstScope::instance(scope.elab, view, scoped);
        for it in items {
            check_module_item(it, scope, local_types, classes, true, &mut found);
        }
        for e in found.drain(..) {
            if seen.insert(e.clone()) {
                errs.push(e);
            }
        }
    }
}

/// Classes can appear nested inside module/interface/program bodies.
///
/// `live` is false inside a generate branch that is not (provably) the one
/// elaborated: value-dependent checks (a zero-width select) are skipped there,
/// since §27.5 never elaborates an unselected branch.
fn check_module_item<'a>(
    item: &'a ModuleItem,
    scope: ConstScope,
    local_types: &std::collections::HashSet<String>,
    classes: &HashMap<&'a str, &'a ClassDeclaration>,
    live: bool,
    errs: &mut Vec<String>,
) {
    match item {
        ModuleItem::ClassDeclaration(c) => check_class(c, classes, errs),
        ModuleItem::TypedefDeclaration(t) => check_typedef(t, scope, local_types, errs),
        ModuleItem::DataDeclaration(d) => {
            check_enum_type(&d.data_type, scope, errs);
            check_packed_dims(&d.data_type, scope.elab, errs);
            for decl in &d.declarators {
                check_array_flat_init(decl, scope, errs);
                check_unpacked_dims(&decl.name.name, &decl.dimensions, scope, errs);
                check_new_array_target(&d.data_type, decl, errs);
            }
        }
        ModuleItem::NetDeclaration(d) => {
            check_enum_type(&d.data_type, scope, errs);
            check_packed_dims(&d.data_type, scope.elab, errs);
            // §7.4: a net array has fixed-size dimensions only.
            for decl in &d.declarators {
                check_unpacked_dims(&decl.name.name, &decl.dimensions, scope, errs);
                let kind = decl.dimensions.iter().find_map(|dim| match dim {
                    UnpackedDimension::Unsized(_) => Some("a dynamic array"),
                    UnpackedDimension::Queue { .. } => Some("a queue"),
                    // `[N]` with a parameter N parses as an associative
                    // dimension too; only `[*]` is certainly one.
                    UnpackedDimension::Associative {
                        data_type: None, ..
                    } => Some("an associative array"),
                    _ => None,
                });
                if let Some(kind) = kind {
                    errs.push(format!(
                        "net '{}' cannot be {kind}: a net array has fixed-size dimensions \
                         only (LRM 1800-2017 §7.4)",
                        decl.name.name
                    ));
                }
            }
        }
        ModuleItem::AlwaysConstruct(a) => {
            if live {
                for_each_stmt_expr(&a.stmt, &mut |e| check_zero_slice(e, scope, errs));
            }
            check_always_has_timing_control(a, scope.elab, errs);
        }
        ModuleItem::InitialConstruct(i) => {
            if live {
                for_each_stmt_expr(&i.stmt, &mut |e| check_zero_slice(e, scope, errs));
            }
        }
        ModuleItem::ContinuousAssign(ca) => {
            if live {
                for (l, r) in &ca.assignments {
                    for_each_expr(l, &mut |e| check_zero_slice(e, scope, errs));
                    for_each_expr(r, &mut |e| check_zero_slice(e, scope, errs));
                }
            }
        }
        ModuleItem::GateInstantiation(g) => check_gate_terminals(g, errs),
        // The per-item checks must SEE inside generate constructs — without
        // this recursion every rule above was bypassed by wrapping the illegal
        // code in `generate begin ... end` (same walker-coverage bug class as
        // the library resolver's).
        ModuleItem::GenerateRegion(gr) => {
            for it in &gr.items {
                check_module_item(it, scope, local_types, classes, live, errs);
            }
        }
        ModuleItem::GenerateIf(gi) => {
            // The selected branch is known only while every condition before
            // it evaluates confidently.
            let mut decided = live;
            let mut taken = false;
            for (c, items) in &gi.branches {
                let this_live = match c {
                    _ if !decided || taken => false,
                    None => true,
                    Some(c) => match (width_is_confident(c, scope), scope.value(c)) {
                        (true, Some(v)) => v != 0,
                        _ => {
                            decided = false;
                            false
                        }
                    },
                };
                taken |= this_live;
                for it in items {
                    check_module_item(it, scope, local_types, classes, this_live, errs);
                }
            }
        }
        ModuleItem::GenerateFor(gf) => {
            for it in &gf.items {
                check_module_item(it, scope, local_types, classes, live, errs);
            }
        }
        ModuleItem::GenerateCase(gc) => {
            for arm in &gc.arms {
                for it in &arm.items {
                    check_module_item(it, scope, local_types, classes, false, errs);
                }
            }
        }
        _ => {}
    }
}

/// §28.3–§28.9: each gate and switch primitive takes a fixed number of
/// terminals (n-input and n-output gates: two or more).
fn check_gate_terminals(g: &xezim_core::ast::decl::GateInstantiation, errs: &mut Vec<String>) {
    use xezim_core::ast::decl::GateType as G;
    let (min, max, what) = match g.gate_type {
        G::And | G::Nand | G::Or | G::Nor | G::Xor | G::Xnor => {
            (2, usize::MAX, "an output and at least one input")
        }
        G::Buf | G::Not => (2, usize::MAX, "at least one output and an input"),
        G::Bufif0 | G::Bufif1 | G::Notif0 | G::Notif1 => {
            (3, 3, "an output, an input and a control")
        }
        G::Nmos | G::Pmos | G::Rnmos | G::Rpmos => (3, 3, "an output, an input and a control"),
        G::Cmos | G::Rcmos => (4, 4, "an output, an input and two controls"),
        G::Tran | G::Rtran => (2, 2, "two inout terminals"),
        G::Tranif0 | G::Tranif1 | G::Rtranif0 | G::Rtranif1 => {
            (3, 3, "two inout terminals and a control")
        }
        G::Pullup | G::Pulldown => (1, usize::MAX, "at least one terminal"),
    };
    for inst in &g.instances {
        let n = inst.terminals.len();
        if n < min || n > max {
            errs.push(format!(
                "{:?} gate{} has {n} terminal(s), but takes {what} (LRM 1800-2017 §28)",
                g.gate_type,
                inst.name
                    .as_ref()
                    .map(|i| format!(" '{}'", i.name))
                    .unwrap_or_default()
            ));
        }
    }
}

/// §5.10/§10.9.1: an unpacked array with an ordered assignment pattern must
/// have exactly one element per array entry. A flat C-style list (e.g.
/// `ms_t ms[1:0] = '{0,0,1,1};` for a 2-entry array) is illegal. Conservative:
/// only single-dimension arrays with an all-ordered, all-scalar pattern whose
/// element count differs from the (constant-folded) array size are flagged —
/// nested patterns, default/replication, and non-const sizes are skipped.
fn check_array_flat_init(d: &VarDeclarator, scope: ConstScope, errs: &mut Vec<String>) {
    if d.dimensions.len() != 1 {
        return;
    }
    let UnpackedDimension::Range { left, right, .. } = &d.dimensions[0] else {
        return;
    };
    let (Some(l), Some(r)) = (scope.value(left), scope.value(right)) else {
        return;
    };
    let n = (l - r).abs() + 1;
    let Some(init) = &d.init else { return };
    let ExprKind::AssignmentPattern(items) = &init.peel_typed_pattern().kind else {
        return;
    };
    let mut m: i64 = 0;
    for it in items {
        match it {
            AssignmentPatternItem::Ordered(e) => {
                // a nested pattern/replication is a proper per-entry init, not flat
                if matches!(
                    e.kind,
                    ExprKind::AssignmentPattern(_)
                        | ExprKind::TypedPattern { .. }
                        | ExprKind::Replication { .. }
                ) {
                    return;
                }
                m += 1;
            }
            // default/named/typed/keyed forms aren't a flat ordered list
            _ => return,
        }
    }
    if m != n {
        errs.push(format!(
            "array '{}' of size {} initialized with {} flat ordered elements — use a nested \
             assignment pattern (LRM 1800-2017 §5.10)",
            d.name.name, n, m
        ));
    }
}

/// §6.5/§10.4: procedural writes require variable lvalues.
fn check_proc_net_assign(
    module: &str,
    ports: &PortList,
    items: &[ModuleItem],
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    if !items.iter().any(|item| {
        matches!(
            item,
            ModuleItem::AlwaysConstruct(_)
                | ModuleItem::InitialConstruct(_)
                | ModuleItem::FinalConstruct(_)
                | ModuleItem::FunctionDeclaration(_)
                | ModuleItem::TaskDeclaration(_)
        )
    }) {
        return;
    }
    let mut nets = HashSet::new();
    let mut implicit_output_nets = HashSet::new();
    for item in items {
        match item {
            ModuleItem::NetDeclaration(nd) => {
                nets.extend(nd.declarators.iter().map(|d| d.name.name.as_str()));
            }
            ModuleItem::DataDeclaration(d) => {
                // User nettypes use the data declaration syntax. The top's
                // elaborated net table distinguishes them from typedefs.
                for decl in &d.declarators {
                    let name = decl.name.name.as_str();
                    if d.net_type.is_some()
                        || (module == elab.name
                            && matches!(d.data_type, DataType::TypeReference { .. })
                            && elab.nets.contains(name)
                            && !elab.implicit_nets.contains(name))
                    {
                        nets.insert(name);
                    }
                }
            }
            _ => {}
        }
    }
    if let PortList::Ansi(ps) = ports {
        let mut prev_net = false;
        let mut prev_implicit_net = false;
        for p in ps {
            let omitted =
                p.direction.is_none() && p.net_type.is_none() && !p.var_kw && p.data_type.is_none();
            let implicit = p.net_type.is_none()
                && p.direction == Some(PortDirection::Output)
                && !p.var_kw
                && matches!(p.data_type, None | Some(DataType::Implicit { .. }));
            let net = if omitted {
                prev_net
            } else {
                p.net_type.is_some() && !p.var_kw || implicit
            };
            if net {
                nets.insert(p.name.name.as_str());
            }
            if implicit || (omitted && prev_implicit_net) {
                implicit_output_nets.insert(p.name.name.as_str());
            }
            prev_net = net;
            prev_implicit_net = implicit || (omitted && prev_implicit_net);
        }
    }
    if nets.is_empty() {
        return;
    }
    let mut flagged = HashSet::new();
    let mut emit = |name: &str| {
        if nets.contains(name) && flagged.insert(name.to_owned()) {
            let mut message = format!(
                "net '{name}' is the target of a procedural assignment (LRM 1800-2017 §6.5 — nets need a continuous assignment)"
            );
            if implicit_output_nets.contains(name) {
                use std::fmt::Write;
                let _ = write!(
                    message,
                    ". Output port '{name}' in module '{module}' is a net because its declaration has no explicit data type (§23.2.2.3). Use an explicit variable type such as `output logic` for procedural assignments"
                );
            }
            errs.push(message);
        }
    };
    for item in items {
        let mut locals = Vec::new();
        match item {
            ModuleItem::AlwaysConstruct(ac) => {
                visit_proc_net_writes(&ac.stmt, &mut locals, &mut emit)
            }
            ModuleItem::InitialConstruct(ic) => {
                visit_proc_net_writes(&ic.stmt, &mut locals, &mut emit)
            }
            ModuleItem::FinalConstruct(fc) => {
                visit_proc_net_writes(&fc.stmt, &mut locals, &mut emit)
            }
            ModuleItem::FunctionDeclaration(func) => {
                locals.extend(func.ports.iter().map(|port| port.name.name.as_str()));
                locals.extend(func.strict_body_ports.iter().map(|port| port.name.as_str()));
                visit_proc_net_write_list(&func.items, &mut locals, &mut emit);
            }
            ModuleItem::TaskDeclaration(task) => {
                locals.extend(task.ports.iter().map(|port| port.name.name.as_str()));
                locals.extend(task.strict_body_ports.iter().map(|port| port.name.as_str()));
                visit_proc_net_write_list(&task.items, &mut locals, &mut emit);
            }
            _ => {}
        }
    }
}

fn visit_proc_net_write_list<'a>(
    statements: &'a [Statement],
    locals: &mut Vec<&'a str>,
    emit: &mut dyn FnMut(&str),
) {
    let restore = locals.len();
    for stmt in statements {
        if let StatementKind::VarDecl { declarators, .. }
        | StatementKind::ParamDecl { declarators, .. } = &stmt.kind
        {
            locals.extend(declarators.iter().map(|decl| decl.name.name.as_str()));
        }
        visit_proc_net_writes(stmt, locals, emit);
    }
    locals.truncate(restore);
}

fn proc_net_write_target(lvalue: &Expression, locals: &[&str], emit: &mut dyn FnMut(&str)) {
    match &lvalue.kind {
        ExprKind::Concatenation(parts) => {
            for part in parts {
                proc_net_write_target(part, locals, emit);
            }
        }
        ExprKind::Ident(h) if h.path.len() == 1 && h.root.is_none() => {
            let name = h.path[0].name.name.as_str();
            if !locals.contains(&name) {
                emit(name);
            }
        }
        ExprKind::Index { expr, .. }
        | ExprKind::RangeSelect { expr, .. }
        | ExprKind::MemberAccess { expr, .. }
        | ExprKind::Paren(expr) => {
            proc_net_write_target(expr, locals, emit);
        }
        _ => {}
    }
}

fn proc_net_expr_writes(expr: &Expression, locals: &[&str], emit: &mut dyn FnMut(&str)) {
    use xezim_core::ast::expr::UnaryOp;
    xezim_core::elaborate::for_each_sub_expr(expr, &mut |node| match &node.kind {
        ExprKind::AssignExpr { lvalue, .. } => proc_net_write_target(lvalue, locals, emit),
        ExprKind::Unary {
            op: UnaryOp::PreIncr | UnaryOp::PreDecr | UnaryOp::PostIncr | UnaryOp::PostDecr,
            operand,
        } => proc_net_write_target(operand, locals, emit),
        _ => {}
    });
}

fn visit_proc_net_writes<'a>(
    stmt: &'a Statement,
    locals: &mut Vec<&'a str>,
    emit: &mut dyn FnMut(&str),
) {
    use StatementKind as K;
    use xezim_core::ast::stmt::{ForInit, ProceduralContinuous};
    match &stmt.kind {
        K::BlockingAssign { lvalue, rvalue }
        | K::NonblockingAssign { lvalue, rvalue, .. }
        | K::ProceduralContinuous(ProceduralContinuous::Assign { lvalue, rvalue }) => {
            proc_net_write_target(lvalue, locals, emit);
            proc_net_expr_writes(rvalue, locals, emit);
        }
        K::Expr(expr) => proc_net_expr_writes(expr, locals, emit),
        K::If {
            condition,
            then_stmt,
            else_stmt,
            ..
        } => {
            proc_net_expr_writes(condition, locals, emit);
            visit_proc_net_writes(then_stmt, locals, emit);
            if let Some(other) = else_stmt {
                visit_proc_net_writes(other, locals, emit);
            }
        }
        K::Case { items, .. } => {
            for item in items {
                visit_proc_net_writes(&item.stmt, locals, emit);
            }
        }
        K::For {
            init, step, body, ..
        } => {
            let restore = locals.len();
            for item in init {
                match item {
                    ForInit::VarDecl { name, .. } => locals.push(name.name.as_str()),
                    ForInit::Assign { lvalue, .. } => proc_net_write_target(lvalue, locals, emit),
                }
            }
            for expr in step {
                proc_net_expr_writes(expr, locals, emit);
            }
            visit_proc_net_writes(body, locals, emit);
            locals.truncate(restore);
        }
        K::Foreach { body, .. }
        | K::While { body, .. }
        | K::DoWhile { body, .. }
        | K::Repeat { body, .. }
        | K::Forever { body } => visit_proc_net_writes(body, locals, emit),
        K::SeqBlock { stmts, .. } | K::ParBlock { stmts, .. } => {
            visit_proc_net_write_list(stmts, locals, emit);
        }
        K::TimingControl { stmt, .. } | K::Wait { stmt, .. } => {
            visit_proc_net_writes(stmt, locals, emit);
        }
        _ => {}
    }
}

/// Call `f(lvalue, rvalue)` for each procedural blocking/nonblocking assignment.
fn for_each_assign_pair(stmt: &Statement, f: &mut dyn FnMut(&Expression, &Expression)) {
    match &stmt.kind {
        StatementKind::BlockingAssign { lvalue, rvalue }
        | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => f(lvalue, rvalue),
        StatementKind::If {
            then_stmt,
            else_stmt,
            ..
        } => {
            for_each_assign_pair(then_stmt, f);
            if let Some(e) = else_stmt {
                for_each_assign_pair(e, f);
            }
        }
        StatementKind::Case { items, .. } => {
            for item in items {
                for_each_assign_pair(&item.stmt, f);
            }
        }
        StatementKind::For { body, .. }
        | StatementKind::Foreach { body, .. }
        | StatementKind::While { body, .. }
        | StatementKind::DoWhile { body, .. }
        | StatementKind::Repeat { body, .. }
        | StatementKind::Forever { body } => for_each_assign_pair(body, f),
        StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
            for s in stmts {
                for_each_assign_pair(s, f);
            }
        }
        StatementKind::TimingControl { stmt, .. } | StatementKind::Wait { stmt, .. } => {
            for_each_assign_pair(stmt, f)
        }
        _ => {}
    }
}

thread_local! {
    /// The last segments (after `.` and after `::`) of every parameter key of
    /// the design being linted, built once per `lint_should_fail` run. An
    /// instance's parameter is keyed `inst.NAME` and a package one
    /// `pkg::NAME`, and splitting every key for every width identifier cost
    /// identifiers x instances (#872).
    static PARAM_LEAVES: std::cell::RefCell<Option<(usize, HashSet<String>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Installs `PARAM_LEAVES` for one lint run and removes it when dropped.
struct ParamLeaves;

impl ParamLeaves {
    fn install(elab: &ElaboratedModule) -> Self {
        let mut leaves = HashSet::default();
        for k in elab.parameters.keys() {
            for leaf in [k.rsplit('.').next(), k.rsplit("::").next()]
                .into_iter()
                .flatten()
            {
                if !leaves.contains(leaf) {
                    leaves.insert(leaf.to_string());
                }
            }
        }
        PARAM_LEAVES.with(|c| *c.borrow_mut() = Some((elab as *const _ as usize, leaves)));
        ParamLeaves
    }

    /// Whether some parameter key of `elab` ends in `leaf`.
    fn contains(elab: &ElaboratedModule, leaf: &str) -> bool {
        PARAM_LEAVES.with(|c| match c.borrow().as_ref() {
            Some((id, leaves)) if *id == elab as *const _ as usize => leaves.contains(leaf),
            _ => elab
                .parameters
                .keys()
                .any(|k| k.rsplit('.').next() == Some(leaf) || k.rsplit("::").next() == Some(leaf)),
        })
    }
}

impl Drop for ParamLeaves {
    fn drop(&mut self) {
        PARAM_LEAVES.with(|c| *c.borrow_mut() = None);
    }
}

/// Folds a value check's constants in one definition (§23.9).
///
/// The top folds against `elab.parameters`. Another definition folds against
/// the parameters of ONE of its instances (`inst`, see [`InstanceViews`]):
/// the elaboration registers a child's constants under the instance path
/// (`u.N`), so a bare name in the definition is read from that table (#893).
/// Without an instance only literals and `pkg::N` (§26.3) fold; a bare name
/// there may be its own.
#[derive(Clone, Copy)]
struct ConstScope<'a> {
    elab: &'a ElaboratedModule,
    top: bool,
    inst: Option<ParamEnv<'a>>,
}

/// The parameters of every instance of each non-top definition, keyed by the
/// definition's name, each with the instance path stripped from its keys
/// (`u.v.N` of instance `u.v` is `N`). An instance's view is its own table
/// laid over `scoped`, the package and class constants (`pkg::N`), which
/// every scope reads by that spelling (§26.3); the two never share a key,
/// since a stripped key holds no `::`. Copying the constants into the table
/// of every instance instead held instances x constants entries (#721).
/// Instances of a definition whose own constants are equal share one view.
/// A bare top-level key is NOT part of a child's view: the child's own `N`
/// is registered as `u.N`, and a `$unit` or top-module `N` it could see is
/// told apart from nothing by the flat table.
struct InstanceViews {
    by_def: HashMap<String, Vec<ParamMap>>,
    scoped: ParamMap,
}

impl InstanceViews {
    fn build(elab: &ElaboratedModule) -> Self {
        let mut by_def: HashMap<String, Vec<ParamMap>> = HashMap::default();
        if elab.instances.is_empty() {
            return InstanceViews {
                by_def,
                scoped: ParamMap::default(),
            };
        }
        // Instance path -> its position in `elab.instances`.
        let slots: HashMap<&str, usize> = elab
            .instances
            .iter()
            .enumerate()
            .map(|(at, inst)| (inst.path.as_str(), at))
            .collect();
        // The own constants of each instance, borrowed. A view is copied out
        // only once per distinct table of a definition below.
        let mut own: Vec<Vec<(&str, &Value)>> = vec![Vec::new(); elab.instances.len()];
        let mut scoped = ParamMap::default();
        for (key, value) in &elab.parameters {
            if key.contains("::") {
                scoped.insert(key.clone(), value.clone());
                continue;
            }
            // The longest instance path the key starts with owns it.
            let mut pos = key.len();
            while let Some(dot) = key[..pos].rfind('.') {
                if let Some(&at) = slots.get(&key[..dot]) {
                    own[at].push((&key[dot + 1..], value));
                    break;
                }
                pos = dot;
            }
        }
        // Instances of one definition with equal constants fold alike: one
        // view stands for all of them. A design repeats a few
        // parameterizations over many instances, so this holds what differs
        // instead of instances x constants entries (#721).
        let mut known: HashMap<(&str, u64), Vec<usize>> = HashMap::default();
        for (inst, mut constants) in elab.instances.iter().zip(own) {
            use std::hash::BuildHasher;
            constants.sort_unstable_by(|a, b| a.0.cmp(b.0));
            let hash = xezim_core::hasher::DeterministicState::default().hash_one(&constants);
            let views = by_def.entry(inst.def_name.to_string()).or_default();
            let same = known.entry((inst.def_name.as_str(), hash)).or_default();
            let seen = same.iter().any(|&at| {
                let view = &views[at];
                view.len() == constants.len()
                    && constants
                        .iter()
                        .all(|(name, value)| view.get(*name) == Some(*value))
            });
            if !seen {
                same.push(views.len());
                views.push(
                    constants
                        .into_iter()
                        .map(|(name, value)| (name.to_string(), value.clone()))
                        .collect(),
                );
            }
        }
        InstanceViews { by_def, scoped }
    }

    /// The distinct own tables of the instances of `def`, in the order of
    /// their first instance; empty when it is not instantiated.
    fn of(&self, def: &str) -> &[ParamMap] {
        self.by_def.get(def).map_or(&[], Vec::as_slice)
    }
}

/// §27.5: which branches of a definition's conditional generate constructs
/// the elaborated design holds. Only the branch a construct's constant
/// selects is elaborated, so a check of the definition's source must not
/// judge a branch no instance selects: `if (Full) assign o = r.missing;`
/// is legal while every instance has `Full = 0`.
pub(crate) struct GenerateSelection<'a> {
    elab: &'a ElaboratedModule,
    views: InstanceViews,
}

impl<'a> GenerateSelection<'a> {
    pub(crate) fn new(elab: &'a ElaboratedModule) -> Self {
        GenerateSelection {
            elab,
            views: InstanceViews::build(elab),
        }
    }

    /// The scope of the top, or of each elaborated instance of `def`; empty
    /// when nothing elaborates `def`.
    fn scopes(&self, def: &str) -> Vec<ConstScope<'_>> {
        let top = ConstScope::of(self.elab, def);
        if top.top {
            return vec![top];
        }
        self.views
            .of(def)
            .iter()
            .map(|v| ConstScope::instance(self.elab, v, &self.views.scoped))
            .collect()
    }

    /// The value of a condition in `scope`, when it is certain there.
    fn known(scope: ConstScope, e: &Expression) -> Option<i64> {
        if width_is_confident(e, scope) {
            scope.value(e)
        } else {
            None
        }
    }

    /// For each branch of a generate `if` of `def` (`None` is the final
    /// `else`), the instances that elaborate it, out of `reach`, the ones
    /// that elaborate the enclosing branch (None: every instance, or not
    /// known). A branch no instance in `reach` selects gets an empty set.
    /// Every branch keeps `reach` when one instance's choice is not certain,
    /// and gets None when nothing elaborates `def`.
    pub(crate) fn if_branches(
        &self,
        def: &str,
        conds: &[Option<&Expression>],
        reach: &GenReach,
    ) -> Vec<GenReach> {
        self.select(def, conds.len(), reach, |scope| {
            for (i, c) in conds.iter().enumerate() {
                match c.map(|c| Self::known(scope, c)) {
                    None => return Some(Some(i)),
                    Some(Some(0)) => {}
                    Some(Some(_)) => return Some(Some(i)),
                    Some(None) => return None,
                }
            }
            Some(None)
        })
    }

    /// For each arm of a generate `case` of `def` (an empty list of values
    /// is the `default`), the instances that elaborate it, as for
    /// [`Self::if_branches`].
    pub(crate) fn case_arms(
        &self,
        def: &str,
        selector: &Expression,
        arms: &[&[Expression]],
        reach: &GenReach,
    ) -> Vec<GenReach> {
        self.select(def, arms.len(), reach, |scope| {
            let sel = Self::known(scope, selector)?;
            for (i, vals) in arms.iter().enumerate() {
                let mut hit = false;
                for v in vals.iter() {
                    hit |= Self::known(scope, v)? == sel;
                }
                if hit {
                    return Some(Some(i));
                }
            }
            Some(arms.iter().position(|vals| vals.is_empty()))
        })
    }

    /// Splits `reach` among `n` branches by `choose`, which gives the branch
    /// one instance elaborates (`Some(None)`: none of them), or None when it
    /// is not certain.
    fn select(
        &self,
        def: &str,
        n: usize,
        reach: &GenReach,
        choose: impl Fn(ConstScope) -> Option<Option<usize>>,
    ) -> Vec<GenReach> {
        let scopes = self.scopes(def);
        if scopes.is_empty() {
            return vec![None; n];
        }
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
        let all: Vec<usize>;
        let members = match reach {
            Some(r) => r.as_slice(),
            None => {
                all = (0..scopes.len()).collect();
                &all
            }
        };
        for &k in members {
            let Some(&scope) = scopes.get(k) else {
                return vec![reach.clone(); n];
            };
            match choose(scope) {
                Some(Some(i)) => out[i].push(k),
                Some(None) => {}
                None => return vec![reach.clone(); n],
            }
        }
        out.into_iter().map(Some).collect()
    }
}

/// The instances of a definition (indices of its scopes in
/// `GenerateSelection`) that elaborate a generate branch; None for every
/// instance, or when that is not known.
pub(crate) type GenReach = Option<Vec<usize>>;

/// A fold in a `ConstScope`.
enum Folded {
    Value(i64),
    /// Reads a name whose value this definition does not know.
    Hidden,
    /// Not a constant expression (§11.2.1).
    NotConstant,
}

impl<'a> ConstScope<'a> {
    /// The scope of the module, interface or program `name`.
    fn of(elab: &'a ElaboratedModule, name: &str) -> Self {
        ConstScope {
            elab,
            top: name == elab.name,
            inst: None,
        }
    }

    /// The scope of one instance of a non-top definition (#893): its own
    /// table `view` over the constants every scope reads (`scoped`).
    fn instance(elab: &'a ElaboratedModule, view: &'a ParamMap, scoped: &'a ParamMap) -> Self {
        ConstScope {
            elab,
            top: false,
            inst: Some(ParamEnv::Overlay {
                base: scoped,
                top: view,
            }),
        }
    }

    /// The table a constant of this scope folds against.
    fn params(&self) -> ParamEnv<'a> {
        match self.inst {
            Some(view) if !self.top => view,
            _ => ParamEnv::Single(&self.elab.parameters),
        }
    }

    /// The parameter `name` of this scope, when the scope knows it.
    fn param(&self, name: &str) -> Option<&'a Value> {
        if self.top || self.inst.is_some() {
            match self.params() {
                ParamEnv::Single(table) => table.get(name),
                ParamEnv::Overlay { base, top } => top.get(name).or_else(|| base.get(name)),
            }
        } else {
            None
        }
    }

    fn fold(&self, e: &Expression) -> Folded {
        if !self.top {
            let known = match self.inst {
                Some(_) => width_is_confident(e, *self),
                None => self.reads_only_package_constants(e),
            };
            if !known {
                return Folded::Hidden;
            }
        }
        match xezim_core::elaborate::const_eval_i64_with_params_env(e, Some(&self.params())) {
            Some(v) => Folded::Value(v),
            None => Folded::NotConstant,
        }
    }

    fn value(&self, e: &Expression) -> Option<i64> {
        match self.fold(e) {
            Folded::Value(v) => Some(v),
            _ => None,
        }
    }

    /// The width of `dt`, 0 when it is not known here.
    fn type_width(&self, dt: &DataType) -> u32 {
        let bound_known = |e: &Expression| match self.inst {
            Some(_) => width_is_confident(e, *self),
            None => self.reads_only_package_constants(e),
        };
        let known = self.top
            || match dt {
                DataType::IntegerAtom { .. } => true,
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } => dimensions.iter().all(|d| {
                    matches!(d, PackedDimension::Range { left, right, .. }
                            if bound_known(left) && bound_known(right))
                }),
                _ => false,
            };
        if !known {
            return 0;
        }
        xezim_core::elaborate::resolve_type_width_env(
            dt,
            Some(&self.params()),
            Some(&self.elab.typedefs),
        )
    }

    /// Whether `e` reads no name but a package constant.
    fn reads_only_package_constants(&self, e: &Expression) -> bool {
        let only = |x: &Expression| self.reads_only_package_constants(x);
        match &e.kind {
            ExprKind::Number(_) => true,
            // `pkg::N` names one constant wherever it is read (§26.3). It
            // parses as a member of the package name.
            ExprKind::MemberAccess { expr: base, .. } => {
                let ExprKind::Ident(h) = &base.kind else {
                    return false;
                };
                let [pkg] = h.path.as_slice() else {
                    return false;
                };
                h.root.is_none()
                    && pkg.selects.is_empty()
                    && self.elab.packages.contains(&pkg.name.name)
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => only(x),
            ExprKind::Binary { left, right, .. } => only(left) && only(right),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => only(condition) && only(then_expr) && only(else_expr),
            ExprKind::SystemCall { args, .. } => args.iter().all(only),
            _ => false,
        }
    }
}

/// §11.5.1: the width of an indexed part-select (`[base +: w]` / `[base -: w]`)
/// must be a positive constant — a width that constant-folds to 0 is illegal.
/// Is this width expression one we can const-fold with CONFIDENCE?
///
/// `const_eval_i64_with_params` answers `Some(0)` for references it cannot
/// actually resolve — a struct-typed parameter member (`Cfg.NrEntries`)
/// routes through `eval_const_expr_val`, whose Value defaults to zero. Fed
/// straight into the §11.5.1 check that read as "width 0" and rejected
/// perfectly legal RTL: every cva6 and black-parrot configuration failed
/// elaboration on `[base +: $clog2(CVA6Cfg.<field>)]`, which cannot be
/// resolved at all without instance context (the parameter is registered
/// per-instance, e.g. `u.Cfg`). Only literals and references that genuinely
/// resolve are trusted; anything else leaves the select alone, which is the
/// right bias for a lint that produces a hard error.
///
/// In an instance scope (#893) a name is trusted only when that instance's
/// own table holds it: the leaf fallbacks of the flat table would read
/// another instance's parameter of the same name.
fn width_is_confident(e: &Expression, scope: ConstScope) -> bool {
    match &e.kind {
        ExprKind::Number(_) => true,
        ExprKind::Paren(i) => width_is_confident(i, scope),
        ExprKind::Unary { operand, .. } => width_is_confident(operand, scope),
        ExprKind::Binary { left, right, .. } => {
            width_is_confident(left, scope) && width_is_confident(right, scope)
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            width_is_confident(condition, scope)
                && width_is_confident(then_expr, scope)
                && width_is_confident(else_expr, scope)
        }
        ExprKind::SystemCall { args, .. } => args.iter().all(|a| width_is_confident(a, scope)),
        ExprKind::Ident(h) => {
            let raw = h
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let leaf = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            let params = scope.params();
            params.contains_key(&raw)
                || params.contains_key(leaf)
                || (scope.inst.is_none() && ParamLeaves::contains(scope.elab, leaf))
        }
        // A struct/interface member or an index: only trusted when the exact
        // dotted key was seeded (interface-port parameters do this).
        ExprKind::MemberAccess { expr: base, member } => {
            let ExprKind::Ident(h) = &base.kind else {
                return false;
            };
            let b = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            let params = scope.params();
            params.contains_key(&format!("{b}.{}", member.name))
                || params.contains_key(&format!("{b}::{}", member.name))
        }
        _ => false,
    }
}

fn check_zero_slice(e: &Expression, scope: ConstScope, errs: &mut Vec<String>) {
    if let ExprKind::RangeSelect { kind, right, .. } = &e.kind {
        if matches!(kind, RangeKind::IndexedUp | RangeKind::IndexedDown) {
            if !width_is_confident(right, scope) {
                return;
            }
            if let Some(0) = scope.value(right) {
                errs.push("indexed part-select has zero width (LRM 1800-2017 §11.5.1)".to_string());
            }
        }
    }
}

/// Visit every sub-expression of `e` (pre-order), calling `f` on each.
fn for_each_expr(e: &Expression, f: &mut dyn FnMut(&Expression)) {
    f(e);
    match &e.kind {
        ExprKind::Unary { operand, .. } => for_each_expr(operand, f),
        ExprKind::Binary { left, right, .. } => {
            for_each_expr(left, f);
            for_each_expr(right, f);
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            for_each_expr(condition, f);
            for_each_expr(then_expr, f);
            for_each_expr(else_expr, f);
        }
        ExprKind::Concatenation(xs) => xs.iter().for_each(|x| for_each_expr(x, f)),
        ExprKind::Replication { count, exprs } => {
            for_each_expr(count, f);
            exprs.iter().for_each(|x| for_each_expr(x, f));
        }
        ExprKind::Call { func, args } => {
            for_each_expr(func, f);
            args.iter().for_each(|x| for_each_expr(x, f));
        }
        ExprKind::SystemCall { args, .. } => args.iter().for_each(|x| for_each_expr(x, f)),
        ExprKind::Inside { expr, ranges } => {
            for_each_expr(expr, f);
            ranges.iter().for_each(|x| for_each_expr(x, f));
        }
        ExprKind::MemberAccess { expr, .. } => for_each_expr(expr, f),
        ExprKind::Index { expr, index } => {
            for_each_expr(expr, f);
            for_each_expr(index, f);
        }
        ExprKind::RangeSelect {
            expr, left, right, ..
        } => {
            for_each_expr(expr, f);
            for_each_expr(left, f);
            for_each_expr(right, f);
        }
        ExprKind::Range(a, b) => {
            for_each_expr(a, f);
            for_each_expr(b, f);
        }
        ExprKind::Paren(x) => for_each_expr(x, f),
        ExprKind::AssignExpr { lvalue, rvalue } => {
            for_each_expr(lvalue, f);
            for_each_expr(rvalue, f);
        }
        _ => {}
    }
}

/// Walk every expression contained in a statement (and its sub-statements).
fn for_each_stmt_expr(stmt: &Statement, f: &mut dyn FnMut(&Expression)) {
    match &stmt.kind {
        StatementKind::Expr(e) => for_each_expr(e, f),
        StatementKind::BlockingAssign { lvalue, rvalue } => {
            for_each_expr(lvalue, f);
            for_each_expr(rvalue, f);
        }
        StatementKind::NonblockingAssign {
            lvalue,
            rvalue,
            delay,
        } => {
            for_each_expr(lvalue, f);
            for_each_expr(rvalue, f);
            if let Some(d) = delay {
                for_each_expr(d, f);
            }
        }
        StatementKind::If {
            condition,
            then_stmt,
            else_stmt,
            ..
        } => {
            for_each_expr(condition, f);
            for_each_stmt_expr(then_stmt, f);
            if let Some(e) = else_stmt {
                for_each_stmt_expr(e, f);
            }
        }
        StatementKind::Case { expr, items, .. } => {
            for_each_expr(expr, f);
            for it in items {
                for_each_stmt_expr(&it.stmt, f);
            }
        }
        StatementKind::For {
            condition,
            step,
            body,
            ..
        } => {
            if let Some(c) = condition {
                for_each_expr(c, f);
            }
            step.iter().for_each(|s| for_each_expr(s, f));
            for_each_stmt_expr(body, f);
        }
        StatementKind::Foreach { array, body, .. } => {
            for_each_expr(array, f);
            for_each_stmt_expr(body, f);
        }
        StatementKind::While { condition, body } | StatementKind::DoWhile { body, condition } => {
            for_each_expr(condition, f);
            for_each_stmt_expr(body, f);
        }
        StatementKind::Repeat { count, body } => {
            for_each_expr(count, f);
            for_each_stmt_expr(body, f);
        }
        StatementKind::Forever { body } => for_each_stmt_expr(body, f),
        StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
            stmts.iter().for_each(|s| for_each_stmt_expr(s, f));
        }
        StatementKind::TimingControl { stmt, .. } => for_each_stmt_expr(stmt, f),
        StatementKind::Wait { condition, stmt } => {
            for_each_expr(condition, f);
            for_each_stmt_expr(stmt, f);
        }
        StatementKind::Return(Some(e)) => for_each_expr(e, f),
        _ => {}
    }
}

/// Visit every statement node, recursing into blocks, loops and branches.
fn for_each_stmt(stmt: &Statement, f: &mut dyn FnMut(&Statement)) {
    f(stmt);
    match &stmt.kind {
        StatementKind::If {
            then_stmt,
            else_stmt,
            ..
        } => {
            for_each_stmt(then_stmt, f);
            if let Some(e) = else_stmt {
                for_each_stmt(e, f);
            }
        }
        StatementKind::Case { items, .. } => {
            for it in items {
                for_each_stmt(&it.stmt, f);
            }
        }
        StatementKind::For { body, .. }
        | StatementKind::Foreach { body, .. }
        | StatementKind::While { body, .. }
        | StatementKind::DoWhile { body, .. }
        | StatementKind::Repeat { body, .. }
        | StatementKind::Forever { body }
        | StatementKind::TimingControl { stmt: body, .. }
        | StatementKind::Wait { stmt: body, .. } => for_each_stmt(body, f),
        StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
            stmts.iter().for_each(|s| for_each_stmt(s, f));
        }
        _ => {}
    }
}

/// §11.4.14.3: a streaming-concatenation source assigned to a *fixed-size*
/// target must not be wider than the target (a wider target is zero-padded; a
/// narrower one is an error). We compute the source width as the sum of the
/// operand widths and the target width from its (fixed integral) type.
///
/// Conservative by construction:
///  - only fixed integral targets with no unpacked dimension (dynamic arrays /
///    queues resize, so they are never an error and are skipped);
///  - the source width is taken ONLY when every operand is a plain in-scope
///    identifier of known fixed width — any unresolved operand bails the check.
fn check_stream_widths(items: &[ModuleItem], scope: ConstScope, errs: &mut Vec<String>) {
    // Raw-AST width scan: suppress clamp warnings (elaboration re-resolves
    // every kept declaration and warns there; dead ones get elided instead).
    let vw =
        xezim_core::elaborate::with_width_warnings_suppressed(|| build_var_widths(items, scope));
    for it in items {
        match it {
            ModuleItem::DataDeclaration(d) => {
                for decl in &d.declarators {
                    check_stream_decl(
                        &d.data_type,
                        decl.dimensions.is_empty(),
                        decl.init.as_deref(),
                        &decl.name.name,
                        &vw,
                        scope,
                        errs,
                    );
                }
            }
            ModuleItem::AlwaysConstruct(a) => {
                for_each_stmt(&a.stmt, &mut |s| check_stmt_stream(s, &vw, scope, errs));
            }
            ModuleItem::InitialConstruct(i) => {
                for_each_stmt(&i.stmt, &mut |s| check_stmt_stream(s, &vw, scope, errs));
            }
            _ => {}
        }
    }
}

fn check_stmt_stream(
    s: &Statement,
    vw: &std::collections::HashMap<String, u32>,
    scope: ConstScope,
    errs: &mut Vec<String>,
) {
    if let StatementKind::VarDecl {
        data_type,
        declarators,
        ..
    }
    | StatementKind::ParamDecl {
        data_type,
        declarators,
        ..
    } = &s.kind
    {
        for decl in declarators {
            check_stream_decl(
                data_type,
                decl.dimensions.is_empty(),
                decl.init.as_deref(),
                &decl.name.name,
                vw,
                scope,
                errs,
            );
        }
    }
}

fn check_stream_decl(
    dt: &DataType,
    dims_empty: bool,
    init: Option<&Expression>,
    name: &str,
    vw: &std::collections::HashMap<String, u32>,
    scope: ConstScope,
    errs: &mut Vec<String>,
) {
    if !dims_empty {
        return;
    }
    let Some(init) = init else { return };
    let ExprKind::StreamOp { exprs, .. } = &init.kind else {
        return;
    };
    let Some(target_w) = fixed_int_width(dt, scope) else {
        return;
    };
    let Some(stream_w) = stream_width(exprs, vw) else {
        return;
    };
    if stream_w > target_w {
        errs.push(format!(
            "stream '{name}': source width {stream_w} exceeds fixed-size target width {target_w} \
             (LRM 1800-2017 §11.4.14.3 — streaming source wider than target)"
        ));
    }
}

/// Map of in-module scalar identifier -> fixed integral width.
fn build_var_widths(
    items: &[ModuleItem],
    scope: ConstScope,
) -> std::collections::HashMap<String, u32> {
    let mut m = std::collections::HashMap::new();
    for it in items {
        match it {
            ModuleItem::DataDeclaration(d) => {
                for decl in &d.declarators {
                    if decl.dimensions.is_empty() {
                        if let Some(w) = fixed_int_width(&d.data_type, scope) {
                            m.insert(decl.name.name.clone(), w);
                        }
                    }
                }
            }
            ModuleItem::NetDeclaration(d) => {
                for decl in &d.declarators {
                    if decl.dimensions.is_empty() {
                        if let Some(w) = fixed_int_width(&d.data_type, scope) {
                            m.insert(decl.name.name.clone(), w);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    m
}

/// Width of a fixed-size integral data type; None for non-integral or 0-width.
fn fixed_int_width(dt: &DataType, scope: ConstScope) -> Option<u32> {
    if !matches!(
        dt,
        DataType::IntegerVector { .. } | DataType::IntegerAtom { .. }
    ) {
        return None;
    }
    let w = scope.type_width(dt);
    if w == 0 { None } else { Some(w) }
}

/// Sum of streaming-concat operand widths; None if ANY operand is not a plain
/// in-scope identifier of known width (the check then bails, never flagging).
fn stream_width(exprs: &[Expression], vw: &std::collections::HashMap<String, u32>) -> Option<u32> {
    if exprs.is_empty() {
        return None;
    }
    let mut total: u32 = 0;
    for e in exprs {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let w = vw.get(&h.path[0].name.name)?;
        total = total.checked_add(*w)?;
    }
    Some(total)
}

/// True when every name in this type's packed dimensions resolves in the flat
/// parameter map, so its width is genuinely known.
///
/// `resolve_type_width` SKIPS a dimension it cannot evaluate and returns the
/// width the type would have had WITHOUT it — an unresolvable base therefore
/// looks like a 1-bit one. This lint walks the raw AST, where a submodule's
/// parameter is still spelled bare (`DW`) while the map holds only the
/// instance-qualified key (`u_fifo.DW`), so `enum logic [DW-1:0] { A = 96'h0 }`
/// measured 1 bit and §6.19 REJECTED a perfectly legal design. A lint must not
/// fire on a width it could not determine.
fn dim_names_resolve(dt: &DataType, scope: ConstScope) -> bool {
    fn expr_known(e: &Expression, params: ParamEnv) -> bool {
        match &e.kind {
            ExprKind::Number(_) => true,
            ExprKind::Paren(x) => expr_known(x, params),
            ExprKind::Unary { operand, .. } => expr_known(operand, params),
            ExprKind::Binary { left, right, .. } => {
                expr_known(left, params) && expr_known(right, params)
            }
            ExprKind::Ident(h) => h
                .path
                .last()
                .is_some_and(|s| params.contains_key(&s.name.name)),
            // Anything else is not something this lint should judge.
            _ => false,
        }
    }
    let dims = match dt {
        DataType::IntegerVector { dimensions, .. } => dimensions,
        // A non-vector base carries no dimension to be unsure about.
        _ => return true,
    };
    let params = scope.params();
    dims.iter().all(|d| match d {
        PackedDimension::Range { left, right, .. } => {
            expr_known(left, params) && expr_known(right, params)
        }
        _ => false,
    })
}

/// §6.19: in an enum with an explicit base type, a member whose value is a
/// *sized* literal constant must match the base-type width.
fn check_enum_type(dt: &DataType, scope: ConstScope, errs: &mut Vec<String>) {
    let DataType::Enum(et) = dt else { return };
    // Sized-literal-width check requires an explicit base type.
    if let Some(base) = &et.base_type {
        let w = scope.type_width(base);
        if w != 0 && dim_names_resolve(base, scope) {
            for m in &et.members {
                if let Some(init) = &m.init {
                    if let ExprKind::Number(NumberLiteral::Integer { size: Some(s), .. }) =
                        &init.kind
                    {
                        if *s != w {
                            errs.push(format!(
                                "enum member '{}': sized literal width {} differs from the enum base \
                                 width {} (LRM 1800-2017 §6.19)",
                                m.name.name, s, w
                            ));
                        }
                    }
                }
            }
        }
    }
    check_enum_values(et, scope, errs);
}

/// True if `dt` (an enum base type) is a SIGNED integral type. `bit`/`logic`/
/// `reg` vectors default to unsigned; `byte`/`shortint`/`int`/`longint`/
/// `integer` default to signed; `time` is unsigned; no base type == `int`
/// (signed). An explicit `signed`/`unsigned` qualifier wins.
fn enum_base_is_signed(base: Option<&DataType>) -> bool {
    match base {
        None => true,
        Some(DataType::IntegerVector { signing, .. })
        | Some(DataType::Implicit { signing, .. }) => matches!(signing, Some(Signing::Signed)),
        Some(DataType::IntegerAtom { kind, signing, .. }) => match signing {
            Some(Signing::Signed) => true,
            Some(Signing::Unsigned) => false,
            None => !matches!(kind, IntegerAtomType::Time),
        },
        _ => true,
    }
}

/// If `e` (after unwrapping a leading unary `+`/`-`) is a *sized* integer
/// literal, return its declared bit-size. Used to recognize an enum
/// initializer that fits its base type by construction (`-4'sd1` in a 4-bit
/// base), which must not be flagged as out of range.
fn sized_literal_size(e: &Expression) -> Option<u32> {
    use xezim_core::ast::expr::UnaryOp;
    let inner = match &e.kind {
        ExprKind::Unary {
            op: UnaryOp::Minus | UnaryOp::Plus,
            operand,
        } => operand.as_ref(),
        _ => e,
    };
    if let ExprKind::Number(NumberLiteral::Integer { size: Some(s), .. }) = &inner.kind {
        Some(*s)
    } else {
        None
    }
}

/// True if `e` is a based literal containing an x/z digit (an unknown value).
fn expr_is_xz_number(e: &Expression) -> bool {
    if let ExprKind::Number(NumberLiteral::Integer { base, value, .. }) = &e.kind {
        if !matches!(base, NumberBase::Decimal) {
            return value
                .chars()
                .any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z' | '?'));
        }
    }
    false
}

/// True if `e` references a simulation-time system function ($time, $random,
/// …) anywhere — such an expression is not an elaboration-time constant.
fn expr_contains_syscall(e: &Expression) -> bool {
    let mut found = false;
    for_each_expr(e, &mut |x| {
        if matches!(&x.kind, ExprKind::SystemCall { .. }) {
            found = true;
        }
    });
    found
}

/// §6.19: value-domain rules for enum members. Only fires on IntegerVector /
/// IntegerAtom / default (`int`) bases whose width and signedness are known —
/// a typedef/struct base bails (conservative). Detects: a member value outside
/// the base type's range (explicit or auto-incremented / "inferred overflow"),
/// two members with the same value, an x/z-valued 2-state member, a
/// non-constant initializer, and an undefined/negative enum name-sequence bound.
fn check_enum_values(et: &EnumType, scope: ConstScope, errs: &mut Vec<String>) {
    let base = et.base_type.as_deref();
    // Only reason about built-in integral bases; a typedef/struct/enum base has
    // width/signedness we don't resolve here — skip to avoid false positives.
    match base {
        None
        | Some(DataType::IntegerVector { .. })
        | Some(DataType::IntegerAtom { .. })
        | Some(DataType::Implicit { .. }) => {}
        _ => return,
    }
    // Same trap as the sized-literal check above: a base whose width names a
    // parameter this map cannot resolve measures 1 bit, and every member then
    // looks out of range (and every one of them looks equal to every other).
    if base.is_some_and(|b| !dim_names_resolve(b, scope)) {
        return;
    }
    let width = base.map(|b| scope.type_width(b)).unwrap_or(32);
    if width == 0 || width > 64 {
        return;
    }
    let signed = enum_base_is_signed(base);
    let (min, max): (i128, i128) = if signed {
        (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
    } else {
        (0, (1i128 << width) - 1)
    };
    let mask: u128 = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    let mut next: i128 = 0;
    let mut seen: std::collections::HashMap<u128, String> = std::collections::HashMap::new();

    // One "value slot" of the enum: a plain member is one slot; a member with a
    // name range `foo[lo:hi]` is (hi-lo+1) slots, the FIRST of which takes the
    // initializer (if any) and the rest auto-increment.
    for m in &et.members {
        // Number of value slots this member contributes, plus a legality check
        // on the name-sequence bounds (§6.19: must be a defined, non-negative
        // constant).
        let count: i64 = match &m.range {
            None => 1,
            Some((lo_e, hi_e)) => {
                if expr_is_xz_number(lo_e) || expr_is_xz_number(hi_e) {
                    errs.push(format!(
                        "enum name sequence '{}' has an undefined (x/z) bound (LRM 1800-2017 §6.19)",
                        m.name.name
                    ));
                    return;
                }
                match (scope.value(lo_e), scope.value(hi_e)) {
                    (Some(l), Some(h)) => {
                        if l < 0 || h < 0 {
                            errs.push(format!(
                                "enum name sequence '{}' has a negative or zero bound (LRM 1800-2017 §6.19)",
                                m.name.name
                            ));
                            return;
                        }
                        (h - l).abs() + 1
                    }
                    // Non-constant bound (e.g. a parameter we can't fold): bail
                    // out of value tracking rather than risk a false positive.
                    _ => return,
                }
            }
        };

        for slot in 0..count {
            // The initializer applies to the first slot only.
            let val: i128 = if slot == 0 {
                if let Some(init) = &m.init {
                    match scope.fold(init) {
                        Folded::Value(v) => v as i128,
                        Folded::Hidden => return,
                        Folded::NotConstant => {
                            if expr_contains_syscall(init) {
                                errs.push(format!(
                                    "enum member '{}' initializer is not a constant expression (LRM 1800-2017 §6.19)",
                                    m.name.name
                                ));
                            }
                            // Value unknown — stop tracking to avoid false dup/range hits.
                            return;
                        }
                    }
                } else {
                    next
                }
            } else {
                next
            };

            let explicit = slot == 0 && m.init.is_some();
            // A SIZED literal initializer whose declared size fits the base
            // width is legal even if its signed value looks out of range — the
            // bits simply wrap into the base type (e.g. `-4'sd1` in a 4-bit
            // base == 4'b1111). Skip the numeric range check for it; the
            // sized-literal-width check above already rejects a size *mismatch*.
            let sized_fits = slot == 0
                && m.init
                    .as_ref()
                    .and_then(sized_literal_size)
                    .is_some_and(|s| s <= width);
            if !sized_fits && (val > max || val < min) {
                if explicit {
                    if val < 0 {
                        errs.push(format!(
                            "enum member '{}' has a negative value {} out of range for its base type (LRM 1800-2017 §6.19)",
                            m.name.name, val
                        ));
                    } else {
                        errs.push(format!(
                            "enum member '{}' has a value {} too large for its base type (LRM 1800-2017 §6.19)",
                            m.name.name, val
                        ));
                    }
                } else {
                    errs.push(format!(
                        "enum member '{}' has an inferred value {} that overflowed its base type (LRM 1800-2017 §6.19)",
                        m.name.name, val
                    ));
                }
            }
            let key = (val as u128) & mask;
            if let Some(prev) = seen.get(&key) {
                errs.push(format!(
                    "enum members '{}' and '{}' have the same value {} (LRM 1800-2017 §6.19)",
                    m.name.name, prev, key
                ));
            } else {
                seen.insert(key, m.name.name.clone());
            }
            next = val + 1;
        }
    }
}

/// §8.20: a `pure virtual` method (or any method qualified `pure`) is legal
/// only inside a *virtual* (abstract) class or an interface class. A concrete
/// class declaring one is an error.
fn check_class(
    c: &ClassDeclaration,
    classes: &HashMap<&str, &ClassDeclaration>,
    errs: &mut Vec<String>,
) {
    if !c.virtual_kw && !c.is_interface {
        for item in &c.items {
            if let ClassItem::Method(m) = item {
                let pure = m.qualifiers.contains(&ClassQualifier::Pure)
                    || matches!(m.kind, ClassMethodKind::PureVirtual(_));
                if pure {
                    errs.push(format!(
                        "class '{}': a pure virtual method is illegal in a non-virtual, \
                         non-interface class (LRM 1800-2017 §8.20)",
                        c.name.name
                    ));
                    break;
                }
            }
        }
    }
    // §8.26.4 (an interface class extending a type parameter) is a parse
    // error: the parser sees every base, the AST keeps only the first.
    // Per-method check: a constructor's `super.new(...)` is its first
    // statement. (An `output`/`inout` port default is legal, §13.5.3 of
    // 1800-2023.)
    let has_base = c.extends.is_some();
    // §8.10: a static method cannot access non-static members by bare name.
    // Collect non-static property and method names from this class and known
    // base classes (stopping at any static declaration that hides an inherited
    // non-static member of the same name).
    let mut nonstatic_props: HashSet<&str> = HashSet::new();
    let mut nonstatic_methods: HashSet<&str> = HashSet::new();
    let mut seen_props: HashSet<&str> = HashSet::new();
    let mut seen_methods: HashSet<&str> = HashSet::new();
    let mut visited_classes: HashSet<&str> = HashSet::new();
    let mut cur_cls: Option<&ClassDeclaration> = Some(c);
    while let Some(cls) = cur_cls {
        if !visited_classes.insert(cls.name.name.as_str()) || visited_classes.len() > 64 {
            break;
        }
        for it in &cls.items {
            match it {
                ClassItem::Property(p) => {
                    let is_st = p.qualifiers.contains(&ClassQualifier::Static);
                    for d in &p.declarators {
                        if seen_props.insert(d.name.name.as_str()) && !is_st {
                            nonstatic_props.insert(d.name.name.as_str());
                        }
                    }
                }
                ClassItem::Method(m) if !m.qualifiers.contains(&ClassQualifier::Extern) => {
                    let is_st = m.qualifiers.contains(&ClassQualifier::Static);
                    match &m.kind {
                        ClassMethodKind::Function(f) if f.name.name.name != "new" => {
                            if seen_methods.insert(f.name.name.name.as_str()) && !is_st {
                                nonstatic_methods.insert(f.name.name.name.as_str());
                            }
                        }
                        ClassMethodKind::Task(t) => {
                            if seen_methods.insert(t.name.name.name.as_str()) && !is_st {
                                nonstatic_methods.insert(t.name.name.name.as_str());
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        cur_cls = cls
            .extends
            .as_ref()
            .and_then(|e| classes.get(e.name.name.as_str()).copied());
    }
    for item in &c.items {
        // §8.3 Syntax 8-1 fn. 7–10, 25; §8.6, §8.10: check qualifier
        // exclusivity/duplicates, method specifiers, and static lifetime on
        // class methods.
        match item {
            ClassItem::Property(p) => {
                check_dup_qualifiers(&c.name.name, &p.qualifiers, errs);
                let has_local = p.qualifiers.contains(&ClassQualifier::Local);
                let has_prot = p.qualifiers.contains(&ClassQualifier::Protected);
                if has_local && has_prot {
                    errs.push(format!(
                        "class '{}': property cannot be both 'local' and 'protected' \
                         (IEEE 1800-2023 §8.3, §8.18)",
                        c.name.name
                    ));
                }
                if p.qualifiers.contains(&ClassQualifier::Rand)
                    && p.qualifiers.contains(&ClassQualifier::Randc)
                {
                    errs.push(format!(
                        "class '{}': property cannot be both 'rand' and 'randc' \
                         (IEEE 1800-2023 §8.3, §18.4)",
                        c.name.name
                    ));
                }
                if p.qualifiers.contains(&ClassQualifier::Pure)
                    || p.qualifiers.contains(&ClassQualifier::Extern)
                {
                    errs.push(format!(
                        "class '{}': property cannot have 'pure' or 'extern' qualifier \
                         (IEEE 1800-2023 §8.3)",
                        c.name.name
                    ));
                }
            }
            ClassItem::Method(m) => {
                check_dup_qualifiers(&c.name.name, &m.qualifiers, errs);
                let has_local = m.qualifiers.contains(&ClassQualifier::Local);
                let has_prot = m.qualifiers.contains(&ClassQualifier::Protected);
                if has_local && has_prot {
                    errs.push(format!(
                        "class '{}': method cannot be both 'local' and 'protected' \
                         (IEEE 1800-2023 §8.3, §8.18)",
                        c.name.name
                    ));
                }
                if m.qualifiers.contains(&ClassQualifier::Static)
                    && m.qualifiers.contains(&ClassQualifier::Virtual)
                {
                    errs.push(format!(
                        "class '{}': method cannot be both 'static' and 'virtual' \
                         (IEEE 1800-2023 §8.3, §8.10)",
                        c.name.name
                    ));
                }
                if m.qualifiers.contains(&ClassQualifier::Rand)
                    || m.qualifiers.contains(&ClassQualifier::Randc)
                {
                    errs.push(format!(
                        "class '{}': method cannot have 'rand' or 'randc' qualifier \
                         (IEEE 1800-2023 §8.3)",
                        c.name.name
                    ));
                }
                let (mname, specifier) = match &m.kind {
                    ClassMethodKind::Function(f)
                    | ClassMethodKind::PureVirtual(f)
                    | ClassMethodKind::Extern(f) => (f.name.name.name.as_str(), f.specifier),
                    ClassMethodKind::Task(t) => (t.name.name.name.as_str(), t.specifier),
                };
                let is_virt = m.qualifiers.contains(&ClassQualifier::Virtual);
                if let Some(spec) = specifier {
                    if spec.is_initial() && !is_virt {
                        errs.push(format!(
                            "class '{}': ':initial' specifier on method '{}' requires \
                             'virtual' (IEEE 1800-2023 §8.20.5)",
                            c.name.name, mname
                        ));
                    } else if (spec.is_extends() || spec.is_final()) && !is_virt && !has_base {
                        errs.push(format!(
                            "class '{}': method specifier on non-virtual method '{}' \
                             requires a base class or 'virtual' (IEEE 1800-2023 §8.20.5)",
                            c.name.name, mname
                        ));
                    }
                }
            }
            _ => {}
        }
        if let ClassItem::Method(m) = item {
            // §18.11: randomization callbacks are functions returning void
            // with no arguments, including declarations in derived classes
            // and extern prototypes. Check before dispatch can execute them.
            let (name, valid_hook) = match &m.kind {
                ClassMethodKind::Function(f)
                | ClassMethodKind::PureVirtual(f)
                | ClassMethodKind::Extern(f) => (
                    f.name.name.name.as_str(),
                    matches!(f.return_type, DataType::Void(_))
                        && f.ports.is_empty()
                        && f.strict_body_ports.is_empty(),
                ),
                ClassMethodKind::Task(t) => (t.name.name.name.as_str(), false),
            };
            if matches!(name, "pre_randomize" | "post_randomize") && !valid_hook {
                errs.push(format!(
                    "class '{}': '{}' must be a function returning void with no arguments \
                     (LRM 1800-2017 §18.11)",
                    c.name.name, name
                ));
            }
            // §8.10 / §8.11 / §8.15: non-static/root/ctor super rules, and
            // `this` reassignment rules.
            let is_static = m.qualifiers.contains(&ClassQualifier::Static);
            let (body_for_super, is_ctor) = match &m.kind {
                ClassMethodKind::Function(f) => (Some(&f.items), f.name.name.name == "new"),
                ClassMethodKind::Task(t) => (Some(&t.items), false),
                _ => (None, false),
            };
            if let Some(items) = body_for_super {
                if !has_base && !is_static {
                    let mut root_uses_super = false;
                    for st in items {
                        for_each_stmt_expr(st, &mut |e| {
                            for_each_expr(e, &mut |x| {
                                root_uses_super |= expr_is_super(x);
                            });
                        });
                    }
                    if root_uses_super {
                        errs.push(format!(
                            "class '{}': has no base class; 'super' is illegal (IEEE 1800-2023 §8.15)",
                            c.name.name
                        ));
                    }
                }
                if !is_ctor {
                    let mut bad_super_new = false;
                    for st in items {
                        for_each_stmt(st, &mut |s| {
                            bad_super_new |= stmt_is_super_new(s);
                        });
                        for_each_stmt_expr(st, &mut |e| {
                            for_each_expr(e, &mut |x| {
                                if let ExprKind::Call { func, .. } = &x.kind
                                    && let ExprKind::MemberAccess { expr, member } = &func.kind
                                    && member.name == "new"
                                    && expr_is_super(expr)
                                {
                                    bad_super_new = true;
                                }
                            });
                        });
                    }
                    if bad_super_new {
                        errs.push(format!(
                            "class '{}': super.new() can only be called from a class constructor (IEEE 1800-2023 §8.15)",
                            c.name.name
                        ));
                    }
                }
            }
            let method_items = match &m.kind {
                ClassMethodKind::Function(f) => &f.items,
                ClassMethodKind::Task(t) => &t.items,
                _ => continue,
            };
            if is_static {
                let mut uses_this = false;
                let mut uses_super = false;
                // §8.10 name resolution is lexical: a bare `Ident` that names
                // a non-static member is illegal only when it is NOT shadowed
                // by a formal or local declared in the same method. Collect
                // the method's own names first.
                let mut locals: HashSet<String> = HashSet::new();
                match &m.kind {
                    ClassMethodKind::Function(f) => locals.extend(
                        f.ports.iter().map(|p| p.name.name.as_str().to_string()),
                    ),
                    ClassMethodKind::Task(t) => locals.extend(
                        t.ports.iter().map(|p| p.name.name.as_str().to_string()),
                    ),
                    _ => {}
                }
                for st in method_items {
                    for_each_stmt(st, &mut |s| {
                        if let StatementKind::VarDecl { declarators, .. }
                        | StatementKind::ParamDecl { declarators, .. } = &s.kind
                        {
                            locals.extend(
                                declarators.iter().map(|d| d.name.name.as_str().to_string()),
                            );
                        }
                    });
                }
                let mut nonstatic_hits: Vec<String> = Vec::new();
                for st in method_items {
                    for_each_stmt_expr(st, &mut |e| {
                        for_each_expr(e, &mut |x| {
                            uses_this |= expr_is_this(x);
                            uses_super |= expr_is_super(x);
                            nonstatic_hits.extend(expr_nonstatic_hits(
                                x,
                                &nonstatic_props,
                                &nonstatic_methods,
                                &locals,
                            ));
                        });
                    });
                }
                if uses_this {
                    errs.push(format!(
                        "class '{}': a static method cannot reference 'this' \
                         (IEEE 1800-2023 §8.10, §8.11)",
                        c.name.name
                    ));
                }
                if uses_super {
                    errs.push(format!(
                        "class '{}': a static method cannot reference 'super' \
                         (IEEE 1800-2023 §8.10)",
                        c.name.name
                    ));
                }
                nonstatic_hits.sort();
                nonstatic_hits.dedup();
                if !nonstatic_hits.is_empty() {
                    errs.push(format!(
                        "class '{}': a static method cannot access non-static member(s) {} \
                         (IEEE 1800-2023 §8.10)",
                        c.name.name,
                        nonstatic_hits.join(", ")
                    ));
                }
            }
            // §8.11: `this = ...;` reassigns the handle and is illegal.
            let mut assigns_this = false;
            for st in method_items {
                for_each_stmt(st, &mut |s| {
                    if let StatementKind::BlockingAssign { lvalue, .. }
                    | StatementKind::NonblockingAssign { lvalue, .. } = &s.kind
                    {
                        if expr_is_this(lvalue) {
                            assigns_this = true;
                        }
                    }
                });
            }
            if assigns_this {
                errs.push(format!(
                    "class '{}': 'this' cannot be assigned (IEEE 1800-2017 §8.11)",
                    c.name.name
                ));
            }
            let (body, is_new) = match &m.kind {
                ClassMethodKind::Function(f) => (Some(&f.items), f.name.name.name == "new"),
                ClassMethodKind::Task(t) => (Some(&t.items), t.name.name.name == "new"),
                _ => continue,
            };
            // §8.7: `new` is a function with no return type. A constructor
            // declared as a task, with a void return type, or returning a
            // value (`return expr;`) is illegal and rejected by the reference
            // simulator.
            if is_new {
                match &m.kind {
                    ClassMethodKind::Task(_) => errs.push(format!(
                        "class '{}': a constructor cannot be a task (LRM 1800-2017 §8.7)",
                        c.name.name
                    )),
                    ClassMethodKind::Function(f) => {
                        if matches!(f.return_type, DataType::Void(_)) {
                            errs.push(format!(
                                "class '{}': a constructor cannot have a void return type \
                                 (LRM 1800-2017 §8.7)",
                                c.name.name
                            ));
                        }
                        let mut returns_val = false;
                        for st in &f.items {
                            for_each_stmt(st, &mut |s| {
                                if matches!(s.kind, StatementKind::Return(Some(_))) {
                                    returns_val = true;
                                }
                            });
                        }
                        if returns_val {
                            errs.push(format!(
                                "class '{}': a constructor cannot return a value \
                                 (IEEE 1800-2023 §8.7)",
                                c.name.name
                            ));
                        }
                    }
                    _ => {}
                }
            }
            if is_new && has_base {
                if let Some(stmts) = body {
                    check_super_new_first(stmts, errs);
                    if c.extends
                        .as_ref()
                        .is_some_and(|e| e.has_ctor_args && !e.default_args)
                        && stmts_have_any_super_new(stmts)
                    {
                        errs.push(format!(
                            "class '{}': cannot specify constructor arguments in both 'extends' and 'super.new()' (IEEE 1800-2023 §8.17)",
                            c.name.name
                        ));
                    }
                }
            }
        }
    }
    check_class_member_names(c, errs);
    // Recurse into nested classes regardless of this class's kind.
    for item in &c.items {
        if let ClassItem::Class(nested) = item {
            check_class(nested, classes, errs);
        }
    }
}

/// Flag duplicate member qualifiers on a class property or method (§8.3).
fn check_dup_qualifiers(cls: &str, quals: &[ClassQualifier], errs: &mut Vec<String>) {
    for i in 0..quals.len() {
        if quals[..i].contains(&quals[i]) {
            let label = match quals[i] {
                ClassQualifier::Static => "static",
                ClassQualifier::Protected => "protected",
                ClassQualifier::Local => "local",
                ClassQualifier::Rand => "rand",
                ClassQualifier::Randc => "randc",
                ClassQualifier::Virtual => "virtual",
                ClassQualifier::Pure => "pure",
                ClassQualifier::Extern => "extern",
                ClassQualifier::Const => "const",
            };
            errs.push(format!(
                "class '{cls}': duplicate '{label}' qualifier (IEEE 1800-2023 §8.3)"
            ));
        }
    }
}

/// §8.3 / §6.19: a class's properties, typedefs and the constants of the
/// enums it declares share one name space (`enum {A = 10} e; typedef int A;`
/// declares `A` twice).
fn check_class_member_names(c: &ClassDeclaration, errs: &mut Vec<String>) {
    fn enum_names(dt: &DataType) -> Vec<&str> {
        match dt {
            // `A[3]` declares A0..A2, not A.
            DataType::Enum(et) => et
                .members
                .iter()
                .filter(|m| m.range.is_none())
                .map(|m| m.name.name.as_str())
                .collect(),
            _ => Vec::new(),
        }
    }
    let mut names: Vec<&str> = Vec::new();
    for item in &c.items {
        match item {
            ClassItem::Property(p) => {
                names.extend(enum_names(&p.data_type));
                names.extend(p.declarators.iter().map(|d| d.name.name.as_str()));
            }
            ClassItem::Typedef(t) if !t.forward && !matches!(t.data_type, DataType::Void(_)) => {
                names.extend(enum_names(&t.data_type));
                names.push(&t.name.name);
            }
            _ => {}
        }
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for n in names {
        if !n.is_empty() && !seen.insert(n) {
            errs.push(format!(
                "class '{}': '{n}' is declared more than once (LRM 1800-2017 §8.3)",
                c.name.name
            ));
        }
    }
}

/// True if statement `s` is a bare `super.new(...)` call.
fn stmt_is_super_new(s: &Statement) -> bool {
    let StatementKind::Expr(e) = &s.kind else {
        return false;
    };
    let ExprKind::Call { func, .. } = &e.kind else {
        return false;
    };
    let ExprKind::MemberAccess { expr, member } = &func.kind else {
        return false;
    };
    if member.name != "new" {
        return false;
    }
    matches!(&expr.kind, ExprKind::Ident(h)
        if h.path.len() == 1 && h.path[0].name.name == "super")
}

/// A statement that may legally precede `super.new` (a local declaration, a
/// null statement, or a scope marker) — anything else is an executable
/// statement and makes a following `super.new` illegal.
fn is_leading_nonexec(s: &Statement) -> bool {
    matches!(
        s.kind,
        StatementKind::VarDecl { .. }
            | StatementKind::ParamDecl { .. }
            | StatementKind::Typedef(_)
            | StatementKind::Null
            | StatementKind::ScopePop
    )
}

/// §8.15: if a constructor calls `super.new(...)`, it must be the first
/// executable statement at top level (not nested in conditionals/loops, and
/// only local declarations may precede it).
fn check_super_new_first(stmts: &[Statement], errs: &mut Vec<String>) {
    let mut saw_nested = false;
    for s in stmts {
        for_each_stmt(s, &mut |sub| {
            if !std::ptr::eq(s, sub) && stmt_is_super_new(sub) {
                saw_nested = true;
            }
        });
    }
    if saw_nested {
        errs.push(
            "super.new(...) must be the first statement in the constructor (LRM 1800-2017 §8.15)"
                .to_string(),
        );
        return;
    }
    let Some(idx) = stmts.iter().position(stmt_is_super_new) else {
        return;
    };
    if stmts[..idx].iter().any(|s| !is_leading_nonexec(s)) {
        errs.push(
            "super.new(...) must be the first statement in the constructor (LRM 1800-2017 §8.15)"
                .to_string(),
        );
    }
}

fn stmts_have_any_super_new(stmts: &[Statement]) -> bool {
    let mut hit = false;
    for s in stmts {
        for_each_stmt(s, &mut |sub| {
            hit |= stmt_is_super_new(sub);
        });
    }
    hit
}

/// Collect every type NAME a module/interface/program declares itself:
/// `parameter type` / `localparam type` names (header and body) and local
/// typedef names, recursing through generate constructs. The §6.18 check
/// below runs over LIBRARY definitions that may never be elaborated, so
/// `elab.typedefs` knows nothing about their locals — without this set a
/// typedef chain rooted at a type parameter (`parameter type req_data_t =
/// logic; typedef req_data_t wbuf_data_t; typedef wbuf_data_t ...`), the
/// hpdcache/cva6 and black-parrot idiom, was reported as "base type not
/// declared" on every link of the chain.
fn collect_local_type_names(
    params: &[xezim_core::ast::decl::ParameterDeclaration],
    items: &[ModuleItem],
    out: &mut std::collections::HashSet<String>,
) {
    use xezim_core::ast::decl::ParameterKind;
    for p in params {
        if let ParameterKind::Type { assignments } = &p.kind {
            for a in assignments {
                out.insert(a.name.name.clone());
            }
        }
    }
    fn walk(items: &[ModuleItem], out: &mut std::collections::HashSet<String>) {
        use xezim_core::ast::decl::ParameterKind;
        for it in items {
            match it {
                ModuleItem::ParameterDeclaration(p) | ModuleItem::LocalparamDeclaration(p) => {
                    if let ParameterKind::Type { assignments } = &p.kind {
                        for a in assignments {
                            out.insert(a.name.name.clone());
                        }
                    }
                }
                ModuleItem::TypedefDeclaration(t) => {
                    out.insert(t.name.name.clone());
                }
                ModuleItem::GenerateRegion(g) => walk(&g.items, out),
                ModuleItem::GenerateIf(g) => {
                    for (_, branch) in &g.branches {
                        walk(branch, out);
                    }
                }
                ModuleItem::GenerateFor(g) => walk(&g.items, out),
                ModuleItem::GenerateCase(g) => {
                    for arm in &g.arms {
                        walk(&arm.items, out);
                    }
                }
                _ => {}
            }
        }
    }
    walk(items, out);
}

/// §6.18: a non-forward `typedef <T> name;` whose base type `<T>` is a bare,
/// undeclared simple identifier is an error. Conservative: only fires when the
/// base is a single-segment name (no `::`), is not a built-in keyword type, and
/// is absent from every elaborated type namespace (typedefs, classes, enums,
/// interfaces, packages, parameters).
fn check_typedef(
    t: &TypedefDeclaration,
    scope: ConstScope,
    local_types: &std::collections::HashSet<String>,
    errs: &mut Vec<String>,
) {
    let elab = scope.elab;
    if t.forward {
        return;
    }
    check_enum_type(&t.data_type, scope, errs);
    check_packed_dims(&t.data_type, elab, errs);
    check_unpacked_dims(&t.name.name, &t.dimensions, scope, errs);
    if let DataType::TypeReference { name, .. } = &t.data_type {
        // package-qualified (`pkg::T`) — out of scope for this conservative check
        if name.has_scope() {
            return;
        }
        let n = &name.name.name;
        if n.is_empty() {
            return;
        }
        if is_builtin_type(n) {
            return;
        }
        let known = local_types.contains(n.as_str())
            || elab.typedefs.contains_key(n)
            || elab.classes.contains_key(n)
            || elab.enum_members.contains_key(n)
            || elab.interfaces.contains(n)
            || elab.packages.contains(n)
            || elab.parameters.contains_key(n);
        if !known {
            errs.push(format!(
                "typedef '{}': base type '{}' is not declared (LRM 1800-2017 §6.18)",
                t.name.name, n
            ));
        }
    }
}

/// §6.18/§7.2: a packed-struct/union typedef whose member width references a
/// bare, undeclared identifier (e.g. `typedef struct packed { reg [A-1:0] a; }`
/// with no `A` in scope). Top-level only (see caller). Conservative: only
/// arithmetic-shaped width expressions are inspected, and an identifier counts
/// as declared if it is a known value parameter or a type-ish name.
fn check_struct_typedef_widths(
    t: &TypedefDeclaration,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    let DataType::Struct(su) = &t.data_type else {
        return;
    };
    for m in &su.members {
        let mut ids = Vec::new();
        dim_idents(&m.data_type, &mut ids);
        for id in ids {
            if !value_ident_declared(&id, elab) {
                errs.push(format!(
                    "typedef '{}': struct member width references undeclared identifier '{}' \
                     (LRM 1800-2017 §6.18)",
                    t.name.name, id
                ));
            }
        }
    }
}

fn value_ident_declared(id: &str, elab: &ElaboratedModule) -> bool {
    elab.parameters.contains_key(id)
        || elab.typedefs.contains_key(id)
        || elab.enum_members.contains_key(id)
}

/// Collect single-segment identifiers from the packed-dimension range
/// expressions of a data type (only the `[msb:lsb]` of a vector/implicit type).
fn dim_idents(dt: &DataType, out: &mut Vec<String>) {
    let dims = match dt {
        DataType::IntegerVector { dimensions, .. } => dimensions,
        DataType::Implicit { dimensions, .. } => dimensions,
        _ => return,
    };
    for d in dims {
        if let PackedDimension::Range { left, right, .. } = d {
            collect_idents(left, out);
            collect_idents(right, out);
        }
    }
}

/// Conservatively collect bare (single-segment) identifiers from an arithmetic
/// expression. Only descends pure operator/paren/conditional trees — never into
/// calls, indexing, or member access — so a function-call or array-based width
/// is never mistaken for an undeclared identifier.
/// `collect_idents` without the names core's binding resolved to a
/// declaration of their own definition (§23.9), an implicit net of that
/// definition included (§6.10): those are declared where they are used.
fn collect_unbound_idents(e: &Expression, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Ident(h) if h.path.len() == 1 => {
            if h.bound.as_decl().is_none() {
                out.push(h.path[0].name.name.clone());
            }
        }
        ExprKind::Unary { operand, .. } => collect_unbound_idents(operand, out),
        ExprKind::Binary { left, right, .. } => {
            collect_unbound_idents(left, out);
            collect_unbound_idents(right, out);
        }
        ExprKind::Paren(x) => collect_unbound_idents(x, out),
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            collect_unbound_idents(condition, out);
            collect_unbound_idents(then_expr, out);
            collect_unbound_idents(else_expr, out);
        }
        _ => {}
    }
}

fn collect_idents(e: &Expression, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Ident(h) if h.path.len() == 1 => {
            out.push(h.path[0].name.name.clone());
        }
        ExprKind::Unary { operand, .. } => collect_idents(operand, out),
        ExprKind::Binary { left, right, .. } => {
            collect_idents(left, out);
            collect_idents(right, out);
        }
        ExprKind::Paren(x) => collect_idents(x, out),
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            collect_idents(condition, out);
            collect_idents(then_expr, out);
            collect_idents(else_expr, out);
        }
        _ => {}
    }
}

fn is_builtin_type(n: &str) -> bool {
    matches!(
        n,
        "bit"
            | "logic"
            | "reg"
            | "byte"
            | "shortint"
            | "int"
            | "longint"
            | "integer"
            | "time"
            | "real"
            | "shortreal"
            | "realtime"
            | "string"
            | "chandle"
            | "event"
            | "void"
            | "wire"
            | "tri"
            | "wand"
            | "wor"
            | "uwire"
            | "signed"
            | "unsigned"
            | "genvar"
            | "type"
            | "enum"
            | "struct"
            | "union"
            // §15.3, §15.4, §9.7, §8.30: the built-in classes of package `std`,
            // visible in every scope.
            | "process"
            | "mailbox"
            | "semaphore"
            | "weak_reference"
            | "supply0"
            | "supply1"
    )
}

// ---------------------------------------------------------------------------
// §11.4.6 — wildcard-equality (`==?` / `!=?`) operand-type rule.
// ---------------------------------------------------------------------------

use xezim_core::ast::expr::BinaryOp;
use xezim_core::ast::types::SimpleType;

/// True if `dt` is a real or string type (non-integral for `==?`/`!=?`).
fn is_real_or_string(dt: &DataType) -> bool {
    matches!(
        dt,
        DataType::Real { .. }
            | DataType::Simple {
                kind: SimpleType::String,
                ..
            }
    )
}

/// One `==?`/`!=?` operand is illegal when it is a real/string literal or a
/// declared real/string variable.
fn wildcard_operand_illegal(
    e: &Expression,
    nonintegral: &std::collections::HashSet<String>,
) -> bool {
    match &e.kind {
        ExprKind::Number(NumberLiteral::Real(_)) => true,
        ExprKind::StringLiteral(_) => true,
        ExprKind::Ident(h) => {
            h.root.is_none()
                && h.path.len() == 1
                && h.path[0].selects.is_empty()
                && nonintegral.contains(&h.path[0].name.name)
        }
        _ => false,
    }
}

/// §11.4.6: the wildcard-equality operators `==?` and `!=?` require INTEGRAL
/// operands. A real- or string-typed operand is illegal.
fn check_wildcard_cmp(items: &[ModuleItem], _elab: &ElaboratedModule, errs: &mut Vec<String>) {
    // Names of real / string variables declared in this scope.
    let mut nonintegral: std::collections::HashSet<String> = std::collections::HashSet::new();
    for it in items {
        match it {
            ModuleItem::DataDeclaration(d) if is_real_or_string(&d.data_type) => {
                for decl in &d.declarators {
                    nonintegral.insert(decl.name.name.clone());
                }
            }
            ModuleItem::NetDeclaration(d) if is_real_or_string(&d.data_type) => {}
            _ => {}
        }
    }
    let scan = |e: &Expression, errs: &mut Vec<String>| {
        for_each_expr(e, &mut |x| {
            if let ExprKind::Binary { op, left, right } = &x.kind {
                if matches!(op, BinaryOp::WildcardEq | BinaryOp::WildcardNeq)
                    && (wildcard_operand_illegal(left, &nonintegral)
                        || wildcard_operand_illegal(right, &nonintegral))
                {
                    errs.push(
                        "wildcard-equality operator (==? / !=?) requires integral operands; \
                             a real or string operand is illegal (LRM 1800-2017 §11.4.6)"
                            .to_string(),
                    );
                }
            }
        });
    };
    for it in items {
        match it {
            ModuleItem::ParameterDeclaration(p) | ModuleItem::LocalparamDeclaration(p) => {
                if let xezim_core::ast::decl::ParameterKind::Data { assignments, .. } = &p.kind {
                    for a in assignments {
                        if let Some(init) = &a.init {
                            scan(init, errs);
                        }
                    }
                }
            }
            ModuleItem::DataDeclaration(d) => {
                for decl in &d.declarators {
                    if let Some(init) = &decl.init {
                        scan(init, errs);
                    }
                }
            }
            ModuleItem::ContinuousAssign(ca) => {
                for (l, r) in &ca.assignments {
                    scan(l, errs);
                    scan(r, errs);
                }
            }
            ModuleItem::AlwaysConstruct(a) => {
                for_each_stmt_expr(&a.stmt, &mut |e| scan(e, errs));
            }
            ModuleItem::InitialConstruct(i) => {
                for_each_stmt_expr(&i.stmt, &mut |e| scan(e, errs));
            }
            ModuleItem::FinalConstruct(fc) => {
                for_each_stmt_expr(&fc.stmt, &mut |e| scan(e, errs));
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// §23.6 — a hierarchical name through a named statement block must name
// something that block declares.
// ---------------------------------------------------------------------------

/// `U[0].V.a` where `V` is a named `begin`/`fork` block: the name after `V`
/// is looked up in `V` itself (§23.6 downward resolution), not in the
/// scopes around it. xezim's runtime resolver falls back outward and found
/// the generate block's `a`; the reference rejects the reference ("Failed to
/// find 'a' in hierarchical name"), as does ivtest pr1988302b.
///
/// Conservative: a label is only checked when it names nothing BUT statement
/// blocks design-wide (no instance, generate block, subroutine, variable or
/// net shares it), and a block's members are over-approximated as every
/// variable and nested block label anywhere in its body.
fn check_named_block_refs(defs: &[&SourceDefinition], errs: &mut Vec<String>) {
    let mut blocks: HashMap<String, HashSet<String>> = HashMap::new();
    let mut other: HashSet<String> = HashSet::new();
    // Data objects (variables, nets, ports, parameters, subroutines,
    // formals and block locals): a dotted name is a MEMBER select from such
    // a segment on (`resp.exception.valid` reads a struct field, §7.2), so
    // the walk below stops there instead of matching the next segment
    // against a same-named block label. Instance and generate names are
    // scopes and keep the walk going (`U[0].V.a`).
    let mut data: HashSet<String> = HashSet::new();
    fn param_names(params: &[ParameterDeclaration], out: &mut HashSet<String>) {
        for p in params {
            match &p.kind {
                ParameterKind::Data { assignments, .. } => {
                    out.extend(assignments.iter().map(|a| a.name.name.clone()));
                }
                ParameterKind::Type { assignments } => {
                    out.extend(assignments.iter().map(|a| a.name.name.clone()));
                }
            }
        }
    }
    fn ansi_port_names(ports: &PortList, out: &mut HashSet<String>) {
        match ports {
            PortList::Ansi(ps) => out.extend(ps.iter().map(|p| p.name.name.clone())),
            PortList::NonAnsi(ids) => out.extend(ids.iter().map(|i| i.name.clone())),
            PortList::Empty => {}
        }
    }

    fn block_members(stmts: &[Statement], out: &mut HashSet<String>) {
        for st in stmts {
            for_each_stmt(st, &mut |s| match &s.kind {
                StatementKind::VarDecl { declarators, .. }
                | StatementKind::ParamDecl { declarators, .. } => {
                    out.extend(declarators.iter().map(|d| d.name.name.clone()));
                }
                StatementKind::SeqBlock { name: Some(n), .. }
                | StatementKind::ParBlock { name: Some(n), .. } => {
                    out.insert(n.name.clone());
                }
                _ => {}
            });
        }
    }
    fn note_stmt(st: &Statement, blocks: &mut HashMap<String, HashSet<String>>) {
        for_each_stmt(st, &mut |s| {
            if let StatementKind::SeqBlock {
                name: Some(n),
                stmts,
            }
            | StatementKind::ParBlock {
                name: Some(n),
                stmts,
                ..
            } = &s.kind
            {
                block_members(stmts, blocks.entry(n.name.clone()).or_default());
            }
        });
    }
    fn walk_items<'a>(
        items: &'a [ModuleItem],
        stmts: &mut Vec<&'a Statement>,
        exprs: &mut Vec<&'a Expression>,
        other: &mut HashSet<String>,
        data: &mut HashSet<String>,
    ) {
        for it in items {
            match it {
                ModuleItem::InitialConstruct(i) => stmts.push(&i.stmt),
                ModuleItem::AlwaysConstruct(a) => stmts.push(&a.stmt),
                ModuleItem::FinalConstruct(f) => stmts.push(&f.stmt),
                ModuleItem::TaskDeclaration(t) => {
                    other.insert(t.name.name.name.clone());
                    data.insert(t.name.name.name.clone());
                    data.extend(t.ports.iter().map(|p| p.name.name.clone()));
                    stmts.extend(t.items.iter());
                }
                ModuleItem::FunctionDeclaration(f) => {
                    other.insert(f.name.name.name.clone());
                    data.insert(f.name.name.name.clone());
                    data.extend(f.ports.iter().map(|p| p.name.name.clone()));
                    stmts.extend(f.items.iter());
                }
                ModuleItem::ParameterDeclaration(p) | ModuleItem::LocalparamDeclaration(p) => {
                    param_names(std::slice::from_ref(p), data)
                }
                ModuleItem::ContinuousAssign(ca) => {
                    for (l, r) in &ca.assignments {
                        exprs.push(l);
                        exprs.push(r);
                    }
                }
                ModuleItem::ModuleInstantiation(mi) => {
                    other.extend(mi.instances.iter().map(|h| h.name.name.clone()));
                }
                ModuleItem::DataDeclaration(d) => {
                    other.extend(d.declarators.iter().map(|x| x.name.name.clone()));
                    data.extend(d.declarators.iter().map(|x| x.name.name.clone()));
                }
                ModuleItem::NetDeclaration(d) => {
                    other.extend(d.declarators.iter().map(|x| x.name.name.clone()));
                    data.extend(d.declarators.iter().map(|x| x.name.name.clone()));
                }
                ModuleItem::GenerateRegion(g) => walk_items(&g.items, stmts, exprs, other, data),
                ModuleItem::GenerateIf(g) => {
                    other.extend(g.branch_labels.iter().flatten().cloned());
                    for (_, b) in &g.branches {
                        walk_items(b, stmts, exprs, other, data);
                    }
                }
                ModuleItem::GenerateFor(g) => {
                    other.extend(g.name.iter().cloned());
                    walk_items(&g.items, stmts, exprs, other, data);
                }
                ModuleItem::GenerateCase(g) => {
                    for arm in &g.arms {
                        other.extend(arm.label.iter().cloned());
                        walk_items(&arm.items, stmts, exprs, other, data);
                    }
                }
                _ => {}
            }
        }
    }
    let mut stmts: Vec<&Statement> = Vec::new();
    let mut exprs: Vec<&Expression> = Vec::new();
    for def in defs {
        let items = match def {
            SourceDefinition::Module(m) => {
                param_names(&m.params, &mut data);
                ansi_port_names(&m.ports, &mut data);
                &m.items
            }
            SourceDefinition::Interface(m) => {
                param_names(&m.params, &mut data);
                ansi_port_names(&m.ports, &mut data);
                &m.items
            }
            SourceDefinition::Program(m) => {
                param_names(&m.params, &mut data);
                ansi_port_names(&m.ports, &mut data);
                &m.items
            }
            _ => continue,
        };
        walk_items(items, &mut stmts, &mut exprs, &mut other, &mut data);
    }
    for st in &stmts {
        note_stmt(st, &mut blocks);
        for_each_stmt(st, &mut |s| {
            if let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &s.kind
            {
                data.extend(declarators.iter().map(|d| d.name.name.clone()));
            }
        });
    }
    blocks.retain(|label, _| !other.contains(label));
    if blocks.is_empty() {
        return;
    }
    // `U[0].V.a` parses as nested member accesses over an index; flatten the
    // scope segments (selects do not add one).
    fn segments(e: &Expression, out: &mut Vec<String>) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => {
                out.extend(h.path.iter().map(|s| s.name.name.clone()));
                true
            }
            ExprKind::Index { expr, .. } => segments(expr, out),
            ExprKind::MemberAccess { expr, member } => {
                segments(expr, out) && {
                    out.push(member.name.clone());
                    true
                }
            }
            _ => false,
        }
    }
    let check = |e: &Expression, errs: &mut Vec<String>| {
        if !matches!(e.kind, ExprKind::Ident(_) | ExprKind::MemberAccess { .. }) {
            return;
        }
        let mut segs = Vec::new();
        if !segments(e, &mut segs) {
            return;
        }
        for w in segs.windows(2) {
            if data.contains(&w[0]) {
                break;
            }
            let Some(members) = blocks.get(&w[0]) else {
                continue;
            };
            if !members.contains(&w[1]) {
                let msg = format!(
                    "'{}' is not declared in block '{}' (hierarchical name '{}', IEEE \
                     1800-2017 §23.6)",
                    w[1],
                    w[0],
                    segs.join(".")
                );
                if !errs.contains(&msg) {
                    errs.push(msg);
                }
                return;
            }
        }
    };
    for st in &stmts {
        for_each_stmt_expr(st, &mut |e| for_each_expr(e, &mut |x| check(x, errs)));
    }
    for e in &exprs {
        for_each_expr(e, &mut |x| check(x, errs));
    }
}

// ---------------------------------------------------------------------------
// §24.3 — constructs illegal inside a program block.
// ---------------------------------------------------------------------------

/// §24.3: a program block may not contain always procedures or module/gate
/// instantiations.
fn check_program_items(items: &[ModuleItem], errs: &mut Vec<String>) {
    for it in items {
        match it {
            ModuleItem::AlwaysConstruct(_) => errs.push(
                "an always procedure is not allowed in a program block (LRM 1800-2017 §24.3)"
                    .to_string(),
            ),
            ModuleItem::ModuleInstantiation(_) => errs.push(
                "a module instantiation is not allowed in a program block (LRM 1800-2017 §24.3)"
                    .to_string(),
            ),
            ModuleItem::GateInstantiation(_) => errs.push(
                "a gate instantiation is not allowed in a program block (LRM 1800-2017 §24.3)"
                    .to_string(),
            ),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// §7.4 / §7.10 — illegal packed & unpacked dimensions.
// ---------------------------------------------------------------------------

/// Packed dimensions carried directly by a data type, if any.
fn packed_dims_of(dt: &DataType) -> &[PackedDimension] {
    match dt {
        DataType::IntegerVector { dimensions, .. }
        | DataType::Implicit { dimensions, .. }
        | DataType::TypeReference { dimensions, .. } => dimensions,
        _ => &[],
    }
}

/// §7.4.1: an unsized packed dimension `[]` is not allowed on an ordinary
/// net/variable declaration.
fn check_packed_dims(dt: &DataType, _elab: &ElaboratedModule, errs: &mut Vec<String>) {
    for pd in packed_dims_of(dt) {
        if let PackedDimension::Unsized(_) = pd {
            errs.push(
                "an unsized packed dimension `[]` is not allowed here (LRM 1800-2017 §7.4.1)"
                    .to_string(),
            );
        }
    }
}

/// §7.4/§7.10: unpacked-dimension legality for a declarator.
///  - a fixed-size array dimension `[N]` must have N > 0;
///  - a queue bound `[$:N]` must be a defined, non-negative constant.
fn check_unpacked_dims(
    name: &str,
    dims: &[UnpackedDimension],
    scope: ConstScope,
    errs: &mut Vec<String>,
) {
    for d in dims {
        match d {
            UnpackedDimension::Expression { expr, .. } => {
                // Same confidence gate as the §11.5.1 zero-width check: the
                // const evaluator answers 0 for references it cannot resolve
                // (struct-parameter members, per-instance type params), and
                // cva6's `logic [W-1:0] mem[$clog2(Cfg.MemWords)]`-style
                // declarations were rejected as size-0 arrays on legal RTL.
                if !width_is_confident(expr, scope) {
                    continue;
                }
                if let Some(v) = scope.value(expr) {
                    if v <= 0 {
                        errs.push(format!(
                            "array '{}' dimension size must be greater than zero (LRM 1800-2017 §7.4)",
                            name
                        ));
                    }
                }
            }
            // §7.4.2: `[N]` with a bare name parses as an associative
            // dimension keyed by the type `N`; it is a fixed size when `N`
            // names a constant of this scope and no type (#893).
            UnpackedDimension::Associative {
                data_type: Some(dt),
                ..
            } => {
                let DataType::TypeReference {
                    name: key,
                    dimensions,
                    type_args,
                    ..
                } = dt.as_ref()
                else {
                    continue;
                };
                if key.has_scope() || !dimensions.is_empty() || !type_args.is_empty() {
                    continue;
                }
                let n = key.name.name.as_str();
                if scope.elab.typedefs.contains_key(n) || scope.elab.classes.contains_key(n) {
                    continue;
                }
                if let Some(v) = scope.param(n).and_then(|v| v.to_i64()) {
                    if v <= 0 {
                        errs.push(format!(
                            "array '{}' dimension size must be greater than zero (LRM 1800-2017 §7.4)",
                            name
                        ));
                    }
                }
            }
            UnpackedDimension::Queue {
                max_size: Some(bound),
                ..
            } => {
                if expr_is_xz_number(bound) {
                    errs.push(format!(
                        "queue '{}' bound must be a defined value (LRM 1800-2017 §7.10)",
                        name
                    ));
                } else {
                    match scope.fold(bound) {
                        Folded::Value(v) if v <= 0 => errs.push(format!(
                            "queue '{}' bound must be positive (LRM 1800-2017 §7.10)",
                            name
                        )),
                        Folded::NotConstant => errs.push(format!(
                            "queue '{}' bound must be a constant (LRM 1800-2017 §7.10)",
                            name
                        )),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// §6.8 — the dynamic-array `new[]` constructor target.
// ---------------------------------------------------------------------------

/// True if `e` is a `new`-construction expression (`new(...)` / `new[...]`),
/// which the parser lowers to `Call { func: Ident("new"), .. }`.
fn is_new_construction(e: &Expression) -> bool {
    if let ExprKind::Call { func, .. } = &e.kind {
        if let ExprKind::Ident(h) = &func.kind {
            return h.root.is_none() && h.path.len() == 1 && h.path[0].name.name == "new";
        }
    }
    false
}

/// §6.8/§7.5: the `new[n]` array constructor may only initialize a *dynamic*
/// array. Assigning it to a fixed integral (packed) variable with no unpacked
/// `[]` dimension is illegal (e.g. `logic [1:0] a = new[4];`).
fn check_new_array_target(dt: &DataType, decl: &VarDeclarator, errs: &mut Vec<String>) {
    let Some(init) = &decl.init else { return };
    if !is_new_construction(init) {
        return;
    }
    let has_dynamic_dim = matches!(decl.dimensions.first(), Some(UnpackedDimension::Unsized(_)));
    if has_dynamic_dim {
        return;
    }
    let is_plain_integral = matches!(
        dt,
        DataType::IntegerVector { .. } | DataType::IntegerAtom { .. } | DataType::Implicit { .. }
    );
    // Reject integral/scalar targets AND any declaration whose outermost
    // unpacked dimension is not `[]` (fixed array, queue, assoc, `arr[1][2][]`).
    if is_plain_integral || !decl.dimensions.is_empty() {
        errs.push(format!(
            "the `new[]` array constructor may only initialize a dynamic array, not '{}' \
             (LRM 1800-2017 §7.5)",
            decl.name.name
        ));
    }
}

// ---------------------------------------------------------------------------
// §23.3.2 — named port connection must name a real port.
// ---------------------------------------------------------------------------

use std::collections::{HashMap, HashSet};
use xezim_core::ast::module::PortList;

/// Set of declared port names for a module/interface/program, or None when the
/// port list is empty/unknown (so no connection is ever flagged against it).
fn port_names(pl: &PortList) -> Option<HashSet<String>> {
    match pl {
        PortList::Ansi(ports) => Some(ports.iter().map(|p| p.name.name.clone()).collect()),
        PortList::NonAnsi(names) => Some(names.iter().map(|n| n.name.clone()).collect()),
        PortList::Empty => None,
    }
}

/// Build name -> declared-port-name-set for every module/interface/program.
fn build_port_map(defs: &[&SourceDefinition]) -> HashMap<String, HashSet<String>> {
    let mut m = HashMap::new();
    for def in defs {
        let (name, pl) = match def {
            SourceDefinition::Module(md) => (&md.name.name, &md.ports),
            SourceDefinition::Interface(id) => (&id.name.name, &id.ports),
            SourceDefinition::Program(pd) => (&pd.name.name, &pd.ports),
            _ => continue,
        };
        if let Some(set) = port_names(pl) {
            m.insert(name.clone(), set);
        }
    }
    m
}

/// The definitions some elaborated instance may come from: the root, the
/// definition of every elaborated instance, and whatever an instantiation in
/// one of those reaches in the source (in any generate branch, or bound in
/// with `bind`), so the set errs on the side of checking. Port connections
/// are checked at elaboration (§23.3.2, §23.3.3), so a definition outside the
/// set — another top-level module that `-s` did not select — has none of its
/// instantiations judged. None when the elaboration recorded no instances.
fn elaborated_definitions(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
) -> Option<HashSet<String>> {
    if elab.instances.is_empty() {
        return None;
    }
    fn instantiated(items: &[ModuleItem], out: &mut Vec<String>) {
        for it in items {
            match it {
                ModuleItem::ModuleInstantiation(mi) => out.push(mi.module_name.name.clone()),
                ModuleItem::Bind(b) => out.push(b.instantiation.module_name.name.clone()),
                ModuleItem::GenerateRegion(g) => instantiated(&g.items, out),
                ModuleItem::GenerateIf(g) => {
                    g.branches.iter().for_each(|(_, i)| instantiated(i, out))
                }
                ModuleItem::GenerateFor(g) => instantiated(&g.items, out),
                ModuleItem::GenerateCase(g) => {
                    g.arms.iter().for_each(|a| instantiated(&a.items, out))
                }
                _ => {}
            }
        }
    }
    let mut kids: HashMap<&str, Vec<String>> = HashMap::new();
    let mut bound: Vec<String> = Vec::new();
    for def in defs {
        let (name, items) = match def {
            SourceDefinition::Module(m) => (&m.name.name, &m.items),
            SourceDefinition::Interface(m) => (&m.name.name, &m.items),
            SourceDefinition::Program(m) => (&m.name.name, &m.items),
            _ => continue,
        };
        let mut out = Vec::new();
        instantiated(items, &mut out);
        bound.extend(items.iter().filter_map(|it| match it {
            ModuleItem::Bind(b) => Some(b.instantiation.module_name.name.clone()),
            _ => None,
        }));
        kids.insert(name.as_str(), out);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack: Vec<String> = std::iter::once(elab.name.clone())
        .chain(elab.instances.iter().map(|i| i.def_name.to_string()))
        .chain(bound)
        .chain(
            elab.resolved_binds
                .values()
                .flatten()
                .map(|b| b.instantiation.module_name.name.clone()),
        )
        .collect();
    while let Some(n) = stack.pop() {
        if let Some(k) = kids.get(n.as_str()) {
            stack.extend(k.iter().filter(|k| !seen.contains(*k)).cloned());
        }
        seen.insert(n);
    }
    Some(seen)
}

/// §23.3.2: a `.name(...)` (or `.name` implicit) connection in an instantiation
/// must refer to a port that the target module actually declares.
fn check_instantiations(
    items: &[ModuleItem],
    port_map: &HashMap<String, HashSet<String>>,
    errs: &mut Vec<String>,
) {
    for it in items {
        let ModuleItem::ModuleInstantiation(inst) = it else {
            continue;
        };
        let Some(ports) = port_map.get(&inst.module_name.name) else {
            continue; // unknown target (primitive, library cell, ...) — skip
        };
        for instance in &inst.instances {
            for conn in &instance.connections {
                if let Some(name) = conn.named_port() {
                    if !ports.contains(&name.name) {
                        errs.push(format!(
                            "port '{}' is not a port of module '{}' (LRM 1800-2017 §23.3.2)",
                            name.name, inst.module_name.name
                        ));
                    }
                }
            }
        }
    }
}

/// Names visible in a module scope for implicit-port matching. Returns None
/// (bailing the check) when the scope can gain names we don't track here — any
/// package import or generate construct — to avoid false positives.
fn collect_scope_names(
    ports: &PortList,
    items: &[ModuleItem],
    allow_implicit_nets: bool,
) -> Option<HashSet<String>> {
    use xezim_core::ast::decl::ParameterKind;
    let mut names: HashSet<String> = HashSet::new();
    match ports {
        PortList::Ansi(ps) => {
            for p in ps {
                names.insert(p.name.name.clone());
            }
        }
        PortList::NonAnsi(ns) => {
            for n in ns {
                names.insert(n.name.clone());
            }
        }
        PortList::Empty => {}
    }
    for it in items {
        match it {
            ModuleItem::ImportDeclaration(_)
            | ModuleItem::GenerateRegion(_)
            | ModuleItem::GenerateIf(_)
            | ModuleItem::GenerateFor(_)
            | ModuleItem::GenerateCase(_) => return None,
            ModuleItem::NetDeclaration(d) => {
                for decl in &d.declarators {
                    names.insert(decl.name.name.clone());
                }
            }
            ModuleItem::DataDeclaration(d) => {
                for decl in &d.declarators {
                    names.insert(decl.name.name.clone());
                }
            }
            ModuleItem::PortDeclaration(d) => {
                for decl in &d.declarators {
                    names.insert(decl.name.name.clone());
                }
            }
            ModuleItem::ParameterDeclaration(p) | ModuleItem::LocalparamDeclaration(p) => {
                if let ParameterKind::Data { assignments, .. } = &p.kind {
                    for a in assignments {
                        names.insert(a.name.name.clone());
                    }
                }
            }
            ModuleItem::GenvarDeclaration(g) => {
                for n in &g.names {
                    names.insert(n.name.clone());
                }
            }
            // Instance names (esp. interface instances) are valid connection
            // targets — e.g. `test_if test_intf(...)` then `.*` binding a
            // `test_if` port. Include them so those don't read as "missing".
            ModuleItem::ModuleInstantiation(mi) => {
                for inst in &mi.instances {
                    names.insert(inst.name.name.clone());
                    // §6.10: an undeclared identifier in an instance's port
                    // connection list is an implicit scalar net of this scope,
                    // so a `.name` / `.*` elsewhere in the scope binds to it.
                    if allow_implicit_nets {
                        for conn in &inst.connections {
                            match conn {
                                xezim_core::ast::decl::PortConnection::Ordered(Some(e))
                                | xezim_core::ast::decl::PortConnection::Named {
                                    expr: Some(e),
                                    ..
                                } => collect_implicit_net_names(e, &mut names),
                                xezim_core::ast::decl::PortConnection::NamedIdent {
                                    actual, ..
                                } => {
                                    names.insert(actual.name.clone());
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some(names)
}

/// The identifiers of a port actual that §6.10 declares as implicit nets when
/// nothing else declares them: the same operand walk as elaboration's
/// `collect_implicit_net_candidates` (xezim-core), which creates those nets
/// before the instances of the scope are connected.
fn collect_implicit_net_names(e: &Expression, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
            out.insert(h.path[0].name.name.clone());
        }
        ExprKind::Unary { operand, .. } => collect_implicit_net_names(operand, out),
        ExprKind::Binary { left, right, .. } => {
            collect_implicit_net_names(left, out);
            collect_implicit_net_names(right, out);
        }
        ExprKind::Paren(inner) => collect_implicit_net_names(inner, out),
        ExprKind::Concatenation(parts) => {
            for p in parts {
                collect_implicit_net_names(p, out);
            }
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            collect_implicit_net_names(condition, out);
            collect_implicit_net_names(then_expr, out);
            collect_implicit_net_names(else_expr, out);
        }
        _ => {}
    }
}

/// §23.3.2.2/§23.3.2.4: an implicit `.name` connection and a `.*` wildcard
/// connection each require a same-named signal to exist in the instantiating
/// scope. Flags a `.name` / `.*` port with no matching signal.
fn check_implicit_ports(
    ports: &PortList,
    items: &[ModuleItem],
    allow_implicit_nets: bool,
    port_map: &HashMap<String, HashSet<String>>,
    errs: &mut Vec<String>,
) {
    let has_implicit_or_wildcard = items.iter().any(|it| {
        let ModuleItem::ModuleInstantiation(inst) = it else {
            return false;
        };
        inst.instances.iter().any(|instance| {
            instance.connections.iter().any(|conn| {
                matches!(
                    conn,
                    xezim_core::ast::decl::PortConnection::Wildcard
                        | xezim_core::ast::decl::PortConnection::Named {
                            expr: None,
                            implicit: true,
                            ..
                        }
                )
            })
        })
    });
    if !has_implicit_or_wildcard {
        return;
    }
    let Some(scope) = collect_scope_names(ports, items, allow_implicit_nets) else {
        return;
    };
    for it in items {
        let ModuleItem::ModuleInstantiation(inst) = it else {
            continue;
        };
        for instance in &inst.instances {
            // Ports explicitly listed by name (`.p(...)` or the no-connect `.p()`)
            // are NOT filled by `.*` and impose no implicit-net requirement.
            let explicit: HashSet<String> = instance
                .connections
                .iter()
                .filter_map(|c| c.named_port().map(|name| name.name.clone()))
                .collect();
            for conn in &instance.connections {
                match conn {
                    // Only a parenthesis-free `.name` (implicit: true) requires a
                    // same-named net; `.name()` is an explicit no-connect.
                    xezim_core::ast::decl::PortConnection::Named {
                        name,
                        expr: None,
                        implicit: true,
                    } if !scope.contains(&name.name) => {
                        errs.push(format!(
                            "implicit port connection '.{}' has no matching signal in the \
                             enclosing scope (LRM 1800-2017 §23.3.2.2)",
                            name.name
                        ));
                    }
                    xezim_core::ast::decl::PortConnection::Wildcard => {
                        if let Some(tports) = port_map.get(&inst.module_name.name) {
                            // §23.3.2.4: `.*` connects only ports that have a
                            // name; a non-ANSI null port or unnamed port
                            // expression (the parser's placeholder) is not
                            // connected and so cannot be missing.
                            let mut missing: Vec<&String> = tports
                                .iter()
                                .filter(|p| {
                                    !scope.contains(*p)
                                        && !explicit.contains(*p)
                                        && !xezim_core::elaborate::is_unnamed_port_placeholder(p)
                                })
                                .collect();
                            missing.sort();
                            for p in missing {
                                errs.push(format!(
                                    "wildcard port connection (.*) found no matching signal for \
                                 port '{}' (LRM 1800-2017 §23.3.2.4)",
                                    p
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// §9.2.1: a plain `always` whose body contains NO timing control anywhere
/// (`#delay`, `@event`, `wait`, or an intra-assignment delay) can never yield —
/// executing it is an infinite zero-time loop. xezim used to classify such a
/// block as combinational with self-written vars dropped from the sensitivity
/// list, so it silently ran ONCE and never again (silent wrongness, not even a
/// hang). Commercial tools and ivtest's br991b expect a compile error.
///
/// Over-reject guards: any user TASK call is assumed potentially timed (the
/// delay may live in the task body), and `always_comb`/`always_latch`/
/// `always_ff` are governed by their own §9.2.2 rules, not this one.
fn check_always_has_timing_control(
    a: &crate::ast::decl::AlwaysConstruct,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    use crate::ast::decl::AlwaysKind;
    if a.kind != AlwaysKind::Always {
        return;
    }
    fn stmt_may_yield(st: &crate::ast::stmt::Statement) -> bool {
        use crate::ast::expr::ExprKind;
        use crate::ast::stmt::StatementKind as SK;
        // Intra-assignment delay / event / cycle controls were canonicalized
        // to marker calls by the pre-parse rewrite (`crate::intra_delay`).
        let intra_timed = |rvalue: &crate::ast::expr::Expression| {
            matches!(&rvalue.kind, ExprKind::SystemCall { name, .. }
                if name.contains("__xz_intra_"))
        };
        match &st.kind {
            SK::TimingControl { .. } | SK::Wait { .. } | SK::WaitFork => true,
            SK::BlockingAssign { rvalue, .. } => intra_timed(rvalue),
            // An NBA with an explicit delay (`x <= #5 y`) yields time.
            SK::NonblockingAssign { delay, rvalue, .. } => delay.is_some() || intra_timed(rvalue),
            // A user task may contain the timing control — cannot prove
            // otherwise here, so treat the block as legal. A task enable
            // without parentheses (`always my_task;`) is a bare name.
            SK::Expr(e) => matches!(&e.kind, ExprKind::Call { .. } | ExprKind::Ident(_)),
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                stmts.iter().any(stmt_may_yield)
            }
            SK::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                stmt_may_yield(then_stmt)
                    || else_stmt.as_deref().map(stmt_may_yield).unwrap_or(false)
            }
            SK::Case { items, .. } => items.iter().any(|it| stmt_may_yield(&it.stmt)),
            SK::Forever { body }
            | SK::Repeat { body, .. }
            | SK::While { body, .. }
            | SK::DoWhile { body, .. }
            | SK::For { body, .. }
            | SK::Foreach { body, .. } => stmt_may_yield(body),
            _ => false,
        }
    }
    if !stmt_may_yield(&a.stmt) {
        let at = xezim_core::elaborate::span_location(elab, a.span)
            .unwrap_or_else(|| format!("byte {}..{}", a.span.start, a.span.end));
        errs.push(format!(
            "`always` block with no timing control anywhere in its body — it can never \
yield, so simulated time cannot advance (IEEE 1800-2017 §9.2.1). Add a `#delay`, \
`@(...)`, or `wait`, or use `always_comb` (at {})",
            at
        ));
    }
}

/// package name -> the names it declares (not the ones it imports). An
/// imported one may be what a module-level reference means, so the
/// declaration checks leave those alone.
fn package_decls(defs: &[&SourceDefinition]) -> HashMap<String, HashSet<String>> {
    use xezim_core::ast::decl::{PackageItem, ParameterKind};
    let mut map = HashMap::new();
    for def in defs {
        let SourceDefinition::Package(p) = def else {
            continue;
        };
        let out: &mut HashSet<String> = map.entry(p.name.name.clone()).or_default();
        for it in &p.items {
            match it {
                PackageItem::Parameter(pd) => match &pd.kind {
                    ParameterKind::Data { assignments, .. } => {
                        out.extend(assignments.iter().map(|a| a.name.name.clone()))
                    }
                    ParameterKind::Type { assignments } => {
                        out.extend(assignments.iter().map(|a| a.name.name.clone()))
                    }
                },
                PackageItem::Data(d) => {
                    out.extend(d.declarators.iter().map(|v| v.name.name.clone()));
                    if let DataType::Enum(et) = &d.data_type {
                        out.extend(et.members.iter().map(|m| m.name.name.clone()));
                    }
                }
                PackageItem::Typedef(td) => {
                    out.insert(td.name.name.clone());
                    if let DataType::Enum(et) = &td.data_type {
                        out.extend(et.members.iter().map(|m| m.name.name.clone()));
                    }
                }
                // §8.24 / §26.3: an out-of-block class method belongs to
                // its class, not to the package's imported namespace.
                PackageItem::Function(f) if f.name.scopes.is_empty() => {
                    out.insert(f.name.name.name.clone());
                }
                PackageItem::Task(t) if t.name.scopes.is_empty() => {
                    out.insert(t.name.name.name.clone());
                }
                PackageItem::Class(c) => {
                    out.insert(c.name.name.clone());
                }
                _ => {}
            }
        }
    }
    map
}

/// True when `n` names something the elaborated top module declares.
fn top_declares(n: &str, elab: &ElaboratedModule) -> bool {
    elab.parameters.contains_key(n)
        || elab.signals.contains_key(n)
        || elab.enum_members.contains_key(n)
        || elab.typedefs.contains_key(n)
        || elab.classes.contains_key(n)
        || elab.functions.contains_key(n)
        || elab.arrays.contains_key(n)
        || elab.arrays_2d.contains_key(n)
        || elab.arrays_nd.contains_key(n)
        || elab.associative_arrays.contains_key(n)
        || elab.dynamic_arrays.contains(n)
        || elab.queue_vars.contains(n)
        || elab.interfaces.contains(n)
        || elab.packages.contains(n)
}

/// §6.20.2: a parameter's value cannot depend on itself, directly
/// (`parameter A = A + 6;`) or through other parameters (`parameter A = B;
/// parameter B = A;`). In the top module a name declared nowhere
/// (`parameter x = y ? a : b;` without `b`) is rejected too, even in an
/// operand the value does not select. An acyclic forward reference is
/// resolved (the reference simulator rejects that too; xezim keeps it).
fn check_param_value_refs(
    params: &[xezim_core::ast::decl::ParameterDeclaration],
    items: &[ModuleItem],
    is_top: bool,
    pkg_names: &HashSet<String>,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    use xezim_core::ast::decl::ParameterKind;
    // (name, names its value reads) of every parameter; type parameters
    // read nothing here.
    let mut deps: Vec<(&str, Vec<String>)> = Vec::new();
    let body = items.iter().filter_map(|it| match it {
        ModuleItem::ParameterDeclaration(p) | ModuleItem::LocalparamDeclaration(p) => Some(p),
        _ => None,
    });
    for pd in params.iter().chain(body) {
        match &pd.kind {
            ParameterKind::Data { assignments, .. } => {
                for a in assignments {
                    let mut ids = Vec::new();
                    if let Some(init) = &a.init {
                        collect_idents(init, &mut ids);
                    }
                    deps.push((a.name.name.as_str(), ids));
                }
            }
            ParameterKind::Type { assignments } => {
                deps.extend(
                    assignments
                        .iter()
                        .map(|a| (a.name.name.as_str(), Vec::new())),
                );
            }
        }
    }
    let index: HashMap<&str, usize> = deps.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect();
    for (i, (name, ids)) in deps.iter().enumerate() {
        // Does the value of `name` lead back to `name`?
        let mut seen = vec![false; deps.len()];
        let mut stack: Vec<usize> = ids
            .iter()
            .filter(|id| !pkg_names.contains(*id))
            .filter_map(|id| index.get(id.as_str()).copied())
            .collect();
        let mut cyclic = false;
        while let Some(k) = stack.pop() {
            if k == i {
                cyclic = true;
                break;
            }
            if std::mem::replace(&mut seen[k], true) {
                continue;
            }
            stack.extend(
                deps[k]
                    .1
                    .iter()
                    .filter(|id| !pkg_names.contains(*id))
                    .filter_map(|id| index.get(id.as_str()).copied()),
            );
        }
        if cyclic {
            errs.push(format!(
                "parameter '{name}' depends on its own value (LRM 1800-2017 §6.20.2)"
            ));
        }
        if is_top {
            for id in ids {
                if !index.contains_key(id.as_str())
                    && !pkg_names.contains(id)
                    && !top_declares(id, elab)
                {
                    errs.push(format!(
                        "parameter '{name}' refers to undeclared identifier '{id}' \
                         (LRM 1800-2017 §6.20.2)"
                    ));
                }
            }
        }
    }
}

/// §13.3/§13.4: in the top module, an identifier in a function's return range
/// or in a subroutine port range must be declared (`function [w-1:0] copy;`
/// with no `w` anywhere).
fn check_subroutine_range_idents(
    items: &[ModuleItem],
    is_top: bool,
    pkg_names: &HashSet<String>,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    if !is_top {
        return;
    }
    let check = |sub: &str, dts: Vec<&DataType>, body: &[Statement], errs: &mut Vec<String>| {
        let mut locals = HashSet::new();
        for st in body {
            if let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &st.kind
            {
                locals.extend(declarators.iter().map(|d| d.name.name.as_str()));
            }
        }
        let mut ids = Vec::new();
        for dt in dts {
            dim_idents(dt, &mut ids);
        }
        for id in ids {
            if !locals.contains(id.as_str()) && !pkg_names.contains(&id) && !top_declares(&id, elab)
            {
                errs.push(format!(
                    "'{sub}': range refers to undeclared identifier '{id}' (LRM 1800-2017 §13.4)"
                ));
            }
        }
    };
    for it in items {
        match it {
            ModuleItem::FunctionDeclaration(f) => {
                let dts = std::iter::once(&f.return_type)
                    .chain(f.ports.iter().map(|p| &p.data_type))
                    .collect();
                check(&f.name.name.name, dts, &f.items, errs);
            }
            ModuleItem::TaskDeclaration(t) => {
                let dts = t.ports.iter().map(|p| &p.data_type).collect();
                check(&t.name.name.name, dts, &t.items, errs);
            }
            _ => {}
        }
    }
}

/// §23.2.2.1: each name in a non-ANSI port list is declared in the module
/// body with a port direction (or as an interface port). A net or variable
/// declaration alone does not make it a port.
fn check_nonansi_ports_declared(
    module: &str,
    ports: &PortList,
    items: &[ModuleItem],
    errs: &mut Vec<String>,
) {
    let PortList::NonAnsi(names) = ports else {
        return;
    };
    // An unparsable UDP falls back to a body-less module stub.
    if items.is_empty() {
        return;
    }
    let mut declared = HashSet::new();
    for it in items {
        match it {
            ModuleItem::PortDeclaration(d) => {
                declared.extend(d.declarators.iter().map(|d| d.name.name.as_str()))
            }
            // `intf_t bus;` / `intf_t.mp bus;`: a non-ANSI interface port.
            ModuleItem::DataDeclaration(d)
                if matches!(
                    d.data_type,
                    DataType::TypeReference { .. } | DataType::Interface { .. }
                ) =>
            {
                declared.extend(d.declarators.iter().map(|d| d.name.name.as_str()))
            }
            _ => {}
        }
    }
    for n in names {
        // `__xz_*` names stand in for null ports.
        if !n.name.is_empty() && !n.name.starts_with("__xz_") && !declared.contains(n.name.as_str())
        {
            errs.push(format!(
                "port '{}' of module '{module}' has no input, output or inout declaration \
                 (LRM 1800-2017 §23.2.2.1)",
                n.name
            ));
        }
    }
}

/// §10.9: an ordered assignment pattern for a struct has one item per member,
/// and for a packed array one per element of its outer dimension
/// (`bit [2:0][3:0] x = '{1, 2};` and `struct packed {int x; shortint y;
/// byte z;} s = '{1, 2};` are errors). Module-level declarations only; a
/// pattern with a replication or a non-ordered item is left alone.
fn check_pattern_counts(
    defs: &[&SourceDefinition],
    items: &[ModuleItem],
    elab: &ElaboratedModule,
    is_top: bool,
    errs: &mut Vec<String>,
) {
    let typedef = |n: &str| -> Option<DataType> {
        items
            .iter()
            .find_map(|it| match it {
                ModuleItem::TypedefDeclaration(t) if t.name.name == n => Some(t.data_type.clone()),
                _ => None,
            })
            .or_else(|| {
                defs.iter().find_map(|d| match d {
                    SourceDefinition::Typedef(t) if t.name.name == n => Some(t.data_type.clone()),
                    _ => None,
                })
            })
    };
    for it in items {
        let ModuleItem::DataDeclaration(d) = it else {
            continue;
        };
        let dt = match &d.data_type {
            DataType::TypeReference {
                name, dimensions, ..
            } if name.scopes.is_empty() && dimensions.is_empty() => {
                match typedef(&name.name.name) {
                    Some(t) => t,
                    None => continue,
                }
            }
            dt => dt.clone(),
        };
        let want: Option<i64> = match &dt {
            DataType::Struct(su)
                if matches!(su.kind, xezim_core::ast::types::StructUnionKind::Struct)
                    && su.dimensions.is_empty() =>
            {
                Some(su.members.iter().map(|m| m.declarators.len() as i64).sum())
            }
            // The outer packed dimension; its bounds are constant in the top
            // module, where parameters are known by their own names.
            DataType::IntegerVector { dimensions, .. } if is_top => match dimensions.first() {
                Some(PackedDimension::Range { left, right, .. }) => {
                    let p = Some(&elab.parameters);
                    match (
                        xezim_core::elaborate::const_eval_i64_with_params(left, p),
                        xezim_core::elaborate::const_eval_i64_with_params(right, p),
                    ) {
                        (Some(l), Some(r)) => Some((l - r).abs() + 1),
                        _ => None,
                    }
                }
                _ => None,
            },
            _ => None,
        };
        let Some(want) = want else {
            continue;
        };
        for v in &d.declarators {
            if !v.dimensions.is_empty() {
                continue;
            }
            let Some(Expression {
                kind: ExprKind::AssignmentPattern(pat),
                ..
            }) = v.init.as_deref()
            else {
                continue;
            };
            let ordered = pat.iter().all(|p| {
                matches!(p, AssignmentPatternItem::Ordered(e)
                    if !matches!(e.kind, ExprKind::Replication { .. }))
            });
            if ordered && pat.len() as i64 != want {
                errs.push(format!(
                    "assignment pattern for '{}' has {} element(s) but its type has {want} \
                     (LRM 1800-2017 §10.9)",
                    v.name.name,
                    pat.len()
                ));
            }
        }
    }
}

/// §12.7.3: a foreach loop names at most one loop variable per dimension of
/// the array: its unpacked dimensions, then its packed ones (an integer atom
/// such as `int` counts as one). `logic a[10]; foreach (a[i, j])` is an error.
/// Arrays declared at module level only, and not where a local may shadow them.
fn check_foreach_dims(items: &[ModuleItem], errs: &mut Vec<String>) {
    let mut dims: HashMap<&str, usize> = HashMap::new();
    for it in items {
        let ModuleItem::DataDeclaration(d) = it else {
            continue;
        };
        let packed = match &d.data_type {
            DataType::IntegerVector { dimensions, .. } => dimensions.len(),
            DataType::IntegerAtom { .. } => 1,
            _ => continue,
        };
        for v in &d.declarators {
            dims.insert(v.name.name.as_str(), v.dimensions.len() + packed);
        }
    }
    let mut stmts: Vec<&Statement> = Vec::new();
    let mut locals: HashSet<String> = HashSet::new();
    for it in items {
        match it {
            ModuleItem::InitialConstruct(i) => stmts.push(&i.stmt),
            ModuleItem::AlwaysConstruct(a) => stmts.push(&a.stmt),
            ModuleItem::FunctionDeclaration(f) => {
                stmts.extend(f.items.iter());
                locals.extend(f.ports.iter().map(|p| p.name.name.clone()));
            }
            ModuleItem::TaskDeclaration(t) => {
                stmts.extend(t.items.iter());
                locals.extend(t.ports.iter().map(|p| p.name.name.clone()));
            }
            _ => {}
        }
    }
    let mut loops: Vec<(String, usize)> = Vec::new();
    for st in &stmts {
        for_each_stmt(st, &mut |s| match &s.kind {
            StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } => {
                locals.extend(declarators.iter().map(|d| d.name.name.clone()))
            }
            StatementKind::Foreach { array, vars, .. } => {
                if let ExprKind::Ident(h) = &array.kind
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                {
                    loops.push((h.path[0].name.name.clone(), vars.len()));
                }
            }
            _ => {}
        });
    }
    for (name, n) in loops {
        if let Some(&have) = dims.get(name.as_str())
            && n > have
            && !locals.contains(&name)
        {
            errs.push(format!(
                "foreach over '{name}' names {n} loop variables, but it has {have} \
                 dimension(s) (LRM 1800-2017 §12.7.3)"
            ));
        }
    }
}

/// §7.4.6 / §11.5.1: a variable or net takes one index per unpacked and
/// packed dimension (an integer atom such as `int` has one), and a part-select
/// only as the last select. More selects than that — `reg [15:0] m[3:0];
/// m[0][0][3:0]`, a bit-select of a scalar — are errors. Module-level
/// declarations only, and not where another declaration may shadow the name.
fn check_select_depth(items: &[ModuleItem], errs: &mut Vec<String>) {
    // name -> number of selectable dimensions
    let mut dims: HashMap<&str, usize> = HashMap::new();
    let mut shadowed: HashSet<&str> = HashSet::new();
    let packed = |dt: &DataType| match dt {
        DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
            Some(dimensions.len())
        }
        DataType::IntegerAtom { .. } => Some(1),
        _ => None,
    };
    for it in items {
        match it {
            ModuleItem::DataDeclaration(d) => {
                for v in &d.declarators {
                    match packed(&d.data_type) {
                        Some(p) if !dims.contains_key(v.name.name.as_str()) => {
                            dims.insert(v.name.name.as_str(), p + v.dimensions.len());
                        }
                        _ => {
                            shadowed.insert(v.name.name.as_str());
                        }
                    }
                }
            }
            ModuleItem::NetDeclaration(d) => {
                for v in &d.declarators {
                    match packed(&d.data_type) {
                        Some(p) if !dims.contains_key(v.name.name.as_str()) => {
                            dims.insert(v.name.name.as_str(), p + v.dimensions.len());
                        }
                        _ => {
                            shadowed.insert(v.name.name.as_str());
                        }
                    }
                }
            }
            // Ports split their range over several declarations; generate
            // blocks and subroutines may redeclare a name.
            ModuleItem::PortDeclaration(d) => {
                shadowed.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
            }
            ModuleItem::FunctionDeclaration(f) => {
                shadowed.extend(f.ports.iter().map(|p| p.name.name.as_str()))
            }
            ModuleItem::TaskDeclaration(t) => {
                shadowed.extend(t.ports.iter().map(|p| p.name.name.as_str()))
            }
            ModuleItem::GenerateRegion(_)
            | ModuleItem::GenerateIf(_)
            | ModuleItem::GenerateFor(_)
            | ModuleItem::GenerateCase(_) => return,
            _ => {}
        }
    }
    let mut exprs: Vec<&Expression> = Vec::new();
    let mut stmts: Vec<&Statement> = Vec::new();
    for it in items {
        match it {
            ModuleItem::ContinuousAssign(ca) => {
                for (l, r) in &ca.assignments {
                    exprs.push(l);
                    exprs.push(r);
                }
            }
            ModuleItem::NetDeclaration(d) => {
                exprs.extend(d.declarators.iter().filter_map(|v| v.init.as_deref()))
            }
            ModuleItem::DataDeclaration(d) => {
                exprs.extend(d.declarators.iter().filter_map(|v| v.init.as_deref()))
            }
            ModuleItem::InitialConstruct(i) => stmts.push(&i.stmt),
            ModuleItem::AlwaysConstruct(a) => stmts.push(&a.stmt),
            ModuleItem::FunctionDeclaration(f) => stmts.extend(f.items.iter()),
            ModuleItem::TaskDeclaration(t) => stmts.extend(t.items.iter()),
            _ => {}
        }
    }
    for st in &stmts {
        for_each_stmt(st, &mut |s| {
            if let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &s.kind
            {
                for d in declarators {
                    dims.remove(d.name.name.as_str());
                }
            }
        });
    }
    for s in shadowed {
        dims.remove(s);
    }
    let mut report = |e: &Expression| {
        let mut n = 0usize;
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } | ExprKind::RangeSelect { expr, .. } => {
                    n += 1;
                    cur = expr;
                }
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return;
        };
        if h.path.len() != 1 {
            return;
        }
        let name = h.path[0].name.name.as_str();
        n += h.path[0].selects.len();
        if let Some(&have) = dims.get(name)
            && n > have
        {
            errs.push(format!(
                "'{name}' is selected {n} time(s), but it has {have} dimension(s) \
                 (LRM 1800-2017 §7.4.6, §11.5.1)"
            ));
        }
    };
    for e in exprs {
        for_each_expr(e, &mut report);
    }
    for st in stmts {
        for_each_stmt_expr(st, &mut report);
    }
}

/// Port directions of a module, by position and by name. `None` where the
/// direction is not written (an interface port, an ANSI first port without
/// one).
fn port_directions(
    ports: &PortList,
    items: &[ModuleItem],
) -> (Vec<Option<PortDirection>>, HashMap<String, PortDirection>) {
    let mut by_name = HashMap::new();
    match ports {
        PortList::Ansi(ps) => {
            for p in ps {
                if let Some(d) = p.direction
                    && !matches!(p.data_type, Some(DataType::Interface { .. }))
                {
                    by_name.insert(p.name.name.clone(), d);
                }
            }
        }
        PortList::NonAnsi(_) => {
            for it in items {
                if let ModuleItem::PortDeclaration(d) = it {
                    for v in &d.declarators {
                        by_name.insert(v.name.name.clone(), d.direction);
                    }
                }
            }
        }
        PortList::Empty => {}
    }
    let names: Vec<&str> = match ports {
        PortList::Ansi(ps) => ps.iter().map(|p| p.name.name.as_str()).collect(),
        PortList::NonAnsi(ns) => ns.iter().map(|n| n.name.as_str()).collect(),
        PortList::Empty => Vec::new(),
    };
    let by_pos = names.iter().map(|n| by_name.get(*n).copied()).collect();
    (by_pos, by_name)
}

/// §23.3.3: an output or inout port is connected to something that can be
/// driven — a net or variable, a select of one or a concatenation of those,
/// not a literal or an operator expression — and an inout port to a net,
/// never a variable.
fn check_port_actuals(defs: &[&SourceDefinition], items: &[ModuleItem], errs: &mut Vec<String>) {
    use xezim_core::ast::decl::PortConnection;
    fn assignable(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(_) | ExprKind::MemberAccess { .. } => true,
            ExprKind::Index { expr, .. } | ExprKind::RangeSelect { expr, .. } => assignable(expr),
            ExprKind::Concatenation(xs) => xs.iter().all(assignable),
            ExprKind::Paren(x) => assignable(x),
            _ => false,
        }
    }
    fn root(e: &Expression) -> Option<&str> {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => Some(h.path[0].name.name.as_str()),
            ExprKind::Index { expr, .. } | ExprKind::RangeSelect { expr, .. } => root(expr),
            _ => None,
        }
    }
    let mut ports: HashSet<&str> = HashSet::new();
    let mut vars: HashSet<&str> = HashSet::new();
    for it in items {
        match it {
            ModuleItem::PortDeclaration(d) => {
                ports.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
            }
            ModuleItem::DataDeclaration(d)
                if !matches!(
                    d.data_type,
                    DataType::TypeReference { .. } | DataType::Interface { .. }
                ) =>
            {
                vars.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
            }
            _ => {}
        }
    }
    for it in items {
        let ModuleItem::ModuleInstantiation(mi) = it else {
            continue;
        };
        let Some((tp, titems)) = defs.iter().find_map(|d| match d {
            SourceDefinition::Module(m) if m.name.name == mi.module_name.name => {
                Some((&m.ports, &m.items))
            }
            _ => None,
        }) else {
            continue;
        };
        let (by_pos, by_name) = port_directions(tp, titems);
        for inst in &mi.instances {
            for (i, c) in inst.connections.iter().enumerate() {
                let (dir, bad, port) = match c {
                    PortConnection::Ordered(Some(e)) => {
                        let dir = by_pos.get(i).copied().flatten();
                        let bad = match dir {
                            Some(PortDirection::Output) => !assignable(e),
                            Some(PortDirection::Inout) => {
                                !assignable(e)
                                    || root(e).is_some_and(|r| vars.contains(r) && !ports.contains(r))
                            }
                            _ => false,
                        };
                        (dir, bad, format!("#{}", i + 1))
                    }
                    PortConnection::Named {
                        name,
                        expr: Some(e),
                        ..
                    } => {
                        let dir = by_name.get(&name.name).copied();
                        let bad = match dir {
                            Some(PortDirection::Output) => !assignable(e),
                            Some(PortDirection::Inout) => {
                                !assignable(e)
                                    || root(e).is_some_and(|r| vars.contains(r) && !ports.contains(r))
                            }
                            _ => false,
                        };
                        (dir, bad, name.name.clone())
                    }
                    PortConnection::NamedIdent { name, actual, .. } => {
                        let dir = by_name.get(&name.name).copied();
                        let bad = matches!(dir, Some(PortDirection::Inout))
                            && vars.contains(actual.name.as_str())
                            && !ports.contains(actual.name.as_str());
                        (dir, bad, name.name.clone())
                    }
                    _ => continue,
                };
                if bad {
                    errs.push(format!(
                        "port {port} of instance '{}' ({}) is an {} and cannot be connected \
                         to this expression (LRM 1800-2017 §23.3.3)",
                        inst.name.name,
                        mi.module_name.name,
                        if dir == Some(PortDirection::Output) {
                            "output"
                        } else {
                            "inout, which needs a net"
                        }
                    ));
                }
            }
        }
    }
}

/// §13.3/§13.4: a subroutine port's type name must be declared
/// (`task t1; input make_me_crash i;` names no type at all).
fn check_subroutine_port_types(
    items: &[ModuleItem],
    local_types: &HashSet<String>,
    pkg_names: &HashSet<String>,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    for it in items {
        let (sub, ports) = match it {
            ModuleItem::FunctionDeclaration(f) => (&f.name.name.name, &f.ports),
            ModuleItem::TaskDeclaration(t) => (&t.name.name.name, &t.ports),
            _ => continue,
        };
        for p in ports {
            let DataType::TypeReference { name, .. } = &p.data_type else {
                continue;
            };
            let n = &name.name.name;
            if name.has_scope() || n.is_empty() || is_builtin_type(n) {
                continue;
            }
            let known = local_types.contains(n)
                || pkg_names.contains(n)
                || elab.typedefs.contains_key(n)
                || elab.classes.contains_key(n)
                || elab.interfaces.contains(n)
                || elab.packages.contains(n)
                || elab.parameters.contains_key(n);
            if !known {
                errs.push(format!(
                    "port '{}' of '{sub}' has undeclared type '{n}' (LRM 1800-2017 §13.3)",
                    p.name.name
                ));
            }
        }
    }
}

/// §27.6: a generate block's name lives in the enclosing module's name space.
/// It cannot repeat another declaration there (`reg named; ... begin : named`),
/// the name of another generate construct's block, or a named procedural block
/// (`initial begin : block1`). Alternative branches of one if/case construct
/// may share a name.
fn check_generate_block_names(items: &[ModuleItem], errs: &mut Vec<String>) {
    let mut decls: HashSet<&str> = HashSet::new();
    let mut blocks: Vec<HashSet<&str>> = Vec::new();
    fn walk<'a>(
        items: &'a [ModuleItem],
        decls: &mut HashSet<&'a str>,
        blocks: &mut Vec<HashSet<&'a str>>,
    ) {
        for it in items {
            match it {
                ModuleItem::DataDeclaration(d) => {
                    decls.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
                }
                ModuleItem::NetDeclaration(d) => {
                    decls.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
                }
                ModuleItem::ModuleInstantiation(mi) => {
                    decls.extend(mi.instances.iter().map(|i| i.name.name.as_str()))
                }
                ModuleItem::InitialConstruct(i) => {
                    if let Some(n) = stmt_block_name(&i.stmt) {
                        decls.insert(n);
                    }
                }
                ModuleItem::AlwaysConstruct(a) => {
                    if let Some(n) = stmt_block_name(&a.stmt) {
                        decls.insert(n);
                    }
                }
                ModuleItem::GenerateFor(gf) => {
                    if let Some(n) = &gf.name {
                        blocks.push(HashSet::from([n.as_str()]));
                    }
                }
                ModuleItem::GenerateIf(gi) => blocks.push(
                    gi.branch_labels
                        .iter()
                        .flatten()
                        .map(|s| s.as_str())
                        .collect(),
                ),
                ModuleItem::GenerateCase(gc) => {
                    blocks.push(gc.arms.iter().filter_map(|a| a.label.as_deref()).collect())
                }
                ModuleItem::GenerateRegion(gr) => walk(&gr.items, decls, blocks),
                _ => {}
            }
        }
    }
    fn stmt_block_name(s: &Statement) -> Option<&str> {
        match &s.kind {
            StatementKind::SeqBlock { name: Some(n), .. }
            | StatementKind::ParBlock { name: Some(n), .. } => Some(n.name.as_str()),
            StatementKind::TimingControl { stmt, .. } => stmt_block_name(stmt),
            _ => None,
        }
    }
    walk(items, &mut decls, &mut blocks);
    let mut seen: HashSet<&str> = HashSet::new();
    for set in &blocks {
        for n in set {
            if decls.contains(n) || !seen.insert(n) {
                errs.push(format!(
                    "generate block name '{n}' is already declared in this module \
                     (LRM 1800-2017 §27.6)"
                ));
            }
        }
    }
}

/// §13.4 / §20: a system task has no value, so it cannot stand in an
/// expression (`val = $display;`).
fn check_system_task_values(items: &[ModuleItem], errs: &mut Vec<String>) {
    fn is_task(n: &str) -> bool {
        const TASKS: &[&str] = &[
            "$display",
            "$displayb",
            "$displayh",
            "$displayo",
            "$write",
            "$writeb",
            "$writeh",
            "$writeo",
            "$strobe",
            "$strobeb",
            "$strobeh",
            "$strobeo",
            "$monitor",
            "$monitorb",
            "$monitorh",
            "$monitoro",
            "$monitoron",
            "$monitoroff",
            "$finish",
            "$stop",
            "$fdisplay",
            "$fwrite",
            "$fstrobe",
            "$fmonitor",
            "$dumpfile",
            "$dumpvars",
            "$dumpon",
            "$dumpoff",
            "$dumpall",
            "$dumpflush",
            "$readmemb",
            "$readmemh",
            "$writememb",
            "$writememh",
            "$printtimescale",
            "$timeformat",
        ];
        TASKS.contains(&n)
    }
    let mut report = |e: &Expression| {
        if let ExprKind::SystemCall { name, .. } = &e.kind
            && is_task(name)
        {
            errs.push(format!(
                "system task '{name}' used as a function: it returns no value (LRM 1800-2017 §20)"
            ));
        }
    };
    let mut check_stmt = |st: &Statement| {
        for_each_stmt(st, &mut |s| match &s.kind {
            StatementKind::BlockingAssign { lvalue, rvalue }
            | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                for_each_expr(lvalue, &mut report);
                for_each_expr(rvalue, &mut report);
            }
            StatementKind::If { condition, .. } | StatementKind::While { condition, .. } => {
                for_each_expr(condition, &mut report)
            }
            _ => {}
        });
    };
    for it in items {
        match it {
            ModuleItem::InitialConstruct(i) => check_stmt(&i.stmt),
            ModuleItem::AlwaysConstruct(a) => check_stmt(&a.stmt),
            ModuleItem::FunctionDeclaration(f) => f.items.iter().for_each(&mut check_stmt),
            ModuleItem::TaskDeclaration(t) => t.items.iter().for_each(&mut check_stmt),
            _ => {}
        }
    }
}

/// §23.10: in the top module, a parameter value in an instantiation is a
/// constant expression over declared names (`foo #(ASDF) bar();` with no
/// `ASDF` anywhere).
fn check_param_override_idents(
    items: &[ModuleItem],
    is_top: bool,
    pkg_names: &HashSet<String>,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    if !is_top {
        return;
    }
    use xezim_core::ast::decl::{ParamConnection, ParamValue};
    for it in items {
        let ModuleItem::ModuleInstantiation(mi) = it else {
            continue;
        };
        for c in mi.params.iter().flatten() {
            let (ParamConnection::Ordered(Some(ParamValue::Expr(e)))
            | ParamConnection::Named {
                value: Some(ParamValue::Expr(e)),
                ..
            }) = c
            else {
                continue;
            };
            let mut ids = Vec::new();
            collect_idents(e, &mut ids);
            for id in ids {
                if !is_builtin_type(&id) && !pkg_names.contains(&id) && !top_declares(&id, elab) {
                    errs.push(format!(
                        "parameter value for instance of '{}' refers to undeclared identifier \
                         '{id}' (LRM 1800-2017 §23.10)",
                        mi.module_name.name
                    ));
                }
            }
        }
    }
}
// ---------------------------------------------------------------------------
// #888: undeclared identifiers in class and package parameter-override lists
// ---------------------------------------------------------------------------
//
// Three positions are visited by neither the elaborator nor any existing
// should-fail check:
//
//   * a class specialization's parameter-override list (`R #(A #(bad)) x;`,
//     `typedef R #(A #(bad)) t;`, `extends B #(bad)`, a method's return type
//     or port). `check_param_override_idents` covers module instantiations
//     only, and a nested override is worse than merely unvisited: the parser
//     keeps the inner argument list as source text
//     (`ExprKind::Specialization::type_args_text`), so no walk of the
//     expression tree can reach the name at all.
//   * a class value-parameter default (`class A #(int W = bad)`).
//     `check_param_value_refs` is fed module parameters only.
//   * a class property or package-scope variable initializer (`int m = bad;`),
//     which elaboration folds to 0. The package arm of `lint_should_fail`
//     already says as much: "a package's own bare names are not resolved here".
//
// Resolution here is whole-design rather than scoping-accurate: a name is
// reported only when it is declared NOWHERE in the design. That is the same
// "only fire on a definite LRM violation" bar the rest of this file holds, and
// it is what keeps an override that resolves through a package import, a class
// parameter, an enclosing class member or a local typedef clean.

/// Keywords and built-in spellings that are legal in a type-argument position
/// without being declared. `type_args_text` preserves the argument list as
/// source text, so these have to be recognised by spelling.
fn reserved_type_arg_name(n: &str) -> bool {
    matches!(
        n,
        "virtual"
            | "const"
            | "var"
            | "type"
            | "enum"
            | "struct"
            | "union"
            | "packed"
            | "signed"
            | "unsigned"
            | "tagged"
            | "null"
            | "this"
            | "super"
            | "new"
            | "default"
            | "mailbox"
            | "semaphore"
            | "process"
            | "weak_reference"
            | "rand"
            | "randc"
            | "void"
    )
}

/// Identifier runs in a preserved type-argument list (`"16, wrong_"`,
/// `"A #(W, D)"`). A run preceded by `::` is a member name owned by the scope
/// to its left and is left to that scope rather than guessed at here.
fn idents_in_type_arg_text(text: &str) -> Vec<String> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        // A string actual (`holder #(int, "base_test")`) is a value, not a
        // name; its contents are never an identifier.
        if cs[i] == '"' {
            i += 1;
            while i < cs.len() {
                if cs[i] == '\\' {
                    i += 2;
                    continue;
                }
                if cs[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        // §5.7: a number is never a name. A digit starts a decimal, real or
        // time literal (`16`, `1.5e3`, `10ns`); `'` plus an optional `s` and
        // a base starts the digits of a based literal (`8'hFF`, `'b0`).
        if cs[i].is_ascii_digit() {
            while i < cs.len() && (word(cs[i]) || cs[i] == '.') {
                i += 1;
            }
            continue;
        }
        if cs[i] == '\'' {
            let mut j = i + 1;
            if j < cs.len() && matches!(cs[j], 's' | 'S') {
                j += 1;
            }
            if j < cs.len() && matches!(cs[j], 'b' | 'B' | 'o' | 'O' | 'd' | 'D' | 'h' | 'H') {
                j += 1;
                // §5.7.1: white space may separate the base from the digits.
                while j < cs.len() && cs[j].is_whitespace() {
                    j += 1;
                }
                while j < cs.len() && (word(cs[j]) || cs[j] == '?') {
                    j += 1;
                }
                i = j;
            } else {
                i += 1;
            }
            continue;
        }
        // §20: a system function (`$clog2`, `$bits`) names nothing in the design.
        if cs[i] == '$' {
            i += 1;
            while i < cs.len() && word(cs[i]) {
                i += 1;
            }
            continue;
        }
        if !(cs[i].is_alphabetic() || cs[i] == '_') {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_' || cs[j] == '$') {
            j += 1;
        }
        let mut k = i;
        while k > 0 && cs[k - 1].is_whitespace() {
            k -= 1;
        }
        let is_member = k >= 2 && cs[k - 1] == ':' && cs[k - 2] == ':';
        if !is_member {
            out.push(cs[i..j].iter().collect());
        }
        i = j;
    }
    out
}
/// The parser retains some type actuals as source text rather than a parsed
/// name — virtual interface types above all (`virtual I`, `virtual my_if #(T)`),
/// whose interface and parameters need interface resolution to judge. Anything
/// that is not a plain identifier is such a retention and is left alone, the
/// same guard `type_lint::check_type_actual` applies.
fn is_plain_ident(n: &str) -> bool {
    let mut ch = n.chars();
    match ch.next() {
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    n.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

/// Every name the design declares, harvested from the AST. Whole-design on
/// purpose — see the note above. Names the elaboration already indexes
/// (`top_declares`) and package members (`pkg_names`) are tested separately.
fn design_declared_names(defs: &[&SourceDefinition]) -> HashSet<String> {
    use xezim_core::ast::decl::PackageItem;
    let mut out = HashSet::new();
    for d in defs {
        match d {
            SourceDefinition::Module(m) => {
                for p in &m.params {
                    note_param_names(p, &mut out);
                }
                note_port_list_names(&m.ports, &mut out);
                note_items_names(&m.items, &mut out);
            }
            SourceDefinition::Interface(m) => {
                for p in &m.params {
                    note_param_names(p, &mut out);
                }
                note_port_list_names(&m.ports, &mut out);
                note_items_names(&m.items, &mut out);
            }
            SourceDefinition::Program(m) => {
                for p in &m.params {
                    note_param_names(p, &mut out);
                }
                note_port_list_names(&m.ports, &mut out);
                note_items_names(&m.items, &mut out);
            }
            SourceDefinition::Package(p) => {
                out.insert(p.name.name.clone());
                for it in &p.items {
                    match it {
                        PackageItem::Parameter(pd) => note_param_names(pd, &mut out),
                        PackageItem::Data(dd) => {
                            note_data_type_names(&dd.data_type, &mut out);
                            note_declarator_names(&dd.declarators, &mut out);
                        }
                        PackageItem::Net(nd) => {
                            note_data_type_names(&nd.data_type, &mut out);
                            note_net_declarator_names(&nd.declarators, &mut out);
                        }
                        PackageItem::Typedef(td) => {
                            out.insert(td.name.name.clone());
                            note_data_type_names(&td.data_type, &mut out);
                        }
                        PackageItem::Function(f) => note_function_names(f, &mut out),
                        PackageItem::Task(t) => note_task_names(t, &mut out),
                        PackageItem::Class(c) => note_class_names(c, &mut out),
                        _ => {}
                    }
                }
            }
            SourceDefinition::Class(c) => note_class_names(c, &mut out),
            SourceDefinition::Typedef(td) => {
                out.insert(td.name.name.clone());
                note_data_type_names(&td.data_type, &mut out);
            }
            SourceDefinition::Udp(_) => {}
        }
    }
    out
}

fn note_param_names(pd: &ParameterDeclaration, out: &mut HashSet<String>) {
    match &pd.kind {
        ParameterKind::Data { assignments, .. } => {
            out.extend(assignments.iter().map(|a| a.name.name.clone()))
        }
        ParameterKind::Type { assignments } => {
            out.extend(assignments.iter().map(|a| a.name.name.clone()))
        }
    }
}

fn note_declarator_names(ds: &[VarDeclarator], out: &mut HashSet<String>) {
    out.extend(ds.iter().map(|d| d.name.name.clone()));
}

/// `NetDeclaration` keeps its own declarator type; same shape, distinct type.
fn note_net_declarator_names(
    ds: &[xezim_core::ast::decl::NetDeclarator],
    out: &mut HashSet<String>,
) {
    out.extend(ds.iter().map(|d| d.name.name.clone()));
}

fn note_data_type_names(dt: &DataType, out: &mut HashSet<String>) {
    match dt {
        DataType::Struct(su) => {
            for m in &su.members {
                out.extend(m.declarators.iter().map(|d| d.name.name.clone()));
                note_data_type_names(&m.data_type, out);
            }
        }
        DataType::Enum(et) => {
            out.extend(et.members.iter().map(|m| m.name.name.clone()));
            if let Some(b) = &et.base_type {
                note_data_type_names(b, out);
            }
        }
        _ => {}
    }
}
fn note_function_names(f: &xezim_core::ast::decl::FunctionDeclaration, out: &mut HashSet<String>) {
    out.insert(f.name.name.name.clone());
    for p in &f.ports {
        out.insert(p.name.name.clone());
        note_data_type_names(&p.data_type, out);
    }
    note_data_type_names(&f.return_type, out);
    for st in f.items.iter() {
        if let StatementKind::VarDecl { declarators, .. }
        | StatementKind::ParamDecl { declarators, .. } = &st.kind
        {
            note_declarator_names(declarators, out);
        }
    }
}

fn note_task_names(t: &xezim_core::ast::decl::TaskDeclaration, out: &mut HashSet<String>) {
    out.insert(t.name.name.name.clone());
    for p in &t.ports {
        out.insert(p.name.name.clone());
        note_data_type_names(&p.data_type, out);
    }
    for st in t.items.iter() {
        if let StatementKind::VarDecl { declarators, .. }
        | StatementKind::ParamDecl { declarators, .. } = &st.kind
        {
            note_declarator_names(declarators, out);
        }
    }
}

fn note_class_names(c: &ClassDeclaration, out: &mut HashSet<String>) {
    out.insert(c.name.name.clone());
    for p in &c.params {
        note_param_names(p, out);
    }
    for it in &c.items {
        match it {
            ClassItem::Property(pr) => {
                note_declarator_names(&pr.declarators, out);
                note_data_type_names(&pr.data_type, out);
            }
            ClassItem::Typedef(td) => {
                out.insert(td.name.name.clone());
                note_data_type_names(&td.data_type, out);
            }
            ClassItem::Parameter(pd) => note_param_names(pd, out),
            ClassItem::Method(m) => match &m.kind {
                ClassMethodKind::Function(f)
                | ClassMethodKind::PureVirtual(f)
                | ClassMethodKind::Extern(f) => note_function_names(f, out),
                ClassMethodKind::Task(t) => note_task_names(t, out),
            },
            ClassItem::Class(inner) => note_class_names(inner, out),
            _ => {}
        }
    }
}

fn note_items_names(items: &[ModuleItem], out: &mut HashSet<String>) {
    for it in items {
        match it {
            ModuleItem::DataDeclaration(d) => {
                note_declarator_names(&d.declarators, out);
                note_data_type_names(&d.data_type, out);
            }
            ModuleItem::NetDeclaration(d) => {
                note_net_declarator_names(&d.declarators, out);
                note_data_type_names(&d.data_type, out);
            }
            ModuleItem::PortDeclaration(d) => {
                note_declarator_names(&d.declarators, out);
                note_data_type_names(&d.data_type, out);
            }
            ModuleItem::ParameterDeclaration(pd) | ModuleItem::LocalparamDeclaration(pd) => {
                note_param_names(pd, out)
            }
            ModuleItem::TypedefDeclaration(td) => {
                out.insert(td.name.name.clone());
                note_data_type_names(&td.data_type, out);
            }
            ModuleItem::FunctionDeclaration(f) => note_function_names(f, out),
            ModuleItem::TaskDeclaration(t) => note_task_names(t, out),
            ModuleItem::ClassDeclaration(c) => note_class_names(c, out),
            ModuleItem::ModuleInstantiation(mi) => {
                out.extend(mi.instances.iter().map(|i| i.name.name.clone()))
            }
            ModuleItem::GenerateRegion(g) => note_items_names(&g.items, out),
            ModuleItem::GenerateIf(g) => {
                for (_, its) in &g.branches {
                    note_items_names(its, out);
                }
            }
            ModuleItem::GenerateFor(g) => {
                out.insert(g.var.clone());
                note_items_names(&g.items, out);
            }
            ModuleItem::GenvarDeclaration(g) => {
                out.extend(g.names.iter().map(|n| n.name.clone()));
            }
            _ => {}
        }
    }
}

fn note_port_list_names(ports: &PortList, out: &mut HashSet<String>) {
    match ports {
        PortList::Ansi(ps) => {
            for p in ps {
                out.insert(p.name.name.clone());
                if let Some(dt) = &p.data_type {
                    note_data_type_names(dt, out);
                }
            }
        }
        PortList::NonAnsi(ns) => out.extend(ns.iter().map(|n| n.name.clone())),
        PortList::Empty => {}
    }
}
/// The #888 finder: walks the positions listed at the head of this section and
/// reports every identifier declared nowhere in the design.
struct UndeclaredFinder<'a> {
    elab: &'a ElaboratedModule,
    pkg_names: &'a HashSet<String>,
    declared: &'a HashSet<String>,
    /// Identical messages reported once, whichever instance surfaced them.
    seen: HashSet<String>,
    errs: Vec<String>,
}

impl<'a> UndeclaredFinder<'a> {
    /// A name needs no declaration here if it is a keyword, a built-in
    /// spelling, a package member, something the elaboration indexes, or
    /// something the design declares anywhere.
    fn known(&self, n: &str) -> bool {
        !is_plain_ident(n)
            || n.starts_with('$')
            || is_builtin_type(n)
            || reserved_type_arg_name(n)
            || self.pkg_names.contains(n)
            || top_declares(n, self.elab)
            || self.declared.contains(n)
    }

    fn name(&mut self, n: &str, what: &str) {
        if self.known(n) {
            return;
        }
        let msg =
            format!("{what} refers to undeclared identifier '{n}' (LRM 1800-2017 §6.20.2, §8.25)");
        if self.seen.insert(msg.clone()) {
            self.errs.push(msg);
        }
    }

    fn init_idents(&mut self, init: &Expression, label: &str) {
        let mut ids = Vec::new();
        collect_unbound_idents(init, &mut ids);
        let what = format!("initializer of '{label}'");
        for n in ids {
            self.name(&n, &what);
        }
    }

    /// A parameter-override actual: `int`, `my_t`, `A #(bad)`, `.D(bad)`.
    fn actual(&mut self, e: &Expression, what_owner: &str) {
        match &e.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let n = h.path[0].name.name.clone();
                self.name(&n, &format!("parameter override of '{what_owner}'"));
            }
            // The nested list is preserved as text, so its names have to be
            // recovered by spelling — this is the miss at the heart of #888.
            ExprKind::Specialization {
                base,
                type_args_text,
            } => {
                self.actual(base, what_owner);
                let what = format!("parameter override of '{what_owner}'");
                for t in idents_in_type_arg_text(type_args_text) {
                    self.name(&t, &what);
                }
            }
            ExprKind::TypeLiteral(dt) => self.data_type(dt, what_owner),
            ExprKind::NamedArg { expr: Some(x), .. } => self.actual(x, what_owner),
            ExprKind::Paren(x) => self.actual(x, what_owner),
            ExprKind::Unary { operand, .. } => self.actual(operand, what_owner),
            ExprKind::Binary { left, right, .. } => {
                self.actual(left, what_owner);
                self.actual(right, what_owner);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.actual(condition, what_owner);
                self.actual(then_expr, what_owner);
                self.actual(else_expr, what_owner);
            }
            _ => {}
        }
    }
    /// Recurse through a type, checking every parameter-override list it holds.
    fn data_type(&mut self, dt: &DataType, owner: &str) {
        match dt {
            DataType::TypeReference { type_args, .. } => {
                for a in type_args {
                    self.actual(a, owner);
                }
            }
            DataType::Interface { type_args, .. } => {
                for a in type_args {
                    self.actual(a, owner);
                }
            }
            DataType::Struct(su) => {
                for m in &su.members {
                    self.data_type(&m.data_type, owner);
                }
            }
            DataType::Enum(et) => {
                if let Some(b) = &et.base_type {
                    self.data_type(b, owner);
                }
            }
            _ => {}
        }
    }

    fn param_default(&mut self, pd: &ParameterDeclaration, owner: &str) {
        if let ParameterKind::Data { assignments, .. } = &pd.kind {
            for a in assignments {
                if let Some(init) = &a.init {
                    let mut ids = Vec::new();
                    collect_idents(init, &mut ids);
                    let what = format!("default value of parameter '{}' of '{owner}'", a.name.name);
                    for n in ids {
                        self.name(&n, &what);
                    }
                }
            }
        }
    }

    fn ports(&mut self, ports: &[xezim_core::ast::decl::FunctionPort], owner: &str) {
        for p in ports {
            self.data_type(&p.data_type, owner);
            if let Some(d) = &p.default {
                self.actual(d, owner);
            }
        }
    }

    fn function(&mut self, f: &xezim_core::ast::decl::FunctionDeclaration) {
        let owner = f.name.name.name.clone();
        self.data_type(&f.return_type, &owner);
        self.ports(&f.ports, &owner);
    }

    fn task(&mut self, t: &xezim_core::ast::decl::TaskDeclaration) {
        let owner = t.name.name.name.clone();
        self.ports(&t.ports, &owner);
    }

    fn class(&mut self, c: &ClassDeclaration) {
        use xezim_core::ast::decl::ParamValue;
        let owner = c.name.name.clone();
        for p in &c.params {
            self.param_default(p, &owner);
        }
        if let Some(x) = &c.extends {
            for a in &x.args {
                match a {
                    ParamValue::Expr(e) => self.actual(e, &owner),
                    ParamValue::Type(t) => self.data_type(t, &owner),
                }
            }
        }
        for it in &c.items {
            match it {
                ClassItem::Property(pr) => {
                    self.data_type(&pr.data_type, &owner);
                    for d in &pr.declarators {
                        if let Some(init) = &d.init {
                            self.init_idents(init, &format!("{}.{}", owner, d.name.name));
                        }
                    }
                }
                ClassItem::Typedef(td) => self.data_type(&td.data_type, &td.name.name),
                ClassItem::Parameter(pd) => self.param_default(pd, &owner),
                ClassItem::Method(m) => match &m.kind {
                    ClassMethodKind::Function(f)
                    | ClassMethodKind::PureVirtual(f)
                    | ClassMethodKind::Extern(f) => self.function(f),
                    ClassMethodKind::Task(t) => self.task(t),
                },
                ClassItem::Class(inner) => self.class(inner),
                _ => {}
            }
        }
    }

    fn items(&mut self, items: &[ModuleItem]) {
        for it in items {
            match it {
                ModuleItem::DataDeclaration(d) => {
                    let owner = d
                        .declarators
                        .first()
                        .map(|x| x.name.name.clone())
                        .unwrap_or_default();
                    self.data_type(&d.data_type, &owner);
                    for dc in &d.declarators {
                        if let Some(init) = &dc.init {
                            self.init_idents(init, &dc.name.name);
                        }
                    }
                }
                ModuleItem::NetDeclaration(d) => {
                    let owner = d
                        .declarators
                        .first()
                        .map(|x| x.name.name.clone())
                        .unwrap_or_default();
                    self.data_type(&d.data_type, &owner);
                    for dc in &d.declarators {
                        if let Some(init) = &dc.init {
                            self.init_idents(init, &dc.name.name);
                        }
                    }
                }
                ModuleItem::PortDeclaration(d) => {
                    let owner = d
                        .declarators
                        .first()
                        .map(|x| x.name.name.clone())
                        .unwrap_or_default();
                    self.data_type(&d.data_type, &owner);
                }
                ModuleItem::TypedefDeclaration(td) => self.data_type(&td.data_type, &td.name.name),
                ModuleItem::ParameterDeclaration(pd) | ModuleItem::LocalparamDeclaration(pd) => {
                    self.param_default(pd, "")
                }
                ModuleItem::FunctionDeclaration(f) => self.function(f),
                ModuleItem::TaskDeclaration(t) => self.task(t),
                ModuleItem::ClassDeclaration(c) => self.class(c),
                ModuleItem::GenerateRegion(g) => self.items(&g.items),
                ModuleItem::GenerateIf(g) => {
                    for (_, its) in &g.branches {
                        self.items(its);
                    }
                }
                ModuleItem::GenerateFor(g) => self.items(&g.items),
                _ => {}
            }
        }
    }
}
/// The #888 entry point: report identifiers in class and package
/// parameter-override lists, class value-parameter defaults, class property
/// initializers and package-scope variable initializers that are declared
/// nowhere in the design.
pub fn check_class_and_package_undeclared(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    pkg_names: &HashSet<String>,
    errs: &mut Vec<String>,
) {
    use xezim_core::ast::decl::PackageItem;
    let declared = design_declared_names(defs);
    let mut f = UndeclaredFinder {
        elab,
        pkg_names,
        declared: &declared,
        seen: HashSet::new(),
        errs: Vec::new(),
    };
    for d in defs {
        match d {
            SourceDefinition::Module(m) => {
                for p in &m.params {
                    f.param_default(p, &m.name.name);
                }
                f.items(&m.items);
            }
            SourceDefinition::Interface(m) => {
                for p in &m.params {
                    f.param_default(p, &m.name.name);
                }
                f.items(&m.items);
            }
            SourceDefinition::Program(m) => {
                for p in &m.params {
                    f.param_default(p, &m.name.name);
                }
                f.items(&m.items);
            }
            SourceDefinition::Package(p) => {
                for it in &p.items {
                    match it {
                        PackageItem::Parameter(pd) => f.param_default(pd, &p.name.name),
                        PackageItem::Data(dd) => {
                            for dc in &dd.declarators {
                                f.data_type(&dd.data_type, &dc.name.name);
                                if let Some(init) = &dc.init {
                                    f.init_idents(
                                        init,
                                        &format!("{}.{}", p.name.name, dc.name.name),
                                    );
                                }
                            }
                        }
                        PackageItem::Net(nd) => {
                            for dc in &nd.declarators {
                                f.data_type(&nd.data_type, &dc.name.name);
                                if let Some(init) = &dc.init {
                                    f.init_idents(
                                        init,
                                        &format!("{}.{}", p.name.name, dc.name.name),
                                    );
                                }
                            }
                        }
                        PackageItem::Typedef(td) => f.data_type(&td.data_type, &td.name.name),
                        PackageItem::Function(fn_) => f.function(fn_),
                        PackageItem::Task(t) => f.task(t),
                        PackageItem::Class(c) => f.class(c),
                        _ => {}
                    }
                }
            }
            SourceDefinition::Class(c) => f.class(c),
            SourceDefinition::Typedef(td) => f.data_type(&td.data_type, &td.name.name),
            SourceDefinition::Udp(_) => {}
        }
    }
    errs.extend(f.errs);
}

/// §10.3: a continuous assignment to a net of a user-defined nettype drives
/// the whole net, so its left-hand side shall not index or select into the
/// nettype's data type (`assign p.V = v;`, `assign p[0] = b;`). Such an
/// assignment elaborated, and each member then had a driver of its own.
fn check_nettype_partial_drivers(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    if elab.nettype_resolvers.is_empty() {
        return;
    }
    let is_nettype = |dt: &DataType| {
        matches!(dt, DataType::TypeReference { name, .. }
            if elab.nettype_resolvers.contains_key(&name.name.name))
    };
    fn nets_in(
        items: &[ModuleItem],
        is_nettype: &dyn Fn(&DataType) -> bool,
        out: &mut HashMap<String, usize>,
    ) {
        for it in items {
            match it {
                ModuleItem::DataDeclaration(d) if is_nettype(&d.data_type) => out.extend(
                    d.declarators
                        .iter()
                        .map(|x| (x.name.name.clone(), x.dimensions.len())),
                ),
                ModuleItem::NetDeclaration(d) if is_nettype(&d.data_type) => out.extend(
                    d.declarators
                        .iter()
                        .map(|x| (x.name.name.clone(), x.dimensions.len())),
                ),
                ModuleItem::PortDeclaration(d) if is_nettype(&d.data_type) => out.extend(
                    d.declarators
                        .iter()
                        .map(|x| (x.name.name.clone(), x.dimensions.len())),
                ),
                ModuleItem::GenerateRegion(g) => nets_in(&g.items, is_nettype, out),
                ModuleItem::GenerateIf(g) => {
                    for (_, its) in &g.branches {
                        nets_in(its, is_nettype, out);
                    }
                }
                ModuleItem::GenerateFor(g) => nets_in(&g.items, is_nettype, out),
                _ => {}
            }
        }
    }
    /// §10.3: consume unpacked indices before testing whether this LHS
    /// selects into the data type of an individual atomic net.
    fn partial_target(
        e: &Expression,
        nets: &HashMap<String, usize>,
        indices: usize,
        selects_inside_value: bool,
    ) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(h) if h.root.is_none() => {
                let root = h.path.first()?;
                let rank = *nets.get(&root.name.name)?;
                let partial = h.path.len() > 1
                    || selects_inside_value
                    || indices + root.selects.len() > rank
                    || root
                        .selects
                        .iter()
                        .any(|s| matches!(s.kind, ExprKind::RangeSelect { .. }));
                partial.then(|| root.name.name.clone())
            }
            ExprKind::Index { expr, .. } => {
                partial_target(expr, nets, indices + 1, selects_inside_value)
            }
            ExprKind::MemberAccess { expr, .. } | ExprKind::RangeSelect { expr, .. } => {
                partial_target(expr, nets, indices, true)
            }
            ExprKind::Concatenation(xs) => {
                xs.iter().find_map(|x| partial_target(x, nets, 0, false))
            }
            _ => None,
        }
    }
    fn walk(
        items: &[ModuleItem],
        nets: &HashMap<String, usize>,
        elab: &ElaboratedModule,
        errs: &mut Vec<String>,
    ) {
        for it in items {
            match it {
                ModuleItem::ContinuousAssign(ca) => {
                    for (l, _) in &ca.assignments {
                        if let Some(n) = partial_target(l, nets, 0, false) {
                            let at = xezim_core::elaborate::span_location(elab, l.span)
                                .map(|a| format!(" (at {a})"))
                                .unwrap_or_default();
                            errs.push(format!(
                                "continuous assignment to net '{n}' of a user-defined nettype \
                                 selects part of it; it shall drive the whole net (IEEE \
                                 1800-2017 §10.3){at}"
                            ));
                        }
                    }
                }
                ModuleItem::GenerateRegion(g) => walk(&g.items, nets, elab, errs),
                ModuleItem::GenerateIf(g) => {
                    for (_, its) in &g.branches {
                        walk(its, nets, elab, errs);
                    }
                }
                ModuleItem::GenerateFor(g) => walk(&g.items, nets, elab, errs),
                _ => {}
            }
        }
    }
    for d in defs {
        let (ports, items) = match d {
            SourceDefinition::Module(m) => (&m.ports, &m.items),
            SourceDefinition::Interface(m) => (&m.ports, &m.items),
            SourceDefinition::Program(m) => (&m.ports, &m.items),
            _ => continue,
        };
        let mut nets = HashMap::new();
        if let PortList::Ansi(ps) = ports {
            for p in ps {
                if p.data_type.as_ref().is_some_and(|dt| is_nettype(dt)) {
                    nets.insert(p.name.name.clone(), p.dimensions.len());
                }
            }
        }
        nets_in(items, &is_nettype, &mut nets);
        if !nets.is_empty() {
            walk(items, &nets, elab, errs);
        }
    }
}

/// Packages a module imports: (wildcard imports, explicitly imported names).
fn module_imports(items: &[ModuleItem]) -> (Vec<&str>, HashSet<&str>) {
    let mut wild = Vec::new();
    let mut explicit = HashSet::new();
    for it in items {
        if let ModuleItem::ImportDeclaration(d) = it {
            for i in &d.items {
                match &i.item {
                    Some(n) if n.name != "*" => {
                        explicit.insert(n.name.as_str());
                    }
                    _ => wild.push(i.package.name.as_str()),
                }
            }
        }
    }
    (wild, explicit)
}

/// Names a module declares itself, at module level.
fn module_own_names<'a>(
    ports: &'a PortList,
    params: &'a [xezim_core::ast::decl::ParameterDeclaration],
    items: &'a [ModuleItem],
) -> HashSet<&'a str> {
    use xezim_core::ast::decl::ParameterKind;
    let mut out: HashSet<&str> = HashSet::new();
    match ports {
        PortList::Ansi(ps) => out.extend(ps.iter().map(|p| p.name.name.as_str())),
        PortList::NonAnsi(ns) => out.extend(ns.iter().map(|n| n.name.as_str())),
        PortList::Empty => {}
    }
    let add_params = |pd: &'a xezim_core::ast::decl::ParameterDeclaration,
                      out: &mut HashSet<&'a str>| {
        match &pd.kind {
            ParameterKind::Data { assignments, .. } => {
                out.extend(assignments.iter().map(|a| a.name.name.as_str()))
            }
            ParameterKind::Type { assignments } => {
                out.extend(assignments.iter().map(|a| a.name.name.as_str()))
            }
        }
    };
    for pd in params {
        add_params(pd, &mut out);
    }
    for it in items {
        match it {
            ModuleItem::DataDeclaration(d) => {
                out.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
            }
            ModuleItem::NetDeclaration(d) => {
                out.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
            }
            ModuleItem::PortDeclaration(d) => {
                out.extend(d.declarators.iter().map(|v| v.name.name.as_str()))
            }
            ModuleItem::ParameterDeclaration(pd) | ModuleItem::LocalparamDeclaration(pd) => {
                add_params(pd, &mut out)
            }
            ModuleItem::TypedefDeclaration(t) => {
                out.insert(t.name.name.as_str());
            }
            ModuleItem::FunctionDeclaration(f) => {
                out.insert(f.name.name.name.as_str());
            }
            ModuleItem::TaskDeclaration(t) => {
                out.insert(t.name.name.name.as_str());
            }
            ModuleItem::ModuleInstantiation(mi) => {
                out.extend(mi.instances.iter().map(|i| i.name.name.as_str()))
            }
            ModuleItem::ClassDeclaration(c) => {
                out.insert(c.name.name.as_str());
            }
            _ => {}
        }
    }
    out
}

/// Every expression in a module's processes, continuous assignments and
/// declaration initializers.
fn module_exprs<'a>(items: &'a [ModuleItem], f: &mut dyn FnMut(&'a Expression)) {
    for it in items {
        match it {
            ModuleItem::ContinuousAssign(ca) => {
                for (l, r) in &ca.assignments {
                    f(l);
                    f(r);
                }
            }
            // §8.25.1: `int x = C::p;` — a bare `C::` on a parameterized class in a
            // variable declaration's initializer is an illegal unspecialized
            // scope reference, but no statement walk saw it.
            ModuleItem::DataDeclaration(d) => {
                for decl in &d.declarators {
                    if let Some(init) = &decl.init {
                        f(init);
                    }
                }
            }
            ModuleItem::InitialConstruct(i) => collect_stmt_exprs(&i.stmt, f),
            ModuleItem::AlwaysConstruct(a) => collect_stmt_exprs(&a.stmt, f),
            _ => {}
        }
    }
}

fn collect_stmt_exprs<'a>(st: &'a Statement, f: &mut dyn FnMut(&'a Expression)) {
    match &st.kind {
        StatementKind::Expr(e) => f(e),
        StatementKind::BlockingAssign { lvalue, rvalue }
        | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
            f(lvalue);
            f(rvalue);
        }
        StatementKind::If {
            condition,
            then_stmt,
            else_stmt,
            ..
        } => {
            f(condition);
            collect_stmt_exprs(then_stmt, f);
            if let Some(e) = else_stmt {
                collect_stmt_exprs(e, f);
            }
        }
        StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
            stmts.iter().for_each(|s| collect_stmt_exprs(s, f))
        }
        StatementKind::TimingControl { stmt, .. } => collect_stmt_exprs(stmt, f),
        StatementKind::While { condition, body } | StatementKind::DoWhile { body, condition } => {
            f(condition);
            collect_stmt_exprs(body, f);
        }
        StatementKind::For { body, .. }
        | StatementKind::Foreach { body, .. }
        | StatementKind::Repeat { body, .. }
        | StatementKind::Forever { body } => collect_stmt_exprs(body, f),
        StatementKind::Case { expr, items, .. } => {
            f(expr);
            items.iter().for_each(|it| collect_stmt_exprs(&it.stmt, f));
        }
        _ => {}
    }
}

/// §26.3: a name that two wildcard-imported packages both declare is not
/// visible through either import; referencing it without a local declaration
/// or an explicit import is an error.
fn check_wildcard_import_conflicts(
    scope: &str,
    ports: &PortList,
    params: &[xezim_core::ast::decl::ParameterDeclaration],
    items: &[ModuleItem],
    pkgs: &HashMap<String, HashSet<String>>,
    errs: &mut Vec<String>,
) {
    let (wild, explicit) = module_imports(items);
    if wild.len() < 2 {
        return;
    }
    let own = module_own_names(ports, params, items);
    let mut count: HashMap<&str, usize> = HashMap::new();
    let mut uniq: Vec<&str> = wild.clone();
    uniq.sort();
    uniq.dedup();
    for &p in &uniq {
        for n in pkgs.get(p).into_iter().flatten() {
            *count.entry(n.as_str()).or_default() += 1;
        }
    }
    let ambiguous =
        |n: &str| count.get(n).is_some_and(|&c| c > 1) && !own.contains(n) && !explicit.contains(n);
    let mut hits: Vec<String> = Vec::new();
    for it in items {
        if let ModuleItem::DataDeclaration(d) = it
            && let DataType::TypeReference { name, .. } = &d.data_type
            && name.scopes.is_empty()
            && ambiguous(&name.name.name)
        {
            hits.push(name.name.name.clone());
        }
    }
    let mut locals: HashSet<String> = HashSet::new();
    for it in items {
        let st = match it {
            ModuleItem::InitialConstruct(i) => &i.stmt,
            ModuleItem::AlwaysConstruct(a) => &a.stmt,
            _ => continue,
        };
        for_each_stmt(st, &mut |s| {
            if let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &s.kind
            {
                locals.extend(declarators.iter().map(|d| d.name.name.clone()));
            }
        });
    }
    module_exprs(items, &mut |e| {
        for_each_expr(e, &mut |x| {
            if let ExprKind::Ident(h) = &x.kind
                && h.path.len() == 1
                && h.root.is_none()
                && ambiguous(&h.path[0].name.name)
                && !locals.contains(&h.path[0].name.name)
            {
                hits.push(h.path[0].name.name.clone());
            }
        })
    });
    hits.sort();
    hits.dedup();
    for n in hits {
        let packages = uniq
            .iter()
            .filter(|p| pkgs.get(**p).is_some_and(|names| names.contains(&n)))
            .map(|p| format!("'{p}'"))
            .collect::<Vec<_>>()
            .join(", ");
        errs.push(format!(
            "'{n}' is declared by more than one wildcard-imported package ({packages}), so it is not \
             visible in scope '{scope}' (IEEE 1800-2023 §26.3)"
        ));
    }
}

/// §26.3: a name a module only imports is not one of its members, so a
/// hierarchical reference cannot reach it through an instance (`m.x` where
/// module M does `import P::x;`).
fn check_imported_hier_refs(
    defs: &[&SourceDefinition],
    items: &[ModuleItem],
    pkgs: &HashMap<String, HashSet<String>>,
    errs: &mut Vec<String>,
) {
    let mut inst_of: HashMap<&str, &str> = HashMap::new();
    for it in items {
        if let ModuleItem::ModuleInstantiation(mi) = it {
            for i in &mi.instances {
                inst_of.insert(i.name.name.as_str(), mi.module_name.name.as_str());
            }
        }
    }
    if inst_of.is_empty() {
        return;
    }
    let mut hits: Vec<(String, String)> = Vec::new();
    module_exprs(items, &mut |e| {
        for_each_expr(e, &mut |x| {
            let (inst, member) = match &x.kind {
                ExprKind::MemberAccess { expr, member } => match &expr.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                        (h.path[0].name.name.as_str(), member.name.as_str())
                    }
                    _ => return,
                },
                ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty() => {
                    (h.path[0].name.name.as_str(), h.path[1].name.name.as_str())
                }
                _ => return,
            };
            let Some(&module) = inst_of.get(inst) else {
                return;
            };
            let Some(m) = defs.iter().find_map(|d| match d {
                SourceDefinition::Module(m) if m.name.name == module => Some(m),
                _ => None,
            }) else {
                return;
            };
            let own = module_own_names(&m.ports, &m.params, &m.items);
            if own.contains(member)
                || m.items.iter().any(|it| {
                    matches!(
                        it,
                        ModuleItem::GenerateRegion(_)
                            | ModuleItem::GenerateIf(_)
                            | ModuleItem::GenerateFor(_)
                            | ModuleItem::GenerateCase(_)
                    )
                })
            {
                return;
            }
            let (wild, explicit) = module_imports(&m.items);
            let imported = explicit.contains(member)
                || wild
                    .iter()
                    .any(|p| pkgs.get(*p).is_some_and(|ns| ns.contains(member)));
            if imported {
                hits.push((inst.to_string(), member.to_string()));
            }
        })
    });
    for (inst, member) in hits {
        errs.push(format!(
            "'{inst}.{member}': '{member}' is only imported into the instantiated module, \
             not declared there, so it is not visible hierarchically (LRM 1800-2017 §26.3)"
        ));
    }
}

/// The classes every module sees: the top-level ones and those in packages.
fn global_classes<'a>(defs: &[&'a SourceDefinition]) -> HashMap<&'a str, &'a ClassDeclaration> {
    let mut map = HashMap::new();
    for d in defs {
        match d {
            SourceDefinition::Class(c) => {
                map.insert(c.name.name.as_str(), &**c);
            }
            SourceDefinition::Package(p) => {
                for it in &p.items {
                    if let xezim_core::ast::decl::PackageItem::Class(c) = it {
                        map.entry(c.name.name.as_str()).or_insert(c);
                    }
                }
            }
            _ => {}
        }
    }
    map
}

/// Every class visible to a module: its own over the global ones. A module
/// that declares no class shares the global map.
fn visible_classes<'g, 'a>(
    global: &'g HashMap<&'a str, &'a ClassDeclaration>,
    items: &'a [ModuleItem],
) -> std::borrow::Cow<'g, HashMap<&'a str, &'a ClassDeclaration>> {
    let own = items.iter().filter_map(|it| match it {
        ModuleItem::ClassDeclaration(c) => Some(c),
        _ => None,
    });
    if own.clone().next().is_none() {
        return std::borrow::Cow::Borrowed(global);
    }
    let mut map = global.clone();
    for c in own {
        map.insert(c.name.name.as_str(), c);
    }
    std::borrow::Cow::Owned(map)
}

/// §8.18: a `local` member is visible only inside its own class, not in a
/// class derived from it (`$display(a_loc)` in a subclass method).
fn check_inherited_local_access(
    classes: &HashMap<&str, &ClassDeclaration>,
    items: &[ModuleItem],
    errs: &mut Vec<String>,
) {
    fn members(c: &ClassDeclaration) -> Vec<(&str, bool)> {
        let mut out = Vec::new();
        for it in &c.items {
            match it {
                ClassItem::Property(p) => {
                    let local = p.qualifiers.contains(&ClassQualifier::Local);
                    out.extend(p.declarators.iter().map(|d| (d.name.name.as_str(), local)));
                }
                ClassItem::Method(m) => {
                    let n = match &m.kind {
                        ClassMethodKind::Function(f)
                        | ClassMethodKind::PureVirtual(f)
                        | ClassMethodKind::Extern(f) => &f.name.name.name,
                        ClassMethodKind::Task(t) => &t.name.name.name,
                    };
                    out.push((n.as_str(), m.qualifiers.contains(&ClassQualifier::Local)));
                }
                ClassItem::Typedef(t) => out.push((t.name.name.as_str(), false)),
                ClassItem::Parameter(pd) => {
                    if let xezim_core::ast::decl::ParameterKind::Data { assignments, .. } = &pd.kind
                    {
                        out.extend(assignments.iter().map(|a| (a.name.name.as_str(), false)));
                    }
                }
                _ => {}
            }
        }
        out
    }
    for it in items {
        let ModuleItem::ClassDeclaration(c) = it else {
            continue;
        };
        // The first declaration of each name up the chain, and whether it
        // is an ancestor's local member.
        let mut hidden: HashSet<&str> = HashSet::new();
        let mut seen: HashSet<&str> = members(c).into_iter().map(|(n, _)| n).collect();
        let mut base = c.extends.as_ref().map(|e| e.name.name.as_str());
        let mut depth = 0;
        while let Some(b) = base
            && depth < 32
        {
            let Some(bc) = classes.get(b) else {
                // An unknown ancestor may declare anything.
                hidden.clear();
                break;
            };
            for (n, local) in members(bc) {
                if seen.insert(n) && local {
                    hidden.insert(n);
                }
            }
            base = bc.extends.as_ref().map(|e| e.name.name.as_str());
            depth += 1;
        }
        if hidden.is_empty() {
            continue;
        }
        for ci in &c.items {
            let ClassItem::Method(m) = ci else { continue };
            let (ports, body) = match &m.kind {
                ClassMethodKind::Function(f) => (&f.ports, &f.items),
                ClassMethodKind::Task(t) => (&t.ports, &t.items),
                _ => continue,
            };
            let mut locals: HashSet<String> = ports.iter().map(|p| p.name.name.clone()).collect();
            for st in body {
                for_each_stmt(st, &mut |s| {
                    if let StatementKind::VarDecl { declarators, .. }
                    | StatementKind::ParamDecl { declarators, .. } = &s.kind
                    {
                        locals.extend(declarators.iter().map(|d| d.name.name.clone()));
                    }
                });
            }
            let mut hits: Vec<String> = Vec::new();
            for st in body {
                for_each_stmt_expr(st, &mut |e| {
                    let n = match &e.kind {
                        ExprKind::Ident(h) if h.path.len() == 1 => h.path[0].name.name.as_str(),
                        ExprKind::MemberAccess { expr, member }
                            if matches!(expr.kind, ExprKind::This) =>
                        {
                            member.name.as_str()
                        }
                        _ => return,
                    };
                    if hidden.contains(n) && !locals.contains(n) {
                        hits.push(n.to_string());
                    }
                });
            }
            hits.sort();
            hits.dedup();
            for n in hits {
                errs.push(format!(
                    "class '{}': '{n}' is a local member of a base class and is not visible \
                     in a derived class (LRM 1800-2017 §8.18)",
                    c.name.name
                ));
            }
        }
    }
}

/// §8.25.1: outside its own declaration, a parameterized class is named with
/// a parameter value list before `::` (`par_cls#()::b`), never bare.
fn check_unspecialized_class_scope(
    classes: &HashMap<&str, &ClassDeclaration>,
    items: &[ModuleItem],
    errs: &mut Vec<String>,
) {
    // Names the module declares as something other than a class.
    let mut own = module_own_names(&PortList::Empty, &[], items);
    for it in items {
        if let ModuleItem::ClassDeclaration(c) = it {
            own.remove(c.name.name.as_str());
        }
    }
    let mut hits: Vec<String> = Vec::new();
    module_exprs(items, &mut |e| {
        for_each_expr(e, &mut |x| {
            if let ExprKind::MemberAccess { expr, .. } = &x.kind
                && let ExprKind::Ident(h) = &expr.kind
                && h.path.len() == 1
                && h.path[0].selects.is_empty()
                && let n = h.path[0].name.name.as_str()
                && classes.get(n).is_some_and(|c| !c.params.is_empty())
                && !own.contains(n)
            {
                hits.push(n.to_string());
            }
        })
    });
    hits.sort();
    hits.dedup();
    for n in hits {
        errs.push(format!(
            "parameterized class '{n}' needs a parameter value list (`{n}#(...)::`) before \
             `::` (LRM 1800-2017 §8.25.1)"
        ));
    }
}

/// §29.8: a UDP instance takes at most two delays (rise and fall).
fn check_udp_instance_delays(
    defs: &[&SourceDefinition],
    items: &[ModuleItem],
    errs: &mut Vec<String>,
) {
    for it in items {
        let ModuleItem::ModuleInstantiation(mi) = it else {
            continue;
        };
        let is_udp = defs
            .iter()
            .any(|d| matches!(d, SourceDefinition::Udp(u) if u.name.name == mi.module_name.name));
        let n = mi.params.as_ref().map_or(0, |p| p.len());
        if is_udp && n > 2 {
            errs.push(format!(
                "UDP instance of '{}' has {n} delays; a UDP takes at most two \
                 (LRM 1800-2017 §29.8)",
                mi.module_name.name
            ));
        }
    }
}

/// §23.6 / §13.3: a name followed by `.member` must be a scope, an interface,
/// a struct or a class handle. A plain net, variable or port is none of these
/// (`assign y = a.b;` with `input a;`), and a subroutine's scope holds only
/// its own ports, variables and named blocks (`my_task.missing = 0;`).
fn check_member_access_roots(items: &[ModuleItem], errs: &mut Vec<String>) {
    // Names declared with a plain (vector or implicit) type.
    let mut plain: HashSet<&str> = HashSet::new();
    let mut other: HashSet<&str> = HashSet::new();
    let is_plain = |dt: &DataType| {
        matches!(
            dt,
            DataType::IntegerVector { .. }
                | DataType::Implicit { .. }
                | DataType::IntegerAtom { .. }
        )
    };
    for it in items {
        match it {
            ModuleItem::PortDeclaration(d) => {
                for v in &d.declarators {
                    if is_plain(&d.data_type) && v.dimensions.is_empty() {
                        plain.insert(v.name.name.as_str());
                    } else {
                        other.insert(v.name.name.as_str());
                    }
                }
            }
            // An array has methods (`q.size()`), so only scalars and vectors.
            ModuleItem::NetDeclaration(d) => {
                for v in &d.declarators {
                    if is_plain(&d.data_type) && v.dimensions.is_empty() {
                        plain.insert(v.name.name.as_str());
                    } else {
                        other.insert(v.name.name.as_str());
                    }
                }
            }
            ModuleItem::DataDeclaration(d) => {
                for v in &d.declarators {
                    if is_plain(&d.data_type) && v.dimensions.is_empty() {
                        plain.insert(v.name.name.as_str());
                    } else {
                        other.insert(v.name.name.as_str());
                    }
                }
            }
            ModuleItem::ModuleInstantiation(mi) => {
                other.extend(mi.instances.iter().map(|i| i.name.name.as_str()))
            }
            ModuleItem::GenerateRegion(_)
            | ModuleItem::GenerateIf(_)
            | ModuleItem::GenerateFor(_)
            | ModuleItem::GenerateCase(_) => return,
            _ => {}
        }
    }
    // Subroutine scopes: the names reachable inside each one.
    let mut subs: HashMap<&str, HashSet<String>> = HashMap::new();
    for it in items {
        let (name, ports, body) = match it {
            ModuleItem::FunctionDeclaration(f) => (&f.name.name.name, &f.ports, &f.items),
            ModuleItem::TaskDeclaration(t) => (&t.name.name.name, &t.ports, &t.items),
            _ => continue,
        };
        let mut names: HashSet<String> = ports.iter().map(|p| p.name.name.clone()).collect();
        for st in body {
            for_each_stmt(st, &mut |s| match &s.kind {
                StatementKind::VarDecl { declarators, .. }
                | StatementKind::ParamDecl { declarators, .. } => {
                    names.extend(declarators.iter().map(|d| d.name.name.clone()))
                }
                StatementKind::SeqBlock { name: Some(n), .. }
                | StatementKind::ParBlock { name: Some(n), .. } => {
                    names.insert(n.name.clone());
                }
                _ => {}
            });
        }
        subs.insert(name.as_str(), names);
    }
    // Any name a process or subroutine redeclares may mean something else
    // where it is used.
    let mut locals: HashSet<String> = HashSet::new();
    for it in items {
        let stmts: Vec<&Statement> = match it {
            ModuleItem::InitialConstruct(i) => vec![&i.stmt],
            ModuleItem::AlwaysConstruct(a) => vec![&a.stmt],
            ModuleItem::FunctionDeclaration(f) => f.items.iter().collect(),
            ModuleItem::TaskDeclaration(t) => t.items.iter().collect(),
            _ => continue,
        };
        for st in stmts {
            for_each_stmt(st, &mut |s| {
                if let StatementKind::VarDecl { declarators, .. }
                | StatementKind::ParamDecl { declarators, .. } = &s.kind
                {
                    locals.extend(declarators.iter().map(|d| d.name.name.clone()));
                }
            });
        }
    }
    let mut hits: Vec<String> = Vec::new();
    module_exprs(items, &mut |e| {
        for_each_expr(e, &mut |x| {
            let ExprKind::MemberAccess { expr, member } = &x.kind else {
                return;
            };
            let ExprKind::Ident(h) = &expr.kind else {
                return;
            };
            if h.path.len() != 1 || !h.path[0].selects.is_empty() {
                return;
            }
            let root = h.path[0].name.name.as_str();
            if locals.contains(root) {
                return;
            }
            if plain.contains(root) && !other.contains(root) && !subs.contains_key(root) {
                hits.push(format!(
                    "'{root}' is not a scope, so '{root}.{}' names nothing \
                     (LRM 1800-2017 §23.6)",
                    member.name
                ));
            } else if let Some(names) = subs.get(root)
                && !plain.contains(root)
                && !other.contains(root)
                && !names.contains(&member.name)
            {
                hits.push(format!(
                    "'{}' is not declared in subroutine '{root}' (LRM 1800-2017 §23.6)",
                    member.name
                ));
            }
        })
    });
    hits.sort();
    hits.dedup();
    errs.extend(hits);
}

/// §13.5: an `event` is not a value, so it cannot be passed to a subroutine
/// input that is not itself an event (`func(evt)` with `input arg;`).
fn check_event_arguments(items: &[ModuleItem], errs: &mut Vec<String>) {
    let mut events: HashSet<&str> = HashSet::new();
    for it in items {
        if let ModuleItem::DataDeclaration(d) = it
            && matches!(
                d.data_type,
                DataType::Simple {
                    kind: xezim_core::ast::types::SimpleType::Event,
                    ..
                }
            )
        {
            events.extend(d.declarators.iter().map(|v| v.name.name.as_str()));
        }
    }
    if events.is_empty() {
        return;
    }
    let mut subs: HashMap<&str, &[xezim_core::ast::decl::FunctionPort]> = HashMap::new();
    for it in items {
        match it {
            ModuleItem::FunctionDeclaration(f) => {
                subs.insert(f.name.name.name.as_str(), &f.ports);
            }
            ModuleItem::TaskDeclaration(t) => {
                subs.insert(t.name.name.name.as_str(), &t.ports);
            }
            _ => {}
        }
    }
    let mut hits: Vec<String> = Vec::new();
    module_exprs(items, &mut |e| {
        for_each_expr(e, &mut |x| {
            let ExprKind::Call { func, args } = &x.kind else {
                return;
            };
            let ExprKind::Ident(h) = &func.kind else {
                return;
            };
            if h.path.len() != 1 {
                return;
            }
            let Some(ports) = subs.get(h.path[0].name.name.as_str()) else {
                return;
            };
            for (a, p) in args.iter().zip(ports.iter()) {
                if let ExprKind::Ident(ah) = &a.kind
                    && ah.path.len() == 1
                    && ah.path[0].selects.is_empty()
                    && events.contains(ah.path[0].name.name.as_str())
                    && !matches!(
                        p.data_type,
                        DataType::Simple {
                            kind: xezim_core::ast::types::SimpleType::Event,
                            ..
                        }
                    )
                {
                    hits.push(format!(
                        "event '{}' passed to non-event argument '{}' of '{}' \
                         (LRM 1800-2017 §13.5)",
                        ah.path[0].name.name, p.name.name, h.path[0].name.name
                    ));
                }
            }
        })
    });
    hits.sort();
    hits.dedup();
    errs.extend(hits);
}

/// §6.10: an undeclared name implies a net only as the target of a
/// continuous assignment or as a port or terminal connection. Read on the
/// right-hand side of a module-level continuous assignment it is undeclared.
/// Top module only, whose implicit nets the elaboration lists.
fn check_cont_assign_rhs_names(
    ports: &PortList,
    items: &[ModuleItem],
    is_top: bool,
    pkg_names: &HashSet<String>,
    elab: &ElaboratedModule,
    errs: &mut Vec<String>,
) {
    fn bare(e: &Expression, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                out.push(h.path[0].name.name.clone())
            }
            ExprKind::Concatenation(xs) => xs.iter().for_each(|x| bare(x, out)),
            ExprKind::Index { expr, .. } | ExprKind::RangeSelect { expr, .. } => bare(expr, out),
            ExprKind::Paren(x) => bare(x, out),
            _ => {}
        }
    }
    fn reads(e: &Expression, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                out.push(h.path[0].name.name.clone())
            }
            ExprKind::Unary { operand, .. } => reads(operand, out),
            ExprKind::Binary { left, right, .. } => {
                reads(left, out);
                reads(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                reads(condition, out);
                reads(then_expr, out);
                reads(else_expr, out);
            }
            ExprKind::Concatenation(xs) => xs.iter().for_each(|x| reads(x, out)),
            ExprKind::Replication { count, exprs } => {
                reads(count, out);
                exprs.iter().for_each(|x| reads(x, out));
            }
            ExprKind::Index { expr, index } => {
                reads(expr, out);
                reads(index, out);
            }
            ExprKind::RangeSelect {
                expr, left, right, ..
            } => {
                reads(expr, out);
                reads(left, out);
                reads(right, out);
            }
            ExprKind::Paren(x) => reads(x, out),
            ExprKind::Call { args, .. } | ExprKind::SystemCall { args, .. } => {
                args.iter().for_each(|a| reads(a, out))
            }
            _ => {}
        }
    }
    // Every name the module declares itself (an unpacked array is listed
    // with the implicit nets as a placeholder).
    fn declared(items: &[ModuleItem], out: &mut HashSet<String>) {
        use xezim_core::ast::decl::ParameterKind;
        for it in items {
            match it {
                ModuleItem::DataDeclaration(d) => {
                    out.extend(d.declarators.iter().map(|v| v.name.name.clone()))
                }
                ModuleItem::NetDeclaration(d) => {
                    out.extend(d.declarators.iter().map(|v| v.name.name.clone()))
                }
                ModuleItem::PortDeclaration(d) => {
                    out.extend(d.declarators.iter().map(|v| v.name.name.clone()))
                }
                ModuleItem::ParameterDeclaration(pd) | ModuleItem::LocalparamDeclaration(pd) => {
                    if let ParameterKind::Data { assignments, .. } = &pd.kind {
                        out.extend(assignments.iter().map(|a| a.name.name.clone()));
                    }
                }
                ModuleItem::GenerateRegion(g) => declared(&g.items, out),
                ModuleItem::GenerateFor(g) => declared(&g.items, out),
                ModuleItem::GenerateIf(g) => g.branches.iter().for_each(|(_, b)| declared(b, out)),
                ModuleItem::GenerateCase(g) => g.arms.iter().for_each(|a| declared(&a.items, out)),
                _ => {}
            }
        }
    }
    if !is_top
        || !items
            .iter()
            .any(|it| matches!(it, ModuleItem::ContinuousAssign(_)))
    {
        return;
    }
    let mut names = HashSet::new();
    declared(items, &mut names);
    match ports {
        PortList::Ansi(ps) => names.extend(ps.iter().map(|p| p.name.name.clone())),
        PortList::NonAnsi(ns) => names.extend(ns.iter().map(|n| n.name.clone())),
        PortList::Empty => {}
    }
    // Names an implicit net may legally come from.
    let mut implied = Vec::new();
    let mut rhs = Vec::new();
    for it in items {
        match it {
            ModuleItem::ContinuousAssign(ca) => {
                for (l, r) in &ca.assignments {
                    bare(l, &mut implied);
                    reads(r, &mut rhs);
                }
            }
            ModuleItem::ModuleInstantiation(mi) => {
                for c in mi.instances.iter().flat_map(|i| &i.connections) {
                    match c {
                        xezim_core::ast::decl::PortConnection::Ordered(Some(e))
                        | xezim_core::ast::decl::PortConnection::Named { expr: Some(e), .. } => {
                            bare(e, &mut implied)
                        }
                        xezim_core::ast::decl::PortConnection::NamedIdent { actual, .. } => {
                            implied.push(actual.name.clone());
                        }
                        _ => {}
                    }
                }
            }
            ModuleItem::GateInstantiation(g) => {
                for t in g.instances.iter().flat_map(|i| &i.terminals) {
                    bare(t, &mut implied);
                }
            }
            _ => {}
        }
    }
    rhs.sort();
    rhs.dedup();
    for n in rhs {
        if elab.implicit_nets.contains(&n)
            && !names.contains(&n)
            && !implied.contains(&n)
            && !pkg_names.contains(&n)
        {
            errs.push(format!(
                "'{n}' is read by a continuous assignment but never declared (LRM 1800-2017 §6.10)"
            ));
        }
    }
}

/// §6.21: an automatic variable may not be referenced by `$monitor` (or
/// `$monitorb/h/o`), which keeps reading its arguments after the process
/// that declared them is gone. Loop variables declared in a `for` header
/// or named by `foreach` are automatic (§12.7.1, §12.7.3), as are variables
/// declared `automatic`, and the ports and locals of an automatic task or
/// function and of every class method. The monitor printed x for them.
fn check_monitor_automatic(items: &[ModuleItem], errs: &mut Vec<String>) {
    for it in items {
        match it {
            ModuleItem::InitialConstruct(i) => monitor_walk(&i.stmt, &mut vec![], false, errs),
            ModuleItem::AlwaysConstruct(a) => monitor_walk(&a.stmt, &mut vec![], false, errs),
            ModuleItem::TaskDeclaration(t) => {
                let auto = matches!(
                    t.lifetime,
                    Some(xezim_core::ast::types::Lifetime::Automatic)
                );
                monitor_subroutine(&t.ports, &t.items, auto, errs);
            }
            ModuleItem::FunctionDeclaration(f) => {
                let auto = matches!(
                    f.lifetime,
                    Some(xezim_core::ast::types::Lifetime::Automatic)
                );
                monitor_subroutine(&f.ports, &f.items, auto, errs);
            }
            ModuleItem::ClassDeclaration(c) => monitor_class(c, errs),
            _ => {}
        }
    }
}

/// §8.11 / §8.15: `this` and `super` are only legal inside class methods.
/// Outside any class they are unresolved references, which the reference simulator rejects.
fn check_this_in_module(name: &str, items: &[ModuleItem], errs: &mut Vec<String>) {
    let mut hit_this = false;
    let mut hit_super = false;
    module_exprs(items, &mut |e| {
        for_each_expr(e, &mut |x| {
            hit_this |= expr_is_this(x);
            hit_super |= expr_is_super(x);
        })
    });
    for it in items {
        let stmts = match it {
            ModuleItem::FunctionDeclaration(f) if f.name.scopes.is_empty() => &f.items,
            ModuleItem::TaskDeclaration(t) if t.name.scopes.is_empty() => &t.items,
            _ => continue,
        };
        for st in stmts {
            for_each_stmt_expr(st, &mut |e| {
                for_each_expr(e, &mut |x| {
                    hit_this |= expr_is_this(x);
                    hit_super |= expr_is_super(x);
                })
            });
        }
    }
    if hit_this {
        errs.push(format!(
            "'this' is only valid inside a non-static class method; the module or scope '{name}' \
             has no `this` handle (IEEE 1800-2017 §8.11)"
        ));
    }
    if hit_super {
        errs.push(format!(
            "'super' is only legal inside a derived class method; '{name}' has no `super` handle (IEEE 1800-2023 §8.15)"
        ));
    }
}

fn check_this_in_stmts(name: &str, stmts: &[Statement], errs: &mut Vec<String>) {
    let mut hit_this = false;
    let mut hit_super = false;
    for st in stmts {
        for_each_stmt_expr(st, &mut |e| {
            for_each_expr(e, &mut |x| {
                hit_this |= expr_is_this(x);
                hit_super |= expr_is_super(x);
            })
        });
    }
    if hit_this {
        errs.push(format!(
            "'this' is only valid inside a non-static class method; the module or scope '{name}' \
             has no `this` handle (IEEE 1800-2017 §8.11)"
        ));
    }
    if hit_super {
        errs.push(format!(
            "'super' is only legal inside a derived class method; '{name}' has no `super` handle (IEEE 1800-2023 §8.15)"
        ));
    }
}

/// True when `e` is the bare `this` handle (an unresolved-reference context
/// or an lvalue being reassigned), not a member read through it.
fn expr_is_this(e: &Expression) -> bool {
    match &e.kind {
        ExprKind::This => true,
        ExprKind::Ident(h) => {
            h.root.is_none() && h.path.first().is_some_and(|p| p.name.name == "this")
        }
        _ => false,
    }
}

/// True when `e` references `super`.
fn expr_is_super(e: &Expression) -> bool {
    match &e.kind {
        ExprKind::Ident(h) => {
            h.root.is_none() && h.path.first().is_some_and(|p| p.name.name == "super")
        }
        _ => false,
    }
}

/// §8.10: in a static method a bare name that denotes a non-static property
/// or a non-static method of the same class is an illegal access — unless the
/// name is shadowed by a formal or local of the method itself. Returns the
/// offending member names. (Qualified `C::x` / member reads through a
/// receiver are handled elsewhere and are not bare-name accesses.)
fn expr_nonstatic_hits(
    e: &Expression,
    nonstatic_props: &HashSet<&str>,
    nonstatic_methods: &HashSet<&str>,
    locals: &HashSet<String>,
) -> Vec<String> {
    match &e.kind {
        ExprKind::Ident(h)
            if h.root.is_none()
                && h.path.len() == 1
                && h.path[0].selects.is_empty() =>
        {
            let n = h.path[0].name.name.as_str();
            if !locals.contains(n) && nonstatic_props.contains(n) {
                vec![n.to_string()]
            } else {
                Vec::new()
            }
        }
        ExprKind::Call { func, .. } => match &func.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty() =>
            {
                let n = h.path[0].name.name.as_str();
                if !locals.contains(n) && nonstatic_methods.contains(n) {
                    vec![format!("{n}()")]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn monitor_class(c: &ClassDeclaration, errs: &mut Vec<String>) {
    for ci in &c.items {
        match ci {
            ClassItem::Method(m) => match &m.kind {
                ClassMethodKind::Function(f) => monitor_subroutine(&f.ports, &f.items, true, errs),
                ClassMethodKind::Task(t) => monitor_subroutine(&t.ports, &t.items, true, errs),
                _ => {}
            },
            ClassItem::Class(inner) => monitor_class(inner, errs),
            _ => {}
        }
    }
}

fn monitor_subroutine(
    ports: &[xezim_core::ast::decl::FunctionPort],
    body: &[Statement],
    auto: bool,
    errs: &mut Vec<String>,
) {
    let mut scopes: Vec<Vec<(String, bool)>> =
        vec![ports.iter().map(|p| (p.name.name.clone(), auto)).collect()];
    for s in body {
        monitor_stmt(s, &mut scopes, auto, errs);
    }
}

fn monitor_walk(
    stmt: &Statement,
    scopes: &mut Vec<Vec<(String, bool)>>,
    auto: bool,
    errs: &mut Vec<String>,
) {
    scopes.push(Vec::new());
    monitor_stmt(stmt, scopes, auto, errs);
    scopes.pop();
}

/// Declares the statement's variables in the innermost scope and checks any
/// `$monitor` it makes. `auto` is the default lifetime of the enclosing
/// subroutine (block variables of a static context are static).
fn monitor_stmt(
    stmt: &Statement,
    scopes: &mut Vec<Vec<(String, bool)>>,
    auto: bool,
    errs: &mut Vec<String>,
) {
    use xezim_core::ast::stmt::ForInit;
    use xezim_core::ast::types::Lifetime;
    match &stmt.kind {
        StatementKind::VarDecl {
            lifetime,
            declarators,
            ..
        } => {
            let is_auto = match lifetime {
                Some(Lifetime::Automatic) => true,
                Some(Lifetime::Static) => false,
                None => auto,
            };
            if let Some(top) = scopes.last_mut() {
                for d in declarators {
                    top.push((d.name.name.clone(), is_auto));
                }
            }
        }
        StatementKind::ParamDecl { declarators, .. } => {
            if let Some(top) = scopes.last_mut() {
                for d in declarators {
                    top.push((d.name.name.clone(), false));
                }
            }
        }
        StatementKind::Expr(e) => {
            if let ExprKind::SystemCall { name, args } = &e.kind
                && matches!(
                    name.as_str(),
                    "$monitor" | "$monitorb" | "$monitorh" | "$monitoro"
                )
            {
                let mut seen: Vec<String> = Vec::new();
                for a in args {
                    let mut ids = Vec::new();
                    monitor_idents(a, &mut ids);
                    for id in ids {
                        let automatic = scopes
                            .iter()
                            .rev()
                            .find_map(|s| s.iter().rev().find(|(n, _)| *n == id).map(|(_, a)| *a))
                            .unwrap_or(false);
                        if automatic && !seen.contains(&id) {
                            errs.push(format!(
                                "automatic variable '{}' is not allowed as an argument to {} \
                                 (LRM 1800-2017 §6.21)",
                                id, name
                            ));
                            seen.push(id);
                        }
                    }
                }
            }
        }
        StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
            scopes.push(Vec::new());
            for s in stmts {
                monitor_stmt(s, scopes, auto, errs);
            }
            scopes.pop();
        }
        StatementKind::For { init, body, .. } => {
            let vars: Vec<(String, bool)> = init
                .iter()
                .filter_map(|i| match i {
                    ForInit::VarDecl { name, .. } => Some((name.name.clone(), true)),
                    ForInit::Assign { .. } => None,
                })
                .collect();
            scopes.push(vars);
            monitor_walk(body, scopes, auto, errs);
            scopes.pop();
        }
        StatementKind::Foreach { vars, body, .. } => {
            scopes.push(
                vars.iter()
                    .flatten()
                    .map(|v| (v.name.clone(), true))
                    .collect(),
            );
            monitor_walk(body, scopes, auto, errs);
            scopes.pop();
        }
        StatementKind::If {
            then_stmt,
            else_stmt,
            ..
        } => {
            monitor_walk(then_stmt, scopes, auto, errs);
            if let Some(e) = else_stmt {
                monitor_walk(e, scopes, auto, errs);
            }
        }
        StatementKind::Case { items, .. } => {
            for it in items {
                monitor_walk(&it.stmt, scopes, auto, errs);
            }
        }
        StatementKind::While { body, .. }
        | StatementKind::DoWhile { body, .. }
        | StatementKind::Repeat { body, .. }
        | StatementKind::Forever { body }
        | StatementKind::TimingControl { stmt: body, .. }
        | StatementKind::Wait { stmt: body, .. } => monitor_walk(body, scopes, auto, errs),
        _ => {}
    }
}

/// §10.9.1: an ordered assignment pattern for an unpacked array has exactly
/// one item per element of the dimension it fills (`'{1,2,3}` for a
/// `[1:4]` row is illegal). Checked for module-scope arrays whose bounds are
/// literals (no parameter can change them), assigned whole or by row;
/// patterns with `default:`, keys, member names or replication are not
/// counted. A name declared again in a procedural block is skipped.
fn check_unpacked_pattern_counts(items: &[ModuleItem], errs: &mut Vec<String>) {
    let mut arrays: std::collections::HashMap<String, Vec<(i64, i64)>> =
        std::collections::HashMap::new();
    let mut shadowed: HashSet<String> = HashSet::default();
    for it in items {
        if let ModuleItem::DataDeclaration(d) = it {
            for decl in &d.declarators {
                if let Some(dims) = literal_unpacked_dims(&decl.dimensions) {
                    if arrays
                        .insert(decl.name.name.clone(), dims.clone())
                        .is_some()
                    {
                        shadowed.insert(decl.name.name.clone());
                    }
                    // 1-D flat initializers are `check_array_flat_init`'s.
                    if dims.len() > 1
                        && let Some(init) = &decl.init
                        && let ExprKind::AssignmentPattern(pi) = &init.peel_typed_pattern().kind
                    {
                        pattern_count(&decl.name.name, pi, &dims, errs);
                    }
                }
            }
        }
    }
    if arrays.is_empty() {
        return;
    }
    let procs: Vec<&Statement> = items
        .iter()
        .filter_map(|it| match it {
            ModuleItem::InitialConstruct(i) => Some(&i.stmt),
            ModuleItem::AlwaysConstruct(a) => Some(&a.stmt),
            _ => None,
        })
        .collect();
    for s in &procs {
        for_each_stmt(s, &mut |st| {
            if let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &st.kind
            {
                for d in declarators {
                    shadowed.insert(d.name.name.clone());
                }
            }
            if let StatementKind::For { init, .. } = &st.kind {
                for i in init {
                    if let xezim_core::ast::stmt::ForInit::VarDecl { name, .. } = i {
                        shadowed.insert(name.name.clone());
                    }
                }
            }
        });
    }
    for s in &procs {
        for_each_assign_pair(s, &mut |lhs, rhs| {
            let ExprKind::AssignmentPattern(pi) = &rhs.peel_typed_pattern().kind else {
                return;
            };
            let mut base = lhs;
            let mut k = 0usize;
            while let ExprKind::Index { expr, index } = &base.kind {
                if matches!(
                    index.kind,
                    ExprKind::Range(..) | ExprKind::RangeSelect { .. }
                ) {
                    return;
                }
                k += 1;
                base = expr;
            }
            let ExprKind::Ident(h) = &base.kind else {
                return;
            };
            if h.root.is_some() || h.path.len() != 1 {
                return;
            }
            k += h.path[0].selects.len();
            let name = &h.path[0].name.name;
            if shadowed.contains(name) {
                return;
            }
            if let Some(dims) = arrays.get(name)
                && k < dims.len()
            {
                pattern_count(name, pi, &dims[k..], errs);
            }
        });
    }
}

fn literal_unpacked_dims(dims: &[UnpackedDimension]) -> Option<Vec<(i64, i64)>> {
    if dims.is_empty() {
        return None;
    }
    dims.iter()
        .map(|d| match d {
            UnpackedDimension::Range { left, right, .. } => {
                Some((literal_int(left)?, literal_int(right)?))
            }
            UnpackedDimension::Expression { expr, .. } => {
                let n = literal_int(expr)?;
                (n > 0).then_some((0, n - 1))
            }
            _ => None,
        })
        .collect()
}

fn literal_int(e: &Expression) -> Option<i64> {
    match &e.kind {
        ExprKind::Number(_) => xezim_core::elaborate::const_eval_i64_with_params(e, None),
        _ => None,
    }
}

fn pattern_count(
    name: &str,
    items: &[AssignmentPatternItem],
    dims: &[(i64, i64)],
    errs: &mut Vec<String>,
) {
    let Some(&(l, r)) = dims.first() else {
        return;
    };
    let mut ordered: Vec<&Expression> = Vec::with_capacity(items.len());
    for it in items {
        match it {
            AssignmentPatternItem::Ordered(e)
                if !matches!(e.kind, ExprKind::Replication { .. }) =>
            {
                ordered.push(e)
            }
            _ => return,
        }
    }
    let n = (l - r).abs() + 1;
    if ordered.len() as i64 != n {
        errs.push(format!(
            "assignment pattern for '{}' has {} element(s), but the dimension [{}:{}] has {} \
             (LRM 1800-2017 §10.9.1)",
            name,
            ordered.len(),
            l,
            r,
            n
        ));
        return;
    }
    if dims.len() > 1 {
        for e in ordered {
            if let ExprKind::AssignmentPattern(inner) = &e.peel_typed_pattern().kind {
                pattern_count(name, inner, &dims[1..], errs);
            }
        }
    }
}

/// The leading names an expression reads (`a` of `a[i].f`, and `i`),
/// including names inside index selects.
fn monitor_idents(e: &Expression, out: &mut Vec<String>) {
    for_each_expr(e, &mut |x| {
        if let ExprKind::Ident(h) = &x.kind {
            if h.root.is_none()
                && let Some(first) = h.path.first()
            {
                out.push(first.name.name.clone());
            }
            for seg in &h.path {
                for sel in &seg.selects {
                    monitor_idents(sel, out);
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// §6.18, §8.3, §8.13 — a declaration or `extends` clause naming a type that
// is declared nowhere.
// ---------------------------------------------------------------------------
//
// `addr_constrained_txn txn = new();` with no such class in the compilation
// elaborated as an untyped handle: `randomize()` did nothing, every member
// read `x`, and the run exited 0. An undefined base class was dropped the same
// way. A type identifier shall be declared before it is used (§6.18), and a
// class handle or base class shall name a class (§8.3, §8.13).
//
// As with the #888 finder above, the pass does not resolve scopes: a name is
// reported only when NOTHING in the design declares it (no class, typedef,
// type parameter, covergroup, nettype, interface, package member, ...). A
// type that exists but is not visible from the use is left to elaboration.
// Scoped names (`pkg::T`, `C::T`) are left alone too.

/// The short, bare class name a class's `extends` clause names, for following
/// the inheritance chain when harvesting class-scoped typedefs. Drops a leading
/// package scope (`pkg::Base` -> `Base`) and any specialization or type args.
fn short_extends_name(x: &xezim_core::ast::decl::ClassExtends) -> String {
    let mut n = x.name.name.clone();
    if let Some(pos) = n.rfind("::") {
        n = n[pos + 2..].to_string();
    }
    if let Some(pos) = n.find('#') {
        n.truncate(pos);
    }
    n
}

/// Walks every definition twice: once harvesting the type-like names the #888
/// harvest does not reach (`collecting`), once checking the type positions.
struct UndeclaredTypeFinder<'a> {
    elab: &'a ElaboratedModule,
    pkg_names: &'a HashSet<String>,
    declared: HashSet<String>,
    collecting: bool,
    /// The definition being walked, to locate a span in the right file.
    owner: String,
    seen: HashSet<String>,
    errs: Vec<String>,
    /// Every typedef name declared inside *any* class body. These are class-
    /// scoped (§8.19, §8.26.3): they are only visible unqualified within the
    /// declaring class, an `extends` ancestor (§8.13), or via an explicit
    /// import or `C::T` qualification. In particular they are *not* visible
    /// unqualified merely because `implements` pulls in an interface class's
    /// members — the reference simulator rejects `class C implements I; t1 x;` where `t1` is a
    /// typedef member of interface `I` (`Invalid type 't1'`).
    class_member_types: HashSet<String>,
    /// Own typedef names per class (keyed by bare class name).
    class_own_types: HashMap<String, HashSet<String>>,
    /// Per-class base class short name (last `::` segment of `extends`).
    extends_map: HashMap<String, Option<String>>,
    /// Per-class immediate *enclosing* (lexically containing) class name.
    /// A nested class sees its enclosing classes' typedefs unqualified
    /// (§8.13 class scoping), so `visible_types` must also follow these edges.
    enclosing_map: HashMap<String, Option<String>>,
    /// typedef names visible unqualified per class = own + `extends` closure
    /// + enclosing classes' own/`extends` typedefs (recursively).
    visible_types: HashMap<String, HashSet<String>>,
    /// The class body currently being walked (unqualified reference scope).
    cur_class: Option<String>,
}

impl<'a> UndeclaredTypeFinder<'a> {
    fn known(&self, n: &str) -> bool {
        if self.cur_class.is_some() && self.class_member_types.contains(n) {
            // A class-member typedef is only visible unqualified from a class
            // that can see it: its own body or an `extends` ancestor (§8.13).
            // In particular `implements` does not open a *typedef* into scope
            // (interface members do not flow in unqualified, and the reference simulator rejects
            // `class C implements I; t1 x;` with `Invalid type 't1'`). The flat
            // global maps (`declared`, `elab.typedefs`, ...) do not track class
            // scope, so a class-scoped typedef resolves there as if global;
            // override them with the per-class visibility set.
            return !is_plain_ident(n)
                || is_builtin_type(n)
                || self
                    .cur_class
                    .as_ref()
                    .and_then(|c| self.visible_types.get(c))
                    .is_some_and(|s| s.contains(n));
        }
        !is_plain_ident(n)
            || is_builtin_type(n)
            || reserved_type_arg_name(n)
            || self.pkg_names.contains(n)
            || self.declared.contains(n)
            || top_declares(n, self.elab)
            || self.elab.covergroups.contains_key(n)
            || self.elab.checker_decls.contains_key(n)
            || self.elab.nettype_resolvers.contains_key(n)
            || self.elab.forward_typedef_names.contains(n)
    }

    /// After collecting all classes' own typedefs, `extends` edges and
    /// enclosing-class edges, compute the transitive closure of typedefs
    /// visible unqualified in each class: its own typedefs, its `extends`
    /// ancestors' typedefs, and — for a nested class — the typedefs visible
    /// in each enclosing class (own + `extends` closure, recursively).
    fn compute_visible_types(&mut self) {
        use std::collections::HashSet;
        // Include classes that declare no typedefs of their own but can be
        // the *base* of a typedef-bearing class (they still need their own map
        // so the chain resolves through them).
        let all: HashSet<String> = self
            .extends_map
            .keys()
            .chain(self.class_own_types.keys())
            .chain(self.enclosing_map.keys())
            .cloned()
            .collect();
        for c in &all {
            let mut acc = HashSet::new();
            let mut seen = HashSet::new();
            // Walk the enclosing-class chain; at each level, also walk that
            // class's `extends` ancestor chain.
            let mut cur = Some(c.clone());
            while let Some(k) = cur {
                if !seen.insert(k.clone()) {
                    break;
                }
                if let Some(own) = self.class_own_types.get(&k) {
                    acc.extend(own.iter().cloned());
                }
                let mut ex = self.extends_map.get(&k).and_then(|b| b.clone());
                while let Some(e) = ex {
                    if let Some(own) = self.class_own_types.get(&e) {
                        acc.extend(own.iter().cloned());
                    }
                    if !seen.insert(e.clone()) {
                        break;
                    }
                    ex = self.extends_map.get(&e).and_then(|b| b.clone());
                }
                cur = self.enclosing_map.get(&k).and_then(|p| p.clone());
            }
            self.visible_types.insert(c.clone(), acc);
        }
    }

    fn report(&mut self, n: &str, span: xezim_core::ast::Span, message: String) {
        if self.collecting || self.known(n) || !self.seen.insert(message.clone()) {
            return;
        }
        self.errs.push(xezim_core::elaborate::span_error_of(
            self.elab,
            span,
            &self.owner,
            &message,
        ));
    }

    /// The type of the declaration of `declared_name`.
    fn data_type(&mut self, dt: &DataType, declared_name: &str) {
        match dt {
            DataType::TypeReference { name, .. } if !name.has_scope() => {
                let n = name.name.name.clone();
                let message = format!(
                    "'{n}' is not a declared type or class: it is used as the type of \
                     '{declared_name}' but nothing in the design declares it \
                     (IEEE 1800-2017 §6.18, §8.3)"
                );
                self.report(&n, name.span, message);
            }
            DataType::Struct(su) => {
                for m in &su.members {
                    let member = m
                        .declarators
                        .first()
                        .map(|d| d.name.name.clone())
                        .unwrap_or_default();
                    self.data_type(&m.data_type, &member);
                }
            }
            _ => {}
        }
    }

    fn declarators(&mut self, dt: &DataType, ds: &[VarDeclarator]) {
        let first = ds.first().map(|d| d.name.name.clone()).unwrap_or_default();
        self.data_type(dt, &first);
    }

    fn typedef_name(&mut self, td: &TypedefDeclaration) {
        if self.collecting {
            self.declared.insert(td.name.name.clone());
        }
    }

    fn stmt(&mut self, s: &Statement) {
        use xezim_core::ast::stmt::ForInit;
        match &s.kind {
            StatementKind::VarDecl {
                data_type,
                declarators,
                ..
            } => self.declarators(data_type, declarators),
            StatementKind::Typedef(td) => self.typedef_name(td),
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                self.stmt(then_stmt);
                if let Some(e) = else_stmt {
                    self.stmt(e);
                }
            }
            StatementKind::Case { items, .. } => {
                for it in items {
                    self.stmt(&it.stmt);
                }
            }
            StatementKind::For { init, body, .. } => {
                for i in init {
                    if let ForInit::VarDecl {
                        data_type, name, ..
                    } = i
                    {
                        self.data_type(data_type, &name.name);
                    }
                }
                self.stmt(body);
            }
            StatementKind::ForeachTail(ft) => self.stmt(&ft.body),
            StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::ForeverTail { body }
            | StatementKind::RsAction { body }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => self.stmt(body),
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                for st in stmts {
                    self.stmt(st);
                }
            }
            StatementKind::RandCase { items } => {
                for (_, st) in items {
                    self.stmt(st);
                }
            }
            StatementKind::WaitOrder { pass, fail, .. } => {
                for st in [pass, fail].into_iter().flatten() {
                    self.stmt(st);
                }
            }
            _ => {}
        }
    }

    fn ports(&mut self, ports: &[xezim_core::ast::decl::FunctionPort]) {
        for p in ports {
            self.data_type(&p.data_type, &p.name.name);
        }
    }

    fn function(&mut self, f: &xezim_core::ast::decl::FunctionDeclaration) {
        self.data_type(&f.return_type, &f.name.name.name);
        self.ports(&f.ports);
        for st in f.items.iter() {
            self.stmt(st);
        }
    }

    fn task(&mut self, t: &xezim_core::ast::decl::TaskDeclaration) {
        self.ports(&t.ports);
        for st in t.items.iter() {
            self.stmt(st);
        }
    }

    fn covergroup(&mut self, cg: &xezim_core::ast::decl::CovergroupDeclaration) {
        if self.collecting {
            self.declared.insert(cg.name.name.clone());
        }
    }

    fn class(&mut self, c: &ClassDeclaration) {
        if self.collecting {
            self.declared.insert(c.name.name.clone());
        }
        if let Some(x) = &c.extends {
            if x.scopes.is_empty() {
                let n = x.name.name.clone();
                let message = format!(
                    "class '{}' extends '{n}', but nothing in the design declares a class \
                     '{n}' (IEEE 1800-2017 §8.13)",
                    c.name.name
                );
                self.report(&n, x.span, message);
            }
            if self.collecting {
                self.extends_map
                    .insert(c.name.name.clone(), Some(short_extends_name(x)));
            }
        } else if self.collecting {
            self.extends_map.insert(c.name.name.clone(), None);
        }
        let prev = self.cur_class.replace(c.name.name.clone());
        for it in &c.items {
            match it {
                ClassItem::Property(pr) => self.declarators(&pr.data_type, &pr.declarators),
                ClassItem::Method(m) => match &m.kind {
                    ClassMethodKind::Function(f)
                    | ClassMethodKind::PureVirtual(f)
                    | ClassMethodKind::Extern(f) => self.function(f),
                    ClassMethodKind::Task(t) => self.task(t),
                },
                ClassItem::Typedef(td) => {
                    if self.collecting {
                        self.class_member_types.insert(td.name.name.clone());
                        self.class_own_types
                            .entry(c.name.name.clone())
                            .or_default()
                            .insert(td.name.name.clone());
                    } else {
                        self.data_type(&td.data_type, &td.name.name);
                    }
                }
                ClassItem::Class(inner) => {
                    if self.collecting {
                        self.enclosing_map
                            .insert(inner.name.name.clone(), self.cur_class.clone());
                    }
                    self.class(inner);
                }
                ClassItem::Covergroup(cg) => self.covergroup(cg),
                _ => {}
            }
        }
        self.cur_class = prev;
    }

    fn items(&mut self, items: &[ModuleItem]) {
        for it in items {
            match it {
                ModuleItem::DataDeclaration(d) => self.declarators(&d.data_type, &d.declarators),
                ModuleItem::TypedefDeclaration(td) => self.typedef_name(td),
                ModuleItem::FunctionDeclaration(f) => self.function(f),
                ModuleItem::TaskDeclaration(t) => self.task(t),
                ModuleItem::ClassDeclaration(c) => self.class(c),
                ModuleItem::InitialConstruct(p) => self.stmt(&p.stmt),
                ModuleItem::AlwaysConstruct(p) => self.stmt(&p.stmt),
                ModuleItem::FinalConstruct(p) => self.stmt(&p.stmt),
                ModuleItem::CovergroupDeclaration(cg) => self.covergroup(cg),
                ModuleItem::NettypeDeclaration(nt) => {
                    if self.collecting {
                        self.declared.insert(nt.name.name.clone());
                    }
                }
                ModuleItem::CheckerDeclaration(ck) => {
                    if self.collecting {
                        self.declared.insert(ck.name.name.clone());
                    }
                    self.items(&ck.items);
                }
                ModuleItem::GenerateRegion(g) => self.items(&g.items),
                ModuleItem::GenerateIf(g) => {
                    for (_, its) in &g.branches {
                        self.items(its);
                    }
                }
                ModuleItem::GenerateFor(g) => self.items(&g.items),
                ModuleItem::GenerateCase(g) => {
                    for arm in &g.arms {
                        if self.collecting {
                            note_items_names(&arm.items, &mut self.declared);
                        }
                        self.items(&arm.items);
                    }
                }
                _ => {}
            }
        }
    }

    fn definitions(&mut self, defs: &[&SourceDefinition]) {
        use xezim_core::ast::decl::PackageItem;
        for d in defs {
            self.owner = d.name();
            if self.collecting {
                self.declared.insert(d.name());
            }
            match d {
                SourceDefinition::Module(m) => self.items(&m.items),
                SourceDefinition::Interface(m) => self.items(&m.items),
                SourceDefinition::Program(m) => self.items(&m.items),
                SourceDefinition::Package(p) => {
                    for it in &p.items {
                        match it {
                            PackageItem::Data(dd) => {
                                self.declarators(&dd.data_type, &dd.declarators)
                            }
                            PackageItem::Typedef(td) => self.typedef_name(td),
                            PackageItem::Function(f) => self.function(f),
                            PackageItem::Task(t) => self.task(t),
                            PackageItem::Class(c) => self.class(c),
                            PackageItem::Nettype(nt) if self.collecting => {
                                self.declared.insert(nt.name.name.clone());
                            }
                            PackageItem::Checker(ck) if self.collecting => {
                                self.declared.insert(ck.name.name.clone());
                            }
                            _ => {}
                        }
                    }
                }
                SourceDefinition::Class(c) => self.class(c),
                SourceDefinition::Typedef(_) | SourceDefinition::Udp(_) => {}
            }
        }
    }
}

/// §6.18, §8.3, §8.13: report every unscoped type name, in a variable,
/// property, subroutine-port or return-type declaration or in an `extends`
/// clause, that nothing in the design declares.
fn check_undeclared_type_names(
    defs: &[&SourceDefinition],
    elab: &ElaboratedModule,
    pkg_names: &HashSet<String>,
    errs: &mut Vec<String>,
) {
    let mut f = UndeclaredTypeFinder {
        elab,
        pkg_names,
        declared: design_declared_names(defs),
        collecting: true,
        owner: String::new(),
        seen: HashSet::new(),
        errs: Vec::new(),
        class_member_types: HashSet::new(),
        class_own_types: HashMap::new(),
        extends_map: HashMap::new(),
        enclosing_map: HashMap::new(),
        visible_types: HashMap::new(),
        cur_class: None,
    };
    f.definitions(defs);
    f.compute_visible_types();
    f.collecting = false;
    f.definitions(defs);
    // `defs` iterates a hash map; keep the report order stable.
    f.errs.sort();
    errs.extend(f.errs);
}

#[cfg(test)]
mod instance_view_tests {
    use super::*;

    /// §26.3 (#721): the package constants are held once for the whole lint
    /// run, not once per instance. Each instance's table holds its own
    /// parameters; the scope it folds in reads both.
    #[test]
    fn instances_share_one_table_of_package_constants() {
        let mut src = String::from("package cfg;\n");
        for i in 0..40 {
            src.push_str(&format!("  parameter int K{i} = {i};\n"));
        }
        src.push_str(
            "endpackage\n\
             module leaf #(parameter int N = 1) (); localparam int M = N + cfg::K7; endmodule\n\
             module top;\n",
        );
        for i in 0..25 {
            src.push_str(&format!("  leaf #(.N({i})) u{i} ();\n"));
        }
        src.push_str("endmodule\n");
        let (_, elab) = xezim_core::parse_and_elaborate_multi(
            &[src],
            Some("top"),
            &[],
            &["views.sv".to_string()],
            &[],
        )
        .expect("elaborate");
        let views = InstanceViews::build(&elab);
        assert_eq!(views.scoped.len(), 40);
        assert!(views.scoped.keys().all(|k| k.starts_with("cfg::K")));
        let leaves = views.of("leaf");
        assert_eq!(leaves.len(), 25);
        // 25 instances x 40 constants were 1,000 copied entries.
        let own: usize = leaves.iter().map(|view| view.len()).sum();
        assert_eq!(own, 25 * 2, "N and M of each instance");
        assert!(
            leaves
                .iter()
                .all(|view| view.keys().all(|k| !k.contains("::")))
        );
        // A scope reads its own parameter and the shared constant alike.
        let mut seen = Vec::new();
        for view in leaves {
            let scope = ConstScope::instance(&elab, view, &views.scoped);
            let n = scope.param("N").and_then(|v| v.to_i64()).expect("own N");
            let m = scope.param("M").and_then(|v| v.to_i64()).expect("own M");
            assert_eq!(m, n + 7);
            let k = scope.param("cfg::K7").expect("shared constant");
            assert!(std::ptr::eq(k, &views.scoped["cfg::K7"]));
            seen.push(n);
        }
        seen.sort_unstable();
        assert_eq!(seen, (0..25).collect::<Vec<i64>>());
    }

    /// Instances with equal constants share a view (#721); one with none
    /// still gives its definition the instance scope.
    #[test]
    fn instances_with_equal_constants_share_one_view() {
        let mut src = String::from(
            "module leaf #(parameter int N = 1, parameter int W = 8) (); localparam int M = N + W; endmodule\n\
             module bare (); endmodule\n\
             module top;\n",
        );
        for i in 0..60 {
            src.push_str(&format!("  leaf #(.N({})) u{i} ();\n  bare b{i} ();\n", i % 3));
        }
        src.push_str("  leaf #(.N(0), .W(9)) v ();\nendmodule\n");
        let (_, elab) = xezim_core::parse_and_elaborate_multi(
            &[src],
            Some("top"),
            &[],
            &["shared.sv".to_string()],
            &[],
        )
        .expect("elaborate");
        let views = InstanceViews::build(&elab);
        let leaves = views.of("leaf");
        let mut seen: Vec<(i64, i64, i64)> = leaves
            .iter()
            .map(|view| {
                let scope = ConstScope::instance(&elab, view, &views.scoped);
                let get = |name| scope.param(name).and_then(|v| v.to_i64()).expect("constant");
                (get("N"), get("W"), get("M"))
            })
            .collect();
        // The order is that of each table's first instance.
        assert_eq!(seen[..3], [(0, 8, 8), (1, 8, 9), (2, 8, 10)]);
        seen.sort_unstable();
        assert_eq!(seen, [(0, 8, 8), (0, 9, 9), (1, 8, 9), (2, 8, 10)]);
        assert_eq!(views.of("bare").len(), 1);
        assert!(views.of("bare")[0].is_empty());
        assert!(views.of("absent").is_empty());
    }
}
