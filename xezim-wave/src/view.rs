//! What the wave window shows: rows (signals and dividers) and each signal's display
//! settings. No GUI code here, so it can be tested.
use crate::model::Radix;
use std::collections::{HashMap, HashSet};

pub type Rgb = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Sig(usize), // index into Wave::signals
    Div(String),
}

/// One drawn line. A group header is not a row: it is drawn wherever a run of
/// signals with the same group name starts. Indexes are into `View::rows`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Header(usize),
    Row(usize),
}

pub const PALETTE: [(&str, Rgb); 8] = [
    ("green", [90, 220, 110]),
    ("red", [235, 90, 90]),
    ("yellow", [235, 210, 80]),
    ("cyan", [80, 200, 230]),
    ("orange", [240, 150, 60]),
    ("magenta", [220, 100, 220]),
    ("blue", [100, 140, 250]),
    ("white", [235, 235, 235]),
];

/// A colour name (`red`, `gold`, ...) or `#rrggbb`.
pub fn parse_color(s: &str) -> Option<Rgb> {
    if let Some(h) = s.strip_prefix('#') {
        if h.len() == 6 {
            let v = u32::from_str_radix(h, 16).ok()?;
            return Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
        }
        return None;
    }
    let s = s.to_lowercase();
    let extra: [(&str, Rgb); 5] = [
        ("gold", [255, 215, 0]),
        ("pink", [255, 150, 190]),
        ("purple", [170, 110, 230]),
        ("grey", [160, 160, 160]),
        ("gray", [160, 160, 160]),
    ];
    PALETTE
        .iter()
        .chain(extra.iter())
        .find(|(n, _)| *n == s)
        .map(|(_, c)| *c)
}

pub fn color_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

#[derive(Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub radix: HashMap<usize, Radix>,  // absent = hex
    pub color: HashMap<usize, Rgb>,    // absent = the default green
    pub alias: HashMap<usize, String>, // the name shown instead of the signal's own
    pub group: HashMap<usize, String>,
    pub collapsed: HashSet<String>,
}

impl View {
    pub fn radix_of(&self, idx: usize) -> Radix {
        self.radix.get(&idx).copied().unwrap_or(Radix::Hex)
    }

    pub fn sigs(&self) -> Vec<usize> {
        self.rows
            .iter()
            .filter_map(|r| if let Row::Sig(i) = r { Some(*i) } else { None })
            .collect()
    }

    pub fn has(&self, idx: usize) -> bool {
        self.rows.contains(&Row::Sig(idx))
    }

    pub fn add(&mut self, idx: usize) {
        if !self.has(idx) {
            self.rows.push(Row::Sig(idx));
        }
    }

    pub fn group_of_row(&self, row: usize) -> Option<&str> {
        match self.rows.get(row)? {
            Row::Sig(s) => self.group.get(s).map(String::as_str),
            Row::Div(_) => None,
        }
    }

    pub fn lines(&self) -> Vec<Line> {
        let (mut out, mut cur) = (vec![], None::<&str>);
        for (i, r) in self.rows.iter().enumerate() {
            let g = self.group_of_row(i);
            if g != cur {
                if g.is_some() {
                    out.push(Line::Header(i));
                }
                cur = g;
            }
            if matches!(r, Row::Div(_)) {
                cur = None;
            }
            if g.is_some_and(|g| self.collapsed.contains(g)) {
                continue;
            }
            out.push(Line::Row(i));
        }
        out
    }

    /// Move row `from` to position `to` (the index it has afterwards).
    pub fn move_row(&mut self, from: usize, to: usize) {
        if from < self.rows.len() && to < self.rows.len() {
            let r = self.rows.remove(from);
            self.rows.insert(to, r);
        }
    }

