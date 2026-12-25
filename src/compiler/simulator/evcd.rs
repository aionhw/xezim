//! Extended VCD files: `$dumpports` and its control tasks (IEEE 1800-2023
//! §21.7.3, §21.7.4).
use super::vpi_model::{MRef, OData, c, with_model};
use super::*;
use crate::ast::types::PortDirection;
use std::io::{BufWriter, Write};

const DEFAULT_FILE: &str = "dumpports.vcd";
/// Drive strength of a variable or of a driver without a strength (§28.7).
const STRONG: i8 = 6;
/// §21.7.4.3.2: strengths 7 to 5 are the strong range, 4 to 1 the weak one.
const STRONG_RANGE: i8 = 5;

/// The range of levels a side drives one bit with, from -7 (supply0) through
/// 0 (highz) to 7 (supply1) as in `resolve_strength_bit`; `None` when it does
/// not drive the bit.
type Drive = Option<(i8, i8)>;

fn strengths(d: Drive) -> (i8, i8) {
    d.map_or((0, 0), |(lo, hi)| ((-lo).max(0), hi.max(0)))
}

fn in_strong_range(d: (i8, i8)) -> bool {
    let (s0, s1) = strengths(Some(d));
    s0.max(s1) >= STRONG_RANGE
}

/// The state character of a bit that one side drives, from the characters
/// for low, high, unknown and three-state.
fn one_side(d: Drive, states: [char; 4]) -> char {
    match Simulator::strength_value_bit(d) {
        LogicBit::Zero => states[0],
        LogicBit::One => states[1],
        LogicBit::X => states[2],
        LogicBit::Z => states[3],
    }
}

const INPUT: [char; 4] = ['D', 'U', 'N', 'Z'];
const OUTPUT: [char; 4] = ['L', 'H', 'X', 'T'];

/// §21.7.4.3: the state character and the two strengths of a bit of an inout
/// port from what drives it outside and inside the instance.
fn both_sides(input: Drive, output: Drive, connected: bool) -> (char, i8, i8) {
    let (i, o) = match (input, output) {
        (None, None) => return (if connected { 'f' } else { 'F' }, 0, 0),
        (Some(_), None) => {
            let (s0, s1) = strengths(input);
            return (one_side(input, INPUT), s0, s1);
        }
        (None, Some(_)) => {
            let (s0, s1) = strengths(output);
            return (one_side(output, OUTPUT), s0, s1);
        }
        (Some(i), Some(o)) => (i, o),
    };
    let ((i0, i1), (o0, o1)) = (strengths(input), strengths(output));
    match (in_strong_range(i), in_strong_range(o)) {
        (true, false) => (one_side(input, ['d', 'u', 'N', 'Z']), i0, i1),
        (false, true) => (one_side(output, ['l', 'h', 'X', 'T']), o0, o1),
        _ => {
            use LogicBit::{One, X, Zero};
            let state = match (
                Simulator::strength_value_bit(input),
                Simulator::strength_value_bit(output),
            ) {
                (Zero, Zero) => '0',
                (One, One) => '1',
                (Zero, One) => 'A',
                (Zero, X) => 'a',
                (One, Zero) => 'B',
                (One, X) => 'b',
                (X, Zero) => 'C',
                (X, One) => 'c',
                _ => '?',
            };
            (state, i0.max(o0), i1.max(o1))
        }
    }
}

/// The level of a strength keyword (`pull1`).
fn keyword_level(keyword: &str) -> i8 {
    match keyword.trim_end_matches(['0', '1']) {
        "supply" => 7,
        "pull" => 5,
        "large" => 4,
        "weak" => 3,
        "medium" => 2,
        "small" => 1,
        "highz" => 0,
        _ => STRONG,
    }
}

/// One driver of an inout port's net.
struct Driver {
    inside: bool,
    code: u8,
    ctl: Option<Expression>,
    value: Expression,
}

struct Port {
    /// The flat name and signal of the port.
    name: String,
    id: usize,
    width: u32,
    direction: PortDirection,
    real: bool,
    /// Of an inout port.
    drivers: Vec<Driver>,
    /// The last record, without its identifier code.
    last: String,
}

