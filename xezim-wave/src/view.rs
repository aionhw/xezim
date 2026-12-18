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

/// A `radix define` mapping: values shown as names (an enum, a state machine).
#[derive(Clone, PartialEq, Debug)]
pub struct RadixDef {
    pub name: String,
    pub map: Vec<(u128, String)>,
}

/// How a signal's name is shown in the name column (an alias always wins).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum NameMode {
    #[default]
    Leaf,
    Levels(usize), // the last n scopes and the name: `u1.cnt`
    Full,
}

impl NameMode {
    pub fn parse(s: &str) -> Option<NameMode> {
        match s {
            "leaf" => Some(NameMode::Leaf),
            "full" => Some(NameMode::Full),
            n => n
                .parse::<usize>()
                .ok()
                .filter(|&n| n >= 1)
                .map(NameMode::Levels),
        }
    }

    pub fn word(&self) -> String {
        match self {
            NameMode::Leaf => "leaf".into(),
            NameMode::Full => "full".into(),
            NameMode::Levels(n) => n.to_string(),
        }
    }

    /// `path` is the dotted path, `name` its last part.
    pub fn label(&self, path: &str, name: &str) -> String {
        match self {
            NameMode::Leaf => name.to_string(),
            NameMode::Full => path.to_string(),
            NameMode::Levels(n) => {
                let parts: Vec<&str> = path.split('.').collect();
                parts[parts.len().saturating_sub(*n + 1)..].join(".")
            }
        }
    }
}