    /// Put signal `idx` in group `name` (None: out of any group). It moves next to the
    /// group's other members, so the group stays one block.
    pub fn set_group(&mut self, idx: usize, name: Option<String>) {
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            self.group.remove(&idx);
            return;
        };
        self.group.insert(idx, name.clone());
        let Some(from) = self.rows.iter().position(|r| *r == Row::Sig(idx)) else {
            return;
        };
        let last = self.rows.iter().enumerate().rev().find(|(i, r)| {
            *i != from && matches!(r, Row::Sig(s) if self.group.get(s) == Some(&name))
        });
        if let Some((last, _)) = last {
            let r = self.rows.remove(from);
            let at = if from < last { last } else { last + 1 };
            self.rows.insert(at, r);
        }
    }

    /// The window as a script of console commands (`do` reads it back). `path_of`
    /// gives a signal's dotted path.
    pub fn export(&self, path_of: &dyn Fn(usize) -> String) -> String {
        let mut out = String::new();
        for r in &self.rows {
            match r {
                Row::Div(l) => out += &format!("add wave -divider {{{l}}}\n"),
                Row::Sig(i) => {
                    out += "add wave -noupdate";
                    if let Some(r) = self.radix.get(i) {
                        out += match r {
                            Radix::Hex => " -radix hexadecimal",
                            Radix::Bin => " -radix binary",
                            Radix::Dec => " -radix decimal",
                        };
                    }
                    if let Some(c) = self.color.get(i) {
                        out += &format!(" -color {}", color_hex(*c));
                    }
                    if let Some(a) = self.alias.get(i) {
                        out += &format!(" -label {{{a}}}");
                    }
                    if let Some(g) = self.group.get(i) {
                        out += &format!(" -group {{{g}}}");
                    }
                    out += &format!(" /{}\n", path_of(*i).replace('.', "/"));
                }
            }
        }
        out
    }

    /// After the dump was re-read: carry rows and settings over to the new signal
    /// numbers. `old` names a signal of the old dump, `find` looks a name up in the new.
    pub fn remap(&mut self, old: &dyn Fn(usize) -> String, find: &dyn Fn(&str) -> Option<usize>) {
        let mv = |i: usize| find(&old(i));
        fn carry<T: Clone>(
            m: &HashMap<usize, T>,
            mv: &dyn Fn(usize) -> Option<usize>,
        ) -> HashMap<usize, T> {
            m.iter()
                .filter_map(|(&i, v)| mv(i).map(|n| (n, v.clone())))
                .collect()
        }
        self.rows = self
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Sig(i) => mv(*i).map(Row::Sig),
                d => Some(d.clone()),
            })
            .collect();
        self.radix = carry(&self.radix, &mv);
        self.color = carry(&self.color, &mv);
        self.alias = carry(&self.alias, &mv);
        self.group = carry(&self.group, &mv);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(sigs: &[usize]) -> View {
        let mut v = View::default();
        for &s in sigs {
            v.add(s);
        }
        v
    }

    #[test]
    fn colors_parse() {
        assert_eq!(parse_color("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_color("Gold"), Some([255, 215, 0]));
        assert_eq!(parse_color("nonsense"), None);
        assert_eq!(parse_color("#12"), None);
        assert_eq!(color_hex([255, 128, 0]), "#ff8000");
    }

    #[test]
    fn groups_get_a_header_and_can_collapse() {
        let mut v = view(&[0, 1, 2, 3]);
        v.set_group(1, Some("bus".into()));
        v.set_group(2, Some("bus".into()));
        assert_eq!(
            v.lines(),
            vec![
                Line::Row(0),
                Line::Header(1),
                Line::Row(1),
                Line::Row(2),
                Line::Row(3)
            ]
        );
        v.collapsed.insert("bus".into());
        assert_eq!(v.lines(), vec![Line::Row(0), Line::Header(1), Line::Row(3)]);
    }

    #[test]
    fn a_new_member_joins_the_block() {
        let mut v = view(&[0, 1, 2, 3]);
        v.set_group(0, Some("g".into()));
        v.set_group(3, Some("g".into())); // moves up next to signal 0
        assert_eq!(
            v.rows,
            vec![Row::Sig(0), Row::Sig(3), Row::Sig(1), Row::Sig(2)]
        );
        v.set_group(0, None);
        assert!(!v.group.contains_key(&0));
    }

    #[test]
    fn a_divider_ends_a_group() {
        let mut v = view(&[0, 1]);
        v.rows.insert(1, Row::Div("next".into()));
        v.set_group(0, Some("g".into()));
        v.group.insert(1, "g".into());
        // Same name on both sides of a divider: two blocks, two headers.
        assert_eq!(
            v.lines(),
            vec![
                Line::Header(0),
                Line::Row(0),
                Line::Row(1),
                Line::Header(2),
                Line::Row(2)
            ]
        );
    }

    #[test]
    fn export_round_trips_through_the_parser() {
        use crate::cmd::{Cmd, parse};
        let mut v = view(&[0, 1]);
        v.rows.insert(1, Row::Div("regs".into()));
        v.radix.insert(0, Radix::Bin);
        v.color.insert(0, [255, 0, 0]);
        v.alias.insert(0, "the counter".into());
        v.set_group(0, Some("grp one".into()));
        let text = v.export(&|i| format!("t.u{i}.sig"));
        let cmds: Vec<Cmd> = text.lines().map(|l| parse(l).unwrap()).collect();
        assert_eq!(
            cmds[0],
            Cmd::AddWave {
                pat: "/t/u0/sig".into(),
                radix: Some(Radix::Bin),
                color: Some("#ff0000".into()),
                label: Some("the counter".into()),
                group: Some("grp one".into()),
            }
        );
        assert_eq!(cmds[1], Cmd::AddDivider("regs".into()));
    }

    #[test]
    fn remap_follows_signals_by_name() {
        let mut v = view(&[0, 1, 2]);
        v.color.insert(1, [1, 2, 3]);
        v.alias.insert(2, "x".into());
        let names = ["a", "b", "c"];
        // The new dump lacks "a" and numbers b, c as 0, 1.
        v.remap(&|i| names[i].to_string(), &|n| match n {
            "b" => Some(0),
            "c" => Some(1),
            _ => None,
        });
        assert_eq!(v.rows, vec![Row::Sig(0), Row::Sig(1)]);
        assert_eq!(v.color.get(&0), Some(&[1, 2, 3]));
        assert_eq!(v.alias.get(&1), Some(&"x".to_string()));
    }
}