/// The file of one `$dumpports` call.
pub(super) struct PortDump {
    path: String,
    out: BufWriter<std::fs::File>,
    ports: Vec<Port>,
    /// The first values are written (at the end of the time step of the call).
    started: bool,
    on: bool,
    /// The time of the last time mark in the file.
    marked: Option<u64>,
    bytes: u64,
    limit: Option<u64>,
    full: bool,
}

impl PortDump {
    fn write(&mut self, text: &str) {
        if self.full || text.is_empty() {
            return;
        }
        // A write error shows as a truncated file, as for the other dumps.
        let _ = self.out.write_all(text.as_bytes());
        self.bytes += text.len() as u64;
        // §21.7.3.4.
        if let Some(limit) = self.limit
            && self.bytes >= limit
        {
            self.full = true;
            let _ = writeln!(
                self.out,
                "$comment $dumpportslimit of {limit} bytes reached, dumping stopped $end"
            );
        }
    }

    fn mark(&mut self, time: u64) {
        if self.marked != Some(time) {
            self.marked = Some(time);
            self.write(&format!("#{time}\n"));
        }
    }

    /// A section with a record of every port (§21.7.4.1 simulation_keyword).
    fn section(&mut self, time: u64, keyword: &str, records: &[String]) {
        self.mark(time);
        let mut text = format!("{keyword}\n");
        for (i, r) in records.iter().enumerate() {
            text.push_str(&format!("{r} <{i}\n"));
        }
        text.push_str("$end\n");
        self.write(&text);
    }
}

/// Does `e` name something at or below `scope` (with the top module's name
/// `top`, or without it as elaborated names are)? `None` without any name.
fn names_inside(e: &Expression, scope: &str, top: &str) -> Option<bool> {
    let mut names = Vec::new();
    driver_names(e, &mut names);
    let relative = if scope == top {
        ""
    } else {
        scope.strip_prefix(top).and_then(|r| r.strip_prefix('.')).unwrap_or(scope)
    };
    let below = |n: &String, s: &str| n.strip_prefix(s).is_some_and(|r| r.starts_with('.'));
    (!names.is_empty()).then(|| {
        relative.is_empty() || names.iter().all(|n| below(n, scope) || below(n, relative))
    })
}

/// The flat names an elaborated driver reads.
fn driver_names(e: &Expression, out: &mut Vec<String>) {
    let mut all = |es: &[&Expression]| es.iter().for_each(|e| driver_names(e, out));
    match &e.kind {
        ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => all(&[x]),
        ExprKind::Binary { left, right, .. } => all(&[left, right]),
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => all(&[condition, then_expr, else_expr]),
        ExprKind::Index { expr, index } => all(&[expr, index]),
        ExprKind::RangeSelect(r) => all(&[&r.expr, &r.left, &r.right]),
        ExprKind::MemberAccess(m) => all(&[&m.expr]),
        ExprKind::Concatenation(es) => es.iter().for_each(|e| driver_names(e, out)),
        ExprKind::Replication(r) => r.exprs.iter().for_each(|e| driver_names(e, out)),
        ExprKind::Call(c) => c.args.iter().for_each(|e| driver_names(e, out)),
        ExprKind::SystemCall(c) => c.args.iter().for_each(|e| driver_names(e, out)),
        ExprKind::Ident(h) => {
            let segments: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
            out.push(segments.join("."));
        }
        _ => {}
    }
}

impl Simulator {
    /// The `$dumpports` tasks.
    pub(super) fn dumpports_task(&mut self, name: &str, args: &[Expression]) {
        match name {
            "$dumpports" => self.dumpports_open(args),
            "$dumpportslimit" => {
                let Some(limit) = args.first().and_then(|a| self.eval_expr(a).to_u64()) else {
                    self.emit_severity_text("Error", "$dumpportslimit needs a file size");
                    return;
                };
                for i in self.dumpports_selected(args.get(1)) {
                    self.port_dumps[i].limit = Some(limit);
                }
            }
            _ => {
                for i in self.dumpports_selected(args.first()) {
                    self.dumpports_control(name, i);
                }
            }
        }
    }