/// A number: decimal, or `0x`/`h` hex, `0b`/`b` binary, `0d`/`d` decimal.
pub fn parse_num(s: &str) -> Option<u128> {
    let s = s.trim().to_lowercase().replace('_', "");
    if let Some(h) = s.strip_prefix("0x").or(s.strip_prefix('h')) {
        u128::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix("0b").or(s.strip_prefix('b')) {
        u128::from_str_radix(b, 2).ok()
    } else {
        s.strip_prefix("0d")
            .or(s.strip_prefix('d'))
            .unwrap_or(&s)
            .parse()
            .ok()
    }
}

#[derive(Default, Clone, PartialEq)]
pub struct View {
    pub rows: Vec<Row>,
    pub radix: HashMap<usize, Radix>,  // absent = hex
    pub color: HashMap<usize, Rgb>,    // absent = the default green
    pub alias: HashMap<usize, String>, // the name shown instead of the signal's own
    pub group: HashMap<usize, String>,
    pub collapsed: HashSet<String>,
    pub defs: Vec<RadixDef>,
    pub name_mode: NameMode,
    pub event: HashSet<usize>,             // drawn as a tick at each change
    pub range: HashMap<usize, (f64, f64)>, // a fixed analog scale instead of min..max of the data
    pub counts: bool,                      // show how many changes are in view next to each name
    pub analog: HashSet<usize>,            // a bus drawn as a stepped line instead of boxes
    pub height: HashMap<usize, u32>,       // row height in pixels; absent = ROW_PX
}

/// The default row height, and the range a signal's height is kept in.
pub const ROW_PX: u32 = 24;
pub const MAX_PX: u32 = 240;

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

    pub fn radix_by_name(&self, n: &str) -> Option<Radix> {
        match n.to_lowercase().as_str() {
            "hex" | "hexadecimal" => Some(Radix::Hex),
            "bin" | "binary" => Some(Radix::Bin),
            "dec" | "decimal" | "unsigned" => Some(Radix::Dec),
            "signed" => Some(Radix::Signed),
            "oct" | "octal" => Some(Radix::Octal),
            "ascii" => Some(Radix::Ascii),
            _ => self
                .defs
                .iter()
                .position(|d| d.name == n)
                .map(|i| Radix::Named(i as u8)),
        }
    }

    pub fn radix_name(&self, r: Radix) -> String {
        match r {
            Radix::Hex => "hexadecimal".into(),
            Radix::Bin => "binary".into(),
            Radix::Dec => "decimal".into(),
            Radix::Signed => "signed".into(),
            Radix::Octal => "octal".into(),
            Radix::Ascii => "ascii".into(),
            Radix::Named(i) => self
                .defs
                .get(i as usize)
                .map_or("hexadecimal".into(), |d| d.name.clone()),
        }
    }

    /// Every radix a signal can use: the built-in ones, then the defined ones.
    pub fn radix_choices(&self) -> Vec<Radix> {
        let mut v = vec![
            Radix::Hex,
            Radix::Bin,
            Radix::Dec,
            Radix::Signed,
            Radix::Octal,
            Radix::Ascii,
        ];
        v.extend((0..self.defs.len()).map(|i| Radix::Named(i as u8)));
        v
    }

    /// Add or replace a `radix define`. At most 255 are kept.
    pub fn define_radix(&mut self, name: &str, map: Vec<(u128, String)>) -> Result<(), String> {
        if self
            .radix_by_name(name)
            .is_some_and(|r| !matches!(r, Radix::Named(_)))
        {
            return Err(format!("'{name}' is a built-in radix"));
        }
        if let Some(d) = self.defs.iter_mut().find(|d| d.name == name) {
            d.map = map;
        } else if self.defs.len() >= 255 {
            return Err("too many radix definitions".into());
        } else {
            self.defs.push(RadixDef {
                name: name.into(),
                map,
            });
        }
        Ok(())
    }

    /// A value in `r`; a defined radix shows its name, or hex for a value it does not list.
    pub fn format(&self, r: Radix, bits: &[u8]) -> String {
        if let Radix::Named(i) = r {
            if let (Some(d), Some(n)) = (self.defs.get(i as usize), crate::model::as_number(bits)) {
                if let Some((_, label)) = d.map.iter().find(|(v, _)| *v as f64 == n) {
                    return label.clone();
                }
            }
        }
        crate::model::format_value(bits, r)
    }

    /// Equal apart from what is only on screen (which groups are folded). No copy is
    /// made: this runs every frame. Both sides are destructured, so a new field that is
    /// not compared here is a compile error rather than a missed undo step.
    pub fn same_edit(&self, o: &View) -> bool {
        let View {
            rows,
            radix,
            color,
            alias,
            group,
            collapsed: _,
            defs,
            name_mode,
            event,
            range,
            counts,
            analog,
            height,
        } = self;
        *rows == o.rows
            && *radix == o.radix
            && *color == o.color
            && *alias == o.alias
            && *group == o.group
            && *defs == o.defs
            && *name_mode == o.name_mode
            && *event == o.event
            && *range == o.range
            && *counts == o.counts
            && *analog == o.analog
            && *height == o.height
    }

    pub fn height_of(&self, idx: usize) -> u32 {
        self.height.get(&idx).copied().unwrap_or(ROW_PX)
    }

    pub fn set_height(&mut self, idx: usize, px: u32) {
        self.height.insert(idx, px.clamp(ROW_PX, MAX_PX));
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

    /// The rows of the group block that starts at `row` (rows are consecutive and in the
    /// same group). A row that is in no group is a block of one.
    pub fn group_block(&self, row: usize) -> std::ops::Range<usize> {
        let g = self.group_of_row(row);
        let mut end = row + 1;
        while g.is_some() && self.group_of_row(end) == g {
            end += 1;
        }
        row..end.min(self.rows.len()).max(row + 1)
    }

    /// Move the rows `block` so they sit before row `before` (an index in the rows as
    /// they are now; `rows.len()` appends). A drop inside the block does nothing.
    pub fn move_block(&mut self, block: std::ops::Range<usize>, before: usize) {
        if block.end > self.rows.len()
            || before > self.rows.len()
            || (block.start..=block.end).contains(&before)
        {
            return;
        }
        let n = block.len();
        let moved: Vec<Row> = self.rows.drain(block.clone()).collect();
        let at = if before > block.start {
            before - n
        } else {
            before
        };
        for (k, r) in moved.into_iter().enumerate() {
            self.rows.insert(at + k, r);
        }
    }

    pub fn rename_group(&mut self, old: &str, new: &str) {
        for g in self.group.values_mut().filter(|g| *g == old) {
            *g = new.to_string();
        }
        if self.collapsed.remove(old) {
            self.collapsed.insert(new.to_string());
        }
    }

    pub fn ungroup(&mut self, name: &str) {
        self.group.retain(|_, g| g != name);
        self.collapsed.remove(name);
    }

    /// Take every signal of group `name` out of the window.
    pub fn remove_group(&mut self, name: &str) {
        let g = &self.group;
        self.rows
            .retain(|r| !matches!(r, Row::Sig(i) if g.get(i).map(String::as_str) == Some(name)));
        self.collapsed.remove(name);
    }

    /// The window as a script of console commands (`do` reads it back). `path_of`
    /// gives a signal's dotted path.
    pub fn export(&self, path_of: &dyn Fn(usize) -> String) -> String {
        let mut out = String::new();
        for d in &self.defs {
            out += &format!("radix define {{{}}}", d.name);
            for (v, l) in &d.map {
                out += &format!(" {v} {{{l}}}");
            }
            out += "\n";
        }
        if self.counts {
            out += "wave counts on\n";
        }
        if self.name_mode != NameMode::Leaf {
            out += &format!("wave names {}\n", self.name_mode.word());
        }
        for r in &self.rows {
            match r {
                Row::Div(l) => out += &format!("add wave -divider {{{l}}}\n"),
                Row::Sig(i) => {
                    out += "add wave -noupdate";
                    if let Some(r) = self.radix.get(i) {
                        out += &format!(" -radix {{{}}}", self.radix_name(*r));
                    }
                    if let Some(c) = self.color.get(i) {
                        out += &format!(" -color {}", color_hex(*c));
                    }
                    if let Some(a) = self.alias.get(i) {
                        out += &format!(" -label {{{a}}}");
                    }
                    if self.analog.contains(i) {
                        out += " -format analog-step";
                    } else if self.event.contains(i) {
                        out += " -format event";
                    }
                    if let Some(h) = self.height.get(i) {
                        out += &format!(" -height {h}");
                    }
                    if let Some(g) = self.group.get(i) {
                        out += &format!(" -group {{{g}}}");
                    }
                    out += &format!(" /{}\n", path_of(*i).replace('.', "/"));
                    if let Some((lo, hi)) = self.range.get(i) {
                        out +=
                            &format!("wave range /{} {lo} {hi}\n", path_of(*i).replace('.', "/"));
                    }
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
        self.height = carry(&self.height, &mv);
        self.analog = self.analog.iter().filter_map(|&i| mv(i)).collect();
        self.event = self.event.iter().filter_map(|&i| mv(i)).collect();
        self.range = carry(&self.range, &mv);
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
    fn radix_names_and_definitions() {
        let mut v = View::default();
        assert_eq!(v.radix_by_name("Hex"), Some(Radix::Hex));
        assert_eq!(v.radix_by_name("signed"), Some(Radix::Signed));
        assert_eq!(v.radix_by_name("states"), None);
        v.define_radix("states", vec![(0, "IDLE".into()), (1, "RUN".into())])
            .unwrap();
        let r = v.radix_by_name("states").unwrap();
        assert_eq!(v.format(r, b"00"), "IDLE");
        assert_eq!(v.format(r, b"01"), "RUN");
        assert_eq!(v.format(r, b"10"), "2"); // not listed: hex
        assert_eq!(v.format(r, b"0x"), "x");
        assert!(v.define_radix("hex", vec![]).is_err());
        v.define_radix("states", vec![(5, "FIVE".into())]).unwrap(); // replaces
        assert_eq!(v.defs.len(), 1);
        assert_eq!(parse_num("0x1f"), Some(31));
        assert_eq!(parse_num("b101"), Some(5));
        assert_eq!(parse_num("12"), Some(12));
        assert_eq!(parse_num("zz"), None);
    }

    #[test]
    fn names_by_mode() {
        let (path, name) = ("tb.dut.u1.cnt", "cnt");
        assert_eq!(NameMode::Leaf.label(path, name), "cnt");
        assert_eq!(NameMode::Full.label(path, name), "tb.dut.u1.cnt");
        assert_eq!(NameMode::Levels(2).label(path, name), "dut.u1.cnt");
        assert_eq!(NameMode::Levels(9).label(path, name), "tb.dut.u1.cnt");
        assert_eq!(NameMode::parse("3"), Some(NameMode::Levels(3)));
        assert_eq!(NameMode::parse("0"), None);
        assert_eq!(NameMode::parse("full"), Some(NameMode::Full));
    }

    /// Every part of the window except which groups are folded counts as an edit.
    #[test]
    fn every_setting_but_folding_is_an_edit() {
        let base = view(&[0, 1]);
        let edits: Vec<(&str, Box<dyn Fn(&mut View)>)> = vec![
            ("rows", Box::new(|v| v.rows.push(Row::Div("d".into())))),
            (
                "radix",
                Box::new(|v| {
                    v.radix.insert(0, Radix::Bin);
                }),
            ),
            (
                "color",
                Box::new(|v| {
                    v.color.insert(0, [1, 2, 3]);
                }),
            ),
            (
                "alias",
                Box::new(|v| {
                    v.alias.insert(0, "x".into());
                }),
            ),
            (
                "group",
                Box::new(|v| {
                    v.group.insert(0, "g".into());
                }),
            ),
            (
                "defs",
                Box::new(|v| {
                    v.defs.push(RadixDef {
                        name: "n".into(),
                        map: vec![],
                    })
                }),
            ),
            ("name_mode", Box::new(|v| v.name_mode = NameMode::Full)),
            (
                "event",
                Box::new(|v| {
                    v.event.insert(0);
                }),
            ),
            (
                "range",
                Box::new(|v| {
                    v.range.insert(0, (0.0, 1.0));
                }),
            ),
            ("counts", Box::new(|v| v.counts = true)),
            (
                "analog",
                Box::new(|v| {
                    v.analog.insert(0);
                }),
            ),
            (
                "height",
                Box::new(|v| {
                    v.height.insert(0, 48);
                }),
            ),
        ];
        for (name, edit) in edits {
            let mut v = base.clone();
            edit(&mut v);
            assert!(
                !base.same_edit(&v),
                "a change to {name} must count as an edit"
            );
        }
        let mut folded = base.clone();
        folded.collapsed.insert("g".into());
        assert!(base.same_edit(&folded), "folding a group is not an edit");
    }

    #[test]
    fn undo_ignores_folding() {
        let mut a = view(&[0, 1]);
        a.set_group(0, Some("g".into()));
        let mut b = a.clone();
        b.collapsed.insert("g".into());
        assert!(a.same_edit(&b));
        b.color.insert(1, [1, 2, 3]);
        assert!(!a.same_edit(&b));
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
    fn blocks_move_and_groups_change_as_one() {
        let mut v = view(&[0, 1, 2, 3, 4]);
        v.set_group(1, Some("g".into()));
        v.set_group(2, Some("g".into()));
        assert_eq!(v.group_block(1), 1..3);
        assert_eq!(v.group_block(0), 0..1); // ungrouped: a block of one
        v.move_block(1..3, 5); // to the end
        assert_eq!(
            v.rows,
            vec![
                Row::Sig(0),
                Row::Sig(3),
                Row::Sig(4),
                Row::Sig(1),
                Row::Sig(2)
            ]
        );
        v.move_block(3..5, 0); // back to the top
        assert_eq!(
            v.rows,
            vec![
                Row::Sig(1),
                Row::Sig(2),
                Row::Sig(0),
                Row::Sig(3),
                Row::Sig(4)
            ]
        );
        v.move_block(0..2, 1); // dropped inside itself: nothing
        assert_eq!(v.rows[0], Row::Sig(1));
        v.rename_group("g", "h");
        assert_eq!(v.group.get(&1), Some(&"h".to_string()));
        v.ungroup("h");
        assert!(v.group.is_empty());
        v.set_group(3, Some("k".into()));
        v.remove_group("k");
        assert!(!v.has(3) && v.has(4));
    }

    #[test]
    fn formats_ranges_and_counts_are_exported_and_remapped() {
        let mut v = view(&[0, 1]);
        v.event.insert(0);
        v.range.insert(1, (0.0, 255.0));
        v.analog.insert(1);
        v.counts = true;
        let text = v.export(&|i| format!("t.s{i}"));
        assert!(
            text.contains("-format event")
                && text.contains("wave range /t/s1 0 255")
                && text.contains("wave counts on"),
            "{text}"
        );
        let names = ["a", "b"];
        v.remap(&|i| names[i].to_string(), &|n| {
            if n == "b" { Some(0) } else { None }
        });
        assert!(
            v.event.is_empty() && v.range.get(&0) == Some(&(0.0, 255.0)) && v.analog.contains(&0)
        );
    }

    #[test]
    fn heights_are_clamped_and_exported() {
        let mut v = view(&[0]);
        v.set_height(0, 5);
        assert_eq!(v.height_of(0), ROW_PX);
        v.set_height(0, 9999);
        assert_eq!(v.height_of(0), MAX_PX);
        v.set_height(0, 72);
        v.analog.insert(0);
        let text = v.export(&|_| "t.x".into());
        assert!(
            text.contains("-format analog-step") && text.contains("-height 72"),
            "{text}"
        );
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
                radix: Some("binary".into()),
                color: Some("#ff0000".into()),
                label: Some("the counter".into()),
                group: Some("grp one".into()),
                format: None,
                height: None,
                recursive: false,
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