    fn dumpports_control(&mut self, name: &str, i: usize) {
        if name == "$dumpportsflush" {
            self.evcd_changes(i);
            let _ = self.port_dumps[i].out.flush();
            return;
        }
        // §21.7.3.2: a task that changes nothing is ignored.
        let on = self.port_dumps[i].on;
        if on == (name == "$dumpportson") {
            return;
        }
        let time = self.time;
        if on {
            self.evcd_changes(i);
        }
        if name == "$dumpportsoff" {
            let records: Vec<String> = self.port_dumps[i]
                .ports
                .iter()
                .map(|p| {
                    let state = match p.direction {
                        _ if p.real => return "r0".to_string(),
                        PortDirection::Output => "X",
                        PortDirection::Inout => "?",
                        _ => "N",
                    };
                    let digits = STRONG.to_string().repeat(p.width as usize);
                    format!("p{} {digits} {digits}", state.repeat(p.width as usize))
                })
                .collect();
            let d = &mut self.port_dumps[i];
            d.section(time, name, &records);
            d.on = false;
        } else {
            let records = self.evcd_records(i);
            let d = &mut self.port_dumps[i];
            d.section(time, name, &records);
            d.on = true;
            for (p, r) in d.ports.iter_mut().zip(records) {
                p.last = r;
            }
        }
    }

    /// The dumps a control task names (§21.7.3.7): all of them without a file
    /// name, none for one that no `$dumpports` opened.
    fn dumpports_selected(&mut self, file: Option<&Expression>) -> Vec<usize> {
        let file = file
            .filter(|a| !matches!(a.kind, ExprKind::Empty))
            .map(|a| self.system_string_arg(a));
        (0..self.port_dumps.len())
            .filter(|&i| file.as_ref().is_none_or(|f| *f == self.port_dumps[i].path))
            .collect()
    }

    /// The path of the instance a scope argument names; empty for the top.
    fn dumpports_scope(&mut self, e: &Expression) -> Option<String> {
        let name = self.dump_scope_arg(e)?;
        let top = self.module.name.clone();
        let here = self.running_instance_scope().to_string();
        let below_top = name.strip_prefix(&format!("{top}.")).map(str::to_string);
        // §23.8: a name is looked up from the calling scope upwards.
        let mut outer = Some(here.as_str());
        while let Some(s) = outer.filter(|s| !s.is_empty()) {
            let candidate = format!("{s}.{name}");
            if self.instance_by_path(&candidate).is_some() {
                return Some(candidate);
            }
            outer = s.rsplit_once('.').map(|(o, _)| o);
        }
        if name == top && self.instance_by_path(&name).is_none() {
            return Some(String::new());
        }
        [Some(name), below_top]
            .into_iter()
            .flatten()
            .find(|n| self.instance_by_path(n).is_some())
    }

    fn dumpports_open(&mut self, args: &[Expression]) {
        let mut scopes: Vec<String> = Vec::new();
        let mut path = DEFAULT_FILE.to_string();
        for (k, a) in args.iter().enumerate() {
            if matches!(a.kind, ExprKind::Empty) {
                continue;
            }
            if let Some(scope) = self.dumpports_scope(a) {
                if scopes.contains(&scope) || self.port_dump_scopes.contains(&scope) {
                    let msg = format!("$dumpports: scope '{scope}' is already dumped");
                    self.emit_severity_text("Warning", &msg);
                    continue;
                }
                scopes.push(scope);
            } else if k + 1 == args.len() {
                path = self.system_string_arg(a);
            } else {
                self.emit_severity_text("Error", "$dumpports: an argument names no module instance");
                return;
            }
        }
        let named = args[..args.len().saturating_sub(1)]
            .iter()
            .any(|a| !matches!(a.kind, ExprKind::Empty));
        if scopes.is_empty() {
            if named {
                return;
            }
            scopes.push(self.running_instance_scope().to_string());
        }
        if self.port_dumps.iter().any(|d| d.path == path) {
            let msg = format!("$dumpports: file '{path}' is already in use");
            self.emit_severity_text("Error", &msg);
            return;
        }
        if self.port_dump_time.is_some_and(|t| t != self.time) {
            self.emit_severity_text(
                "Error",
                "$dumpports: every $dumpports shall run at the same simulation time",
            );
            return;
        }
        let file = match std::fs::File::create(&path) {
            Ok(f) => f,
            Err(e) => {
                let msg = format!("$dumpports: cannot create '{path}': {e}");
                self.emit_severity_text("Error", &msg);
                return;
            }
        };
        self.port_dump_time = Some(self.time);
        let mut header = format!(
            "$date\n    {}\n$end\n$version\n    xezim {}\n    $dumpports({}, \"{path}\")\n$end\n$timescale\n    {}\n$end\n",
            Self::vcd_date_string(),
            env!("CARGO_PKG_VERSION"),
            scopes
                .iter()
                .map(|s| self.dumpports_scope_text(s))
                .collect::<Vec<_>>()
                .join(", "),
            Self::xtrace_timescale_str(self.module.tick_s),
        );
        let mut ports: Vec<Port> = Vec::new();
        for scope in scopes {
            header.push_str(&format!(
                "$scope module {} $end\n",
                self.dumpports_scope_text(&scope)
            ));
            for port in self.dumpports_ports(&scope) {
                let size = match self.dump_var_range(&port.name, port.width) {
                    Some((l, r)) => format!("[{l}:{r}]"),
                    None => port.width.to_string(),
                };
                let leaf = port.name.rsplit('.').next().unwrap_or(&port.name);
                header.push_str(&format!("$var port {size} <{} {leaf} $end\n", ports.len()));
                ports.push(port);
            }
            header.push_str("$upscope $end\n");
            self.port_dump_scopes.push(scope);
        }
        header.push_str("$enddefinitions $end\n");
        let mut dump = PortDump {
            path,
            out: BufWriter::new(file),
            ports,
            started: false,
            on: true,
            marked: None,
            bytes: 0,
            limit: None,
            full: false,
        };
        dump.write(&header);
        self.port_dumps.push(dump);
    }

    fn dumpports_scope_text(&self, scope: &str) -> String {
        match (scope.is_empty(), self.root_is_multi_top()) {
            (true, _) => self.module.name.to_string(),
            (false, true) => scope.to_string(),
            (false, false) => format!("{}.{scope}", self.module.name),
        }
    }

    /// The ports of the instance at `scope` in the order of its declaration.
    fn dumpports_ports(&mut self, scope: &str) -> Vec<Port> {
        let full = self.dumpports_scope_text(scope);
        let names: Vec<(String, i32)> = with_model(self, |m, _| {
            let Some(MRef::Scope(s)) = m.by_name.get(&full) else {
                return Vec::new();
            };
            let mut ports: Vec<(u32, String, i32)> = m.scopes[*s as usize]
                .members
                .iter()
                .filter_map(|&o| match &m.objs[o as usize].d {
                    OData::Port(p) => Some((p.index, m.objs[o as usize].name.clone(), p.dir)),
                    _ => None,
                })
                .collect();
            ports.sort_unstable_by_key(|p| p.0);
            ports.into_iter().map(|(_, n, d)| (n, d)).collect()
        })
        .unwrap_or_default();
        let mut out = Vec::new();
        for (leaf, dir) in names {
            let name = if scope.is_empty() {
                leaf
            } else {
                format!("{scope}.{leaf}")
            };
            let Some(&id) = self.signal_name_to_id.get(name.as_str()) else {
                let msg = format!("Warning: $dumpports: port '{name}' is not a vector or scalar");
                self.warn_system_task_once("$dumpports", &msg);
                continue;
            };
            let direction = match dir {
                c::OUTPUT => PortDirection::Output,
                c::INOUT => PortDirection::Inout,
                _ => PortDirection::Input,
            };
            let drivers = if direction == PortDirection::Inout {
                self.dumpports_drivers(scope, &name, id)
            } else {
                Vec::new()
            };
            out.push(Port {
                width: self.dump_signal_width(id),
                real: self.signal_real.get(id).copied().unwrap_or(false),
                name,
                id,
                direction,
                drivers,
                last: String::new(),
            });
        }
        out
    }

    /// The drivers of an inout port. One that reads only objects inside the
    /// instance is the instance's; one that reads nothing (a constant) is
    /// taken as the outside's, as a pull usually is.
    fn dumpports_drivers(&mut self, scope: &str, name: &str, id: usize) -> Vec<Driver> {
        // The names of the one net that the port connections make.
        let nets: Vec<String> = std::iter::once(name.to_string())
            .chain(self.module.alias_canon.get(name).map(|c| c.to_string()))
            .chain(
                self.module
                    .strength_drivers
                    .keys()
                    .filter(|n| self.signal_name_to_id.get(n.as_str()) == Some(&id))
                    .cloned(),
            )
            .collect();
        let top = self.module.name.clone();
        let inside = |e: &Expression, ctl: Option<&Expression>| {
            names_inside(e, scope, &top)
                .or_else(|| ctl.and_then(|c| names_inside(c, scope, &top)))
                .unwrap_or(false)
        };
        if let Some(list) = nets.iter().find_map(|n| self.module.strength_drivers.get(n)) {
            return list
                .iter()
                .map(|d| Driver {
                    inside: inside(&d.value, d.ctl.as_ref()),
                    code: d.s0 * 8 + d.s1,
                    ctl: d.ctl.clone(),
                    value: d.value.clone(),
                })
                .collect();
        }
        let strong = (STRONG * 8 + STRONG) as u8;
        // The scope of an `assign` is relative to the top module.
        let top = format!("{}.", self.module.name);
        let relative = if scope == self.module.name {
            ""
        } else {
            scope.strip_prefix(&top).unwrap_or(scope)
        };
        let within = |origin: &str| {
            relative.is_empty()
                || origin == relative
                || origin.strip_prefix(relative).is_some_and(|r| r.starts_with('.'))
        };
        self.net_driver_exprs
            .get(&id)
            .into_iter()
            .flatten()
            .map(|(e, _, origin)| Driver {
                inside: match origin {
                    Some(origin) => within(origin),
                    None => match self.module.resolved_driver_scopes.get(&(e.span.start, e.span.end)) {
                        Some(scope) => within(scope),
                        None => inside(e, None),
                    },
                },
                code: strong,
                ctl: None,
                value: e.clone(),
            })
            .collect()
    }

    /// The level each bit of an input or output port is driven with.
    fn evcd_drive(&mut self, name: &str, value: &Value, width: u32) -> Vec<Drive> {
        let supply = self.module.supply_nets.contains(name);
        let (s0, s1) = match self.module.net_strengths.get(name) {
            _ if supply => (7, 7),
            Some((one, zero)) => (keyword_level(zero), keyword_level(one)),
            None => (STRONG, STRONG),
        };
        let resolved = self.module.strength_drivers.get(name).cloned().map(|ds| {
            let mut out = Vec::new();
            let drivers = ds
                .iter()
                .map(|d| (d.s0 * 8 + d.s1, d.ctl.as_ref(), &d.value));
            self.eval_strength_drivers(width, drivers, &mut out);
            out
        });
        (0..width as usize)
            .map(|i| {
                let level = match value.get_bit(i) {
                    LogicBit::Zero => (-s0, -s0),
                    LogicBit::One => (s1, s1),
                    LogicBit::X => (-s0, s1),
                    LogicBit::Z => return None,
                };
                resolved
                    .as_ref()
                    .and_then(|ds| Self::resolve_strength_bit(ds, i, None))
                    .filter(|&r| Self::strength_value_bit(Some(r)) == value.get_bit(i))
                    .or(Some(level))
            })
            .collect()
    }

    /// The record of a port's value now, without its identifier code.
    fn evcd_record(&mut self, dump: usize, port: usize) -> String {
        let p = &mut self.port_dumps[dump].ports[port];
        let (id, width, direction) = (p.id, p.width, p.direction);
        let value = self.dump_value(id);
        if self.port_dumps[dump].ports[port].real {
            return format!("r{}", Self::format_g(value.to_f64(), 16, false));
        }
        let mut bits: Vec<(char, i8, i8)> = Vec::with_capacity(width as usize);
        if direction == PortDirection::Inout && !self.forced_signals.contains_key(&id) {
            let drivers = std::mem::take(&mut self.port_dumps[dump].ports[port].drivers);
            let mut side = |inside: bool| {
                let mut out = Vec::new();
                let of_side = drivers
                    .iter()
                    .filter(|d| d.inside == inside)
                    .map(|d| (d.code, d.ctl.as_ref(), &d.value));
                self.eval_strength_drivers(width, of_side, &mut out);
                out
            };
            let (input, output) = (side(false), side(true));
            for i in 0..width as usize {
                bits.push(both_sides(
                    Self::resolve_strength_bit(&input, i, None),
                    Self::resolve_strength_bit(&output, i, None),
                    !drivers.is_empty(),
                ));
            }
            self.port_dumps[dump].ports[port].drivers = drivers;
        } else {
            let name = self.port_dumps[dump].ports[port].name.clone();
            let states = if direction == PortDirection::Input {
                INPUT
            } else {
                OUTPUT
            };
            for d in self.evcd_drive(&name, &value, width) {
                let (s0, s1) = strengths(d);
                bits.push((one_side(d, states), s0, s1));
            }
        }
        let mut record = String::from("p");
        record.extend(bits.iter().rev().map(|b| b.0));
        record.push(' ');
        record.extend(bits.iter().rev().map(|b| (b'0' + b.1 as u8) as char));
        record.push(' ');
        record.extend(bits.iter().rev().map(|b| (b'0' + b.2 as u8) as char));
        record
    }

    fn evcd_records(&mut self, dump: usize) -> Vec<String> {
        (0..self.port_dumps[dump].ports.len())
            .map(|p| self.evcd_record(dump, p))
            .collect()
    }

    /// Write what changed in a dump that is on, or its first values.
    fn evcd_changes(&mut self, i: usize) {
        if !self.port_dumps[i].on || self.port_dumps[i].full {
            return;
        }
        let records = self.evcd_records(i);
        let time = self.time;
        let d = &mut self.port_dumps[i];
        if !std::mem::replace(&mut d.started, true) {
            d.section(time, "$dumpports", &records);
            for (p, r) in d.ports.iter_mut().zip(records) {
                p.last = r;
            }
            return;
        }
        let mut text = String::new();
        for (k, r) in records.into_iter().enumerate() {
            if d.ports[k].last != r {
                text.push_str(&format!("{r} <{k}\n"));
                d.ports[k].last = r;
            }
        }
        if !text.is_empty() {
            d.mark(time);
            d.write(&text);
        }
    }

    /// End of a time slot.
    #[cold]
    pub(super) fn evcd_slot_end(&mut self) {
        for i in 0..self.port_dumps.len() {
            self.evcd_changes(i);
        }
    }

    /// End of the run (§21.7.3.6.1).
    pub(super) fn evcd_finish(&mut self) {
        self.evcd_slot_end();
        let time = self.time;
        for mut d in std::mem::take(&mut self.port_dumps) {
            let _ = writeln!(d.out, "$vcdclose #{time} $end");
            let _ = d.out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::both_sides;

    #[test]
    fn inout_states() {
        let zero = |s: i8| Some((-s, -s));
        let one = |s: i8| Some((s, s));
        let x = Some((-6, 6));
        for (input, output, want) in [
            (None, None, ('f', 0, 0)),
            (zero(6), None, ('D', 6, 0)),
            (None, one(3), ('H', 0, 3)),
            // The same range of strengths: a conflict.
            (zero(6), zero(7), ('0', 7, 0)),
            (one(3), one(4), ('1', 0, 4)),
            (zero(6), one(6), ('A', 6, 6)),
            (one(6), x, ('b', 6, 6)),
            (x, x, ('?', 6, 6)),
            // Different ranges: the strong side gives the value.
            (one(6), zero(3), ('u', 0, 6)),
            (one(3), zero(5), ('l', 5, 0)),
        ] {
            assert_eq!(both_sides(input, output, true), want, "{input:?} {output:?}");
        }
        assert_eq!(both_sides(None, None, false), ('F', 0, 0));
    }
}
